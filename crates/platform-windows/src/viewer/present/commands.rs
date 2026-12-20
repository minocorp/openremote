use std::time::Duration;

use windows::Win32::Graphics::Direct3D12::{
    D3D12_COMMAND_LIST_TYPE_DIRECT, ID3D12CommandAllocator, ID3D12Device, ID3D12Fence,
    ID3D12GraphicsCommandList, ID3D12PipelineState,
};

use crate::{
    error::{OsContext, WindowsError},
    gpu::wait_for_fence,
    viewer::present::heaps::SETS,
};

const REUSE_WAIT: Duration = Duration::from_secs(2);

#[derive(Debug)]
pub(crate) struct Commands {
    list: ID3D12GraphicsCommandList,
    allocators: [ID3D12CommandAllocator; SETS as usize],
    pending: [u64; SETS as usize],
    next: u32,
}

impl Commands {
    pub(crate) fn new(device: &ID3D12Device, state: &ID3D12PipelineState) -> Result<Self, WindowsError> {
        let allocators = [allocator(device)?, allocator(device)?];
        let list: ID3D12GraphicsCommandList =
            unsafe { device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocators[0], state) }
                .os("ID3D12Device::CreateCommandList")?;
        unsafe { list.Close() }.os("ID3D12GraphicsCommandList::Close")?;
        Ok(Self {
            list,
            allocators,
            pending: [0; SETS as usize],
            next: 0,
        })
    }

    pub(crate) fn begin(
        &mut self,
        fence: &ID3D12Fence,
        state: &ID3D12PipelineState,
    ) -> Result<(u32, ID3D12GraphicsCommandList), WindowsError> {
        let set = self.next;
        self.next = (set + 1) % SETS;
        wait_for_fence(fence, self.pending[set as usize], REUSE_WAIT)?;
        let allocator = &self.allocators[set as usize];
        unsafe { allocator.Reset() }.os("ID3D12CommandAllocator::Reset")?;
        unsafe { self.list.Reset(allocator, state) }.os("ID3D12GraphicsCommandList::Reset")?;
        Ok((set, self.list.clone()))
    }

    pub(crate) fn close(&self) -> Result<(), WindowsError> {
        unsafe { self.list.Close() }.os("ID3D12GraphicsCommandList::Close")
    }

    pub(crate) fn submitted(&mut self, set: u32, value: u64) {
        self.pending[set as usize] = value;
    }
}

fn allocator(device: &ID3D12Device) -> Result<ID3D12CommandAllocator, WindowsError> {
    unsafe { device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT) }
        .os("ID3D12Device::CreateCommandAllocator")
}
