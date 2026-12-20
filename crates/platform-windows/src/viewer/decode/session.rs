use openremote_media::Size;
use windows::Win32::{
    Graphics::{
        Direct3D12::{
            D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE, D3D12_RESOURCE_FLAG_NONE,
            D3D12_RESOURCE_FLAG_VIDEO_DECODE_REFERENCE_ONLY, D3D12_RESOURCE_FLAGS, ID3D12Device, ID3D12Fence,
            ID3D12Resource,
        },
        Dxgi::Common::{DXGI_FORMAT, DXGI_RATIONAL},
    },
    Media::MediaFoundation::{D3D12_VIDEO_DECODER_HEAP_DESC, ID3D12VideoDecoderHeap, ID3D12VideoDevice},
};

use super::{caps, d3d12, job::Geometry, profile::Profile, slots::Guards};
use crate::error::{OsContext, WindowsError};

const OUTPUTS: usize = 3;

#[derive(Debug, Clone)]
pub(crate) struct Target {
    pub(crate) guard: usize,
    pub(crate) output: ID3D12Resource,
    pub(crate) reference: Option<ID3D12Resource>,
}

#[derive(Debug)]
struct Outputs {
    textures: Vec<ID3D12Resource>,
    next: usize,
}

#[derive(Debug)]
pub(crate) struct Session {
    geometry: Geometry,
    heap: ID3D12VideoDecoderHeap,
    slots: Vec<ID3D12Resource>,
    outputs: Option<Outputs>,
    guards: Guards<ID3D12Fence>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Setup<'a> {
    pub(crate) device: &'a ID3D12Device,
    pub(crate) video: &'a ID3D12VideoDevice,
    pub(crate) profile: Profile,
    pub(crate) rate: DXGI_RATIONAL,
}

impl Session {
    pub(crate) fn new(setup: Setup<'_>, geometry: Geometry) -> Result<Self, WindowsError> {
        let Setup {
            device,
            video,
            profile,
            rate,
        } = setup;
        let support = caps::support(video, profile, profile.texture_size(geometry.coded, false), rate)?
            .ok_or(WindowsError::Unsupported("decoding a stream of this size"))?;
        let size = profile.texture_size(geometry.coded, support.height_multiple_of_32);
        let format = caps::output_format(profile);
        let heap = heap(setup, size, geometry.slots)?;
        let slot_flags = if support.reference_only {
            D3D12_RESOURCE_FLAG_VIDEO_DECODE_REFERENCE_ONLY | D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE
        } else {
            D3D12_RESOURCE_FLAG_NONE
        };
        let slots = textures(device, geometry.slots, size, format, slot_flags)?;
        let outputs = if support.reference_only {
            Some(Outputs {
                textures: textures(device, OUTPUTS, size, format, D3D12_RESOURCE_FLAG_NONE)?,
                next: 0,
            })
        } else {
            None
        };
        let guarded = outputs
            .as_ref()
            .map_or(slots.len(), |outputs| outputs.textures.len());
        Ok(Self {
            geometry,
            heap,
            slots,
            outputs,
            guards: Guards::new(guarded),
        })
    }

    pub(crate) fn geometry(&self) -> Geometry {
        self.geometry
    }

    pub(crate) fn heap(&self) -> &ID3D12VideoDecoderHeap {
        &self.heap
    }

    pub(crate) fn slots(&self) -> &[ID3D12Resource] {
        &self.slots
    }

    pub(crate) fn references(&self, slots: &[usize]) -> Result<Vec<ID3D12Resource>, WindowsError> {
        slots
            .iter()
            .map(|&slot| self.slots.get(slot).cloned().ok_or(WindowsError::Bitstream))
            .collect()
    }

    pub(crate) fn target(&mut self, slot: usize) -> Result<Target, WindowsError> {
        let decoded = self.slots.get(slot).cloned().ok_or(WindowsError::Bitstream)?;
        let Some(outputs) = self.outputs.as_mut() else {
            return Ok(Target {
                guard: slot,
                output: decoded,
                reference: None,
            });
        };
        let guard = outputs.next;
        outputs.next = (guard + 1) % outputs.textures.len();
        let output = outputs
            .textures
            .get(guard)
            .cloned()
            .ok_or(WindowsError::Bitstream)?;
        Ok(Target {
            guard,
            output,
            reference: Some(decoded),
        })
    }

    pub(crate) fn take_guard(&mut self, guard: usize) -> Option<(ID3D12Fence, u64)> {
        self.guards.take(guard)
    }

    pub(crate) fn hand_out(&mut self, guard: usize) {
        self.guards.hand_out(guard);
    }

    pub(crate) fn release(&mut self, fence: &ID3D12Fence, value: u64) {
        self.guards.release(fence, value);
    }
}

fn heap(setup: Setup<'_>, size: Size, slots: usize) -> Result<ID3D12VideoDecoderHeap, WindowsError> {
    let desc = D3D12_VIDEO_DECODER_HEAP_DESC {
        NodeMask: 0,
        Configuration: caps::configuration(setup.profile),
        DecodeWidth: size.w,
        DecodeHeight: size.h,
        Format: caps::output_format(setup.profile),
        FrameRate: setup.rate,
        BitRate: 0,
        MaxDecodePictureBufferCount: u32::try_from(slots).map_err(|_| WindowsError::Bitstream)?,
    };
    unsafe { setup.video.CreateVideoDecoderHeap(&raw const desc) }
        .os("ID3D12VideoDevice::CreateVideoDecoderHeap")
}

fn textures(
    device: &ID3D12Device,
    count: usize,
    size: Size,
    format: DXGI_FORMAT,
    flags: D3D12_RESOURCE_FLAGS,
) -> Result<Vec<ID3D12Resource>, WindowsError> {
    (0..count)
        .map(|_| d3d12::texture(device, size, format, flags))
        .collect()
}
