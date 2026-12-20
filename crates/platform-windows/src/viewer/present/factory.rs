use std::sync::{Arc, Mutex};

use openremote_media::{CallError, CodecCaps, Presenter, PresenterFactory, PresenterSink, Surface};
use windows::Win32::Graphics::Direct3D12::{
    D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_COMMAND_QUEUE_DESC, D3D12_COMMAND_QUEUE_FLAG_NONE,
    D3D12_COMMAND_QUEUE_PRIORITY_HIGH, ID3D12CommandQueue, ID3D12Device,
};

use crate::{
    error::{OsContext, WindowsError},
    gpu::{Adapter, d3d12_device},
    viewer::{
        decode::decode_caps,
        present::{
            pipeline::Pipeline, presenter::D3d12Presenter, renderer::Renderer, screen::Parts, stats::Meter,
            swap_chain::SwapChain,
        },
    },
};

#[derive(Debug, Clone)]
pub struct D3d12PresenterFactory {
    adapter: Adapter,
    device: ID3D12Device,
    pipeline: Pipeline,
}

impl D3d12PresenterFactory {
    pub fn new() -> Result<Self, WindowsError> {
        let adapter = Adapter::preferred()?;
        let device = d3d12_device(&adapter)?;
        let pipeline = Pipeline::new(&device)?;
        Ok(Self {
            adapter,
            device,
            pipeline,
        })
    }

    pub fn caps(&self) -> CodecCaps {
        CodecCaps {
            encode: Vec::new(),
            decode: decode_caps(&self.device),
            probed_with: self.adapter.identity(),
        }
    }

    fn presenter(
        &self,
        surface: &Surface,
        sink: Arc<dyn PresenterSink>,
    ) -> Result<D3d12Presenter, WindowsError> {
        if surface.handle == 0 {
            return Err(WindowsError::Unavailable("the swap chain panel"));
        }
        let queue = direct_queue(&self.device)?;
        let swap_chain = SwapChain::new(&self.adapter, &queue, surface)?;
        let buffers = swap_chain.buffers()?;
        let renderer = Renderer::new(&self.device, queue, self.pipeline.clone())?;
        renderer.view_back_buffers(&buffers);
        swap_chain.attach(surface.handle)?;
        D3d12Presenter::start(Parts {
            device: self.device.clone(),
            renderer,
            swap_chain,
            buffers,
            meter: Arc::new(Mutex::new(Meter::default())),
            sink,
        })
    }
}

impl PresenterFactory for D3d12PresenterFactory {
    fn create(
        &self,
        surface: Surface,
        sink: Box<dyn PresenterSink>,
    ) -> Result<Box<dyn Presenter>, CallError> {
        Ok(Box::new(self.presenter(&surface, Arc::from(sink))?))
    }
}

fn direct_queue(device: &ID3D12Device) -> Result<ID3D12CommandQueue, WindowsError> {
    let desc = D3D12_COMMAND_QUEUE_DESC {
        Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
        Priority: D3D12_COMMAND_QUEUE_PRIORITY_HIGH.0,
        Flags: D3D12_COMMAND_QUEUE_FLAG_NONE,
        NodeMask: 0,
    };
    unsafe { device.CreateCommandQueue(&raw const desc) }.os("ID3D12Device::CreateCommandQueue")
}
