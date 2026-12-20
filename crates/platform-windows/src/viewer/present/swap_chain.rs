use openremote_media::{Size, Surface};
use windows::Win32::{
    Foundation::HANDLE,
    Graphics::{
        Direct3D12::{ID3D12CommandQueue, ID3D12Resource},
        Dxgi::{
            Common::{DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC},
            DXGI_MATRIX_3X2_F, DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1,
            DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT, DXGI_SWAP_EFFECT_FLIP_DISCARD,
            DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIFactory2, IDXGISwapChain1, IDXGISwapChain3,
        },
    },
};
use windows_core::Interface;

use crate::{
    error::{OsContext, WindowsError},
    gpu::Adapter,
    viewer::present::{layout, panel, pipeline::TARGET_FORMAT},
    win::handle::OwnedHandle,
};

pub(crate) const BACK_BUFFERS: u32 = 2;
const MAXIMUM_LATENCY: u32 = 1;

#[derive(Debug)]
pub(crate) struct SwapChain {
    chain: IDXGISwapChain3,
    waitable: OwnedHandle,
    size: Size,
}

impl SwapChain {
    pub(crate) fn new(
        adapter: &Adapter,
        queue: &ID3D12CommandQueue,
        surface: &Surface,
    ) -> Result<Self, WindowsError> {
        let factory: IDXGIFactory2 = unsafe { adapter.dxgi.GetParent() }.os("IDXGIAdapter1::GetParent")?;
        let size = drawable(surface.size);
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: size.w,
            Height: size.h,
            Format: TARGET_FORMAT,
            Stereo: false.into(),
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: BACK_BUFFERS,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            Flags: DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT
                .0
                .cast_unsigned(),
        };
        let chain: IDXGISwapChain1 =
            unsafe { factory.CreateSwapChainForComposition(queue, &raw const desc, None) }
                .os("IDXGIFactory2::CreateSwapChainForComposition")?;
        let chain: IDXGISwapChain3 = chain.cast().os("IDXGISwapChain3")?;
        unsafe { chain.SetMaximumFrameLatency(MAXIMUM_LATENCY) }
            .os("IDXGISwapChain2::SetMaximumFrameLatency")?;
        let waitable = OwnedHandle::new(unsafe { chain.GetFrameLatencyWaitableObject() });
        let swap_chain = Self {
            chain,
            waitable,
            size,
        };
        swap_chain.scale(surface.scale_milli)?;
        Ok(swap_chain)
    }

    pub(crate) fn attach(&self, panel: usize) -> Result<(), WindowsError> {
        panel::attach(panel, &self.chain)
    }

    pub(crate) const fn size(&self) -> Size {
        self.size
    }

    pub(crate) fn waitable(&self) -> HANDLE {
        self.waitable.get()
    }

    pub(crate) fn current(&self) -> u32 {
        unsafe { self.chain.GetCurrentBackBufferIndex() }
    }

    pub(crate) fn buffers(&self) -> Result<Vec<ID3D12Resource>, WindowsError> {
        (0..BACK_BUFFERS)
            .map(|index| unsafe { self.chain.GetBuffer(index) }.os("IDXGISwapChain::GetBuffer"))
            .collect()
    }

    pub(crate) fn resize(&mut self, size: Size, scale_milli: u32) -> Result<(), WindowsError> {
        let size = drawable(size);
        unsafe {
            self.chain.ResizeBuffers(
                0,
                size.w,
                size.h,
                DXGI_FORMAT_UNKNOWN,
                DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT,
            )
        }
        .os("IDXGISwapChain::ResizeBuffers")?;
        self.size = size;
        self.scale(scale_milli)
    }

    pub(crate) fn present(&self) -> Result<(), WindowsError> {
        unsafe { self.chain.Present(1, DXGI_PRESENT(0)) }
            .ok()
            .os("IDXGISwapChain::Present")
    }

    fn scale(&self, scale_milli: u32) -> Result<(), WindowsError> {
        let scale = layout::panel_scale(scale_milli);
        let matrix = DXGI_MATRIX_3X2_F {
            _11: scale,
            _22: scale,
            ..DXGI_MATRIX_3X2_F::default()
        };
        unsafe { self.chain.SetMatrixTransform(&raw const matrix) }.os("IDXGISwapChain2::SetMatrixTransform")
    }
}

const fn drawable(size: Size) -> Size {
    Size::new(
        if size.w == 0 { 1 } else { size.w },
        if size.h == 0 { 1 } else { size.h },
    )
}
