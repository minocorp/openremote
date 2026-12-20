use std::time::Duration;

use openremote_media::{ColorSpace, Size};
use windows::Win32::Graphics::{
    Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
    Direct3D12::{
        D3D12_FENCE_FLAG_NONE, D3D12_HEAP_TYPE_READBACK, D3D12_HEAP_TYPE_UPLOAD,
        D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_GENERIC_READ,
        D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATES, D3D12_VIEWPORT, ID3D12CommandList,
        ID3D12CommandQueue, ID3D12Device, ID3D12Fence, ID3D12GraphicsCommandList, ID3D12Resource,
    },
};
use windows_core::Interface;

use crate::{
    error::{OsContext, WindowsError},
    gpu::wait_for_fence,
    viewer::{
        decode::DecodedPicture,
        present::{
            commands::Commands,
            constants::constants,
            heaps::{Heaps, OVERLAY_TARGET, Sources, THUMBNAIL_TARGET},
            layout,
            overlay::{Overlay, OverlayChange},
            pipeline::{CONSTANT_TABLE, CONSTANTS, Pipeline, TARGET_FORMAT},
            pixels, resources,
        },
    },
};

const GPU_WAIT: Duration = Duration::from_secs(2);
const BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
const SAMPLER_INDEX_BYTES: usize = 4;

#[derive(Debug)]
pub(crate) struct Target<'a> {
    pub(crate) resource: &'a ID3D12Resource,
    pub(crate) slot: u32,
    pub(crate) size: Size,
    pub(crate) resting: D3D12_RESOURCE_STATES,
    pub(crate) after: D3D12_RESOURCE_STATES,
}

#[derive(Debug)]
pub(crate) struct Scene<'a> {
    pub(crate) picture: &'a DecodedPicture,
    pub(crate) color: ColorSpace,
    pub(crate) changes: Vec<OverlayChange>,
}

#[derive(Debug)]
pub(crate) struct Renderer {
    device: ID3D12Device,
    queue: ID3D12CommandQueue,
    pipeline: Pipeline,
    heaps: Heaps,
    commands: Commands,
    fence: ID3D12Fence,
    value: u64,
    sampler_index: ID3D12Resource,
    overlay: Option<Overlay>,
    retired: Vec<(u64, ID3D12Resource)>,
}

impl Renderer {
    pub(crate) fn new(
        device: &ID3D12Device,
        queue: ID3D12CommandQueue,
        pipeline: Pipeline,
    ) -> Result<Self, WindowsError> {
        let heaps = Heaps::new(device)?;
        let commands = Commands::new(device, &pipeline.state)?;
        let fence =
            unsafe { device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.os("ID3D12Device::CreateFence")?;
        let sampler_index = resources::buffer(
            device,
            D3D12_HEAP_TYPE_UPLOAD,
            SAMPLER_INDEX_BYTES as u64,
            D3D12_RESOURCE_STATE_GENERIC_READ,
        )?;
        resources::write(&sampler_index, SAMPLER_INDEX_BYTES, |memory| memory.fill(0))?;
        Ok(Self {
            device: device.clone(),
            queue,
            pipeline,
            heaps,
            commands,
            fence,
            value: 0,
            sampler_index,
            overlay: None,
            retired: Vec::new(),
        })
    }

    pub(crate) const fn fence(&self) -> &ID3D12Fence {
        &self.fence
    }

    pub(crate) fn view_back_buffers(&self, buffers: &[ID3D12Resource]) {
        for (slot, buffer) in (0..).zip(buffers) {
            self.heaps.view_target(&self.device, slot, buffer);
        }
    }

    pub(crate) fn draw(&mut self, target: &Target<'_>, scene: &Scene<'_>) -> Result<u64, WindowsError> {
        let (set, list) = self.commands.begin(&self.fence, &self.pipeline.state)?;
        let mut keep = Vec::new();
        let recorded = self.record(&list, set, target, scene, &mut keep);
        self.submit(&list, set, scene.picture, recorded, keep)
    }

    pub(crate) fn thumbnail(
        &mut self,
        scene: &Scene<'_>,
        size: Size,
    ) -> Result<Option<Vec<u8>>, WindowsError> {
        let texture = resources::render_target(&self.device, size, TARGET_FORMAT, BLACK)?;
        let pitch = pixels::row_pitch(size.w);
        let readback = resources::buffer(
            &self.device,
            D3D12_HEAP_TYPE_READBACK,
            u64::from(pitch) * u64::from(size.h),
            D3D12_RESOURCE_STATE_COPY_DEST,
        )?;
        self.heaps.view_target(&self.device, THUMBNAIL_TARGET, &texture);
        let target = Target {
            resource: &texture,
            slot: THUMBNAIL_TARGET,
            size,
            resting: D3D12_RESOURCE_STATE_RENDER_TARGET,
            after: D3D12_RESOURCE_STATE_COPY_SOURCE,
        };
        let (set, list) = self.commands.begin(&self.fence, &self.pipeline.state)?;
        let mut keep = Vec::new();
        let recorded = self.record(&list, set, &target, scene, &mut keep).map(|()| {
            let rows = resources::rows(&readback, TARGET_FORMAT, size, pitch);
            resources::copy(&list, &rows, (0, 0), &resources::subresource(&texture));
        });
        let value = self.submit(&list, set, scene.picture, recorded, keep)?;
        wait_for_fence(&self.fence, value, GPU_WAIT)?;
        let bgra = resources::read(&readback, pitch as usize * size.h as usize)?;
        Ok(pixels::png_from_bgra(size, pitch as usize, &bgra))
    }

    pub(crate) fn forget_overlay(&mut self) {
        if let Some(overlay) = self.overlay.take() {
            self.retired.push((self.value, overlay.into_texture()));
        }
    }

    pub(crate) fn idle(&mut self) -> Result<(), WindowsError> {
        wait_for_fence(&self.fence, self.value, GPU_WAIT)?;
        self.retired.clear();
        Ok(())
    }

    fn record(
        &mut self,
        list: &ID3D12GraphicsCommandList,
        set: u32,
        target: &Target<'_>,
        scene: &Scene<'_>,
        keep: &mut Vec<ID3D12Resource>,
    ) -> Result<(), WindowsError> {
        let extent = resources::extent(&scene.picture.texture);
        if self
            .overlay
            .as_ref()
            .is_none_or(|overlay| overlay.extent() != extent)
        {
            self.forget_overlay();
            let overlay = Overlay::new(&self.device, extent)?;
            self.heaps
                .view_target(&self.device, OVERLAY_TARGET, overlay.texture());
            self.overlay = Some(overlay);
        }
        let overlay = self
            .overlay
            .as_mut()
            .ok_or(WindowsError::Unavailable("the refine overlay"))?;
        overlay.apply(
            &self.device,
            list,
            self.heaps.target(OVERLAY_TARGET),
            &scene.changes,
            keep,
        )?;
        let sources = Sources {
            picture: &scene.picture.texture,
            format: scene.picture.format,
            overlay: overlay.texture(),
            sampler_index: &self.sampler_index,
        };
        self.heaps.write_views(&self.device, set, sources)?;
        let placement = layout::place(scene.picture.size, extent, target.size);
        let values = constants(scene.color, placement.footprint);
        let view = self.heaps.target(target.slot);
        resources::transition(
            list,
            target.resource,
            target.resting,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
        );
        unsafe {
            list.OMSetRenderTargets(1, Some(&raw const view), false, None);
            list.ClearRenderTargetView(view, &BLACK, None);
            list.SetGraphicsRootSignature(&self.pipeline.signature);
        }
        self.heaps.bind(list, set);
        unsafe {
            list.SetGraphicsRoot32BitConstants(CONSTANT_TABLE, CONSTANTS, values.as_ptr().cast(), 0);
            list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            list.RSSetViewports(&[viewport(placement.viewport)]);
            list.RSSetScissorRects(&[resources::rect(placement.scissor)]);
            list.DrawInstanced(3, 1, 0, 0);
        }
        resources::transition(
            list,
            target.resource,
            D3D12_RESOURCE_STATE_RENDER_TARGET,
            target.after,
        );
        Ok(())
    }

    fn submit(
        &mut self,
        list: &ID3D12GraphicsCommandList,
        set: u32,
        picture: &DecodedPicture,
        recorded: Result<(), WindowsError>,
        keep: Vec<ID3D12Resource>,
    ) -> Result<u64, WindowsError> {
        if let Err(error) = recorded.and_then(|()| self.commands.close()) {
            if let Err(close) = self.commands.close() {
                tracing::debug!(%close, "the abandoned command list was already closed");
            }
            self.forget_overlay();
            return Err(error);
        }
        unsafe { self.queue.Wait(&picture.fence, picture.fence_value) }.os("ID3D12CommandQueue::Wait")?;
        let lists = [Some(list.cast::<ID3D12CommandList>().os("ID3D12CommandList")?)];
        unsafe { self.queue.ExecuteCommandLists(&lists) };
        self.value += 1;
        unsafe { self.queue.Signal(&self.fence, self.value) }.os("ID3D12CommandQueue::Signal")?;
        self.commands.submitted(set, self.value);
        let value = self.value;
        let completed = unsafe { self.fence.GetCompletedValue() };
        self.retired.retain(|(retired, _)| *retired > completed);
        self.retired
            .extend(keep.into_iter().map(|resource| (value, resource)));
        Ok(value)
    }
}

const fn viewport(rect: [f32; 4]) -> D3D12_VIEWPORT {
    D3D12_VIEWPORT {
        TopLeftX: rect[0],
        TopLeftY: rect[1],
        Width: rect[2],
        Height: rect[3],
        MinDepth: 0.0,
        MaxDepth: 1.0,
    }
}
