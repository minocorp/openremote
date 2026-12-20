use std::time::Duration;

use windows::Win32::{
    Graphics::Direct3D12::{
        D3D12_COMMAND_LIST_TYPE, D3D12_COMMAND_LIST_TYPE_COMPUTE, D3D12_COMMAND_LIST_TYPE_VIDEO_ENCODE,
        D3D12_COMMAND_QUEUE_DESC, D3D12_FENCE_FLAG_NONE, ID3D12CommandAllocator, ID3D12CommandList,
        ID3D12CommandQueue, ID3D12Device, ID3D12Fence, ID3D12GraphicsCommandList, ID3D12PipelineState,
    },
    Media::MediaFoundation::ID3D12VideoEncodeCommandList2,
};

use crate::{
    error::{OsContext, WindowsError},
    gpu::wait_for_fence,
};

const GPU_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug)]
pub(crate) struct Queues {
    pub(crate) compute: ID3D12GraphicsCommandList,
    pub(crate) encode: ID3D12VideoEncodeCommandList2,
    compute_queue: ID3D12CommandQueue,
    compute_allocator: ID3D12CommandAllocator,
    encode_queue: ID3D12CommandQueue,
    encode_allocator: ID3D12CommandAllocator,
    fence: ID3D12Fence,
    value: u64,
}

impl Queues {
    pub(crate) fn new(device: &ID3D12Device) -> Result<Self, WindowsError> {
        let compute_allocator = allocator(device, D3D12_COMMAND_LIST_TYPE_COMPUTE)?;
        let encode_allocator = allocator(device, D3D12_COMMAND_LIST_TYPE_VIDEO_ENCODE)?;
        let compute: ID3D12GraphicsCommandList =
            list(device, D3D12_COMMAND_LIST_TYPE_COMPUTE, &compute_allocator)?;
        let encode: ID3D12VideoEncodeCommandList2 =
            list(device, D3D12_COMMAND_LIST_TYPE_VIDEO_ENCODE, &encode_allocator)?;
        let queues = Self {
            compute_queue: queue(device, D3D12_COMMAND_LIST_TYPE_COMPUTE)?,
            encode_queue: queue(device, D3D12_COMMAND_LIST_TYPE_VIDEO_ENCODE)?,
            fence: unsafe { device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.os("ID3D12Device::CreateFence")?,
            compute,
            encode,
            compute_allocator,
            encode_allocator,
            value: 0,
        };
        queues.close()?;
        Ok(queues)
    }

    pub(crate) fn settle(&self) -> Result<(), WindowsError> {
        wait_for_fence(&self.fence, self.value, GPU_TIMEOUT)
    }

    pub(crate) fn begin(&self) -> Result<(), WindowsError> {
        unsafe { self.compute_allocator.Reset() }.os("ID3D12CommandAllocator::Reset")?;
        unsafe {
            self.compute
                .Reset(&self.compute_allocator, None::<&ID3D12PipelineState>)
        }
        .os("ID3D12GraphicsCommandList::Reset")?;
        unsafe { self.encode_allocator.Reset() }.os("ID3D12CommandAllocator::Reset")?;
        unsafe { self.encode.Reset(&self.encode_allocator) }.os("ID3D12VideoEncodeCommandList::Reset")
    }

    pub(crate) fn close(&self) -> Result<(), WindowsError> {
        let compute = unsafe { self.compute.Close() }.os("ID3D12GraphicsCommandList::Close");
        let encode = unsafe { self.encode.Close() }.os("ID3D12VideoEncodeCommandList::Close");
        compute.and(encode)
    }

    pub(crate) fn submit(&mut self, source: &ID3D12Fence, ready: u64) -> Result<(), WindowsError> {
        let converted = self.value + 1;
        let encoded = self.value + 2;
        let compute: ID3D12CommandList = self.compute.clone().into();
        let encode: ID3D12CommandList = self.encode.clone().into();
        unsafe { self.compute_queue.Wait(source, ready) }.os("ID3D12CommandQueue::Wait")?;
        unsafe { self.compute_queue.ExecuteCommandLists(&[Some(compute)]) };
        unsafe { self.compute_queue.Signal(&self.fence, converted) }.os("ID3D12CommandQueue::Signal")?;
        self.value = converted;
        unsafe { self.encode_queue.Wait(&self.fence, converted) }.os("ID3D12CommandQueue::Wait")?;
        unsafe { self.encode_queue.ExecuteCommandLists(&[Some(encode)]) };
        unsafe { self.encode_queue.Signal(&self.fence, encoded) }.os("ID3D12CommandQueue::Signal")?;
        self.value = encoded;
        self.settle()
    }
}

fn queue(device: &ID3D12Device, kind: D3D12_COMMAND_LIST_TYPE) -> Result<ID3D12CommandQueue, WindowsError> {
    let desc = D3D12_COMMAND_QUEUE_DESC {
        Type: kind,
        ..Default::default()
    };
    unsafe { device.CreateCommandQueue(&raw const desc) }.os("ID3D12Device::CreateCommandQueue")
}

fn allocator(
    device: &ID3D12Device,
    kind: D3D12_COMMAND_LIST_TYPE,
) -> Result<ID3D12CommandAllocator, WindowsError> {
    unsafe { device.CreateCommandAllocator(kind) }.os("ID3D12Device::CreateCommandAllocator")
}

fn list<T: windows::core::Interface>(
    device: &ID3D12Device,
    kind: D3D12_COMMAND_LIST_TYPE,
    allocator: &ID3D12CommandAllocator,
) -> Result<T, WindowsError> {
    unsafe { device.CreateCommandList(0, kind, allocator, None::<&ID3D12PipelineState>) }
        .os("ID3D12Device::CreateCommandList")
}
