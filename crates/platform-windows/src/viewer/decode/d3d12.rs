use std::{ffi::c_void, mem::ManuallyDrop};

use openremote_media::Size;
use windows::Win32::{
    Graphics::{
        Direct3D12::{
            D3D12_COMMAND_LIST_TYPE_VIDEO_DECODE, D3D12_COMMAND_QUEUE_DESC, D3D12_COMMAND_QUEUE_FLAG_NONE,
            D3D12_CPU_PAGE_PROPERTY_UNKNOWN, D3D12_FENCE_FLAG_NONE, D3D12_HEAP_FLAG_NONE,
            D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE, D3D12_HEAP_TYPE_DEFAULT, D3D12_HEAP_TYPE_UPLOAD,
            D3D12_MEMORY_POOL_UNKNOWN, D3D12_RANGE, D3D12_RESOURCE_BARRIER, D3D12_RESOURCE_BARRIER_0,
            D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES, D3D12_RESOURCE_BARRIER_FLAG_NONE,
            D3D12_RESOURCE_BARRIER_TYPE_TRANSITION, D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_BUFFER,
            D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_FLAGS,
            D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_GENERIC_READ, D3D12_RESOURCE_STATES,
            D3D12_RESOURCE_TRANSITION_BARRIER, D3D12_TEXTURE_LAYOUT_ROW_MAJOR, D3D12_TEXTURE_LAYOUT_UNKNOWN,
            ID3D12CommandAllocator, ID3D12CommandList, ID3D12CommandQueue, ID3D12Device, ID3D12Fence,
            ID3D12PipelineState, ID3D12Resource,
        },
        Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC},
    },
    Media::MediaFoundation::ID3D12VideoDecodeCommandList,
};
use windows_core::Interface;

use crate::error::{OsContext, WindowsError};

const SINGLE_SAMPLE: DXGI_SAMPLE_DESC = DXGI_SAMPLE_DESC { Count: 1, Quality: 0 };
const NOTHING_READ: D3D12_RANGE = D3D12_RANGE { Begin: 0, End: 0 };

pub(crate) fn borrowed<T: Interface>(object: &T) -> ManuallyDrop<Option<T>> {
    unsafe { std::mem::transmute_copy(object) }
}

pub(crate) fn transition(
    resource: &ID3D12Resource,
    before: D3D12_RESOURCE_STATES,
    after: D3D12_RESOURCE_STATES,
) -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            Transition: ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                pResource: borrowed(resource),
                Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                StateBefore: before,
                StateAfter: after,
            }),
        },
    }
}

pub(crate) fn queue(device: &ID3D12Device) -> Result<ID3D12CommandQueue, WindowsError> {
    let desc = D3D12_COMMAND_QUEUE_DESC {
        Type: D3D12_COMMAND_LIST_TYPE_VIDEO_DECODE,
        Priority: 0,
        Flags: D3D12_COMMAND_QUEUE_FLAG_NONE,
        NodeMask: 0,
    };
    unsafe { device.CreateCommandQueue(&raw const desc) }.os("ID3D12Device::CreateCommandQueue")
}

pub(crate) fn fence(device: &ID3D12Device) -> Result<ID3D12Fence, WindowsError> {
    unsafe { device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.os("ID3D12Device::CreateFence")
}

pub(crate) fn allocator(device: &ID3D12Device) -> Result<ID3D12CommandAllocator, WindowsError> {
    unsafe { device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_VIDEO_DECODE) }
        .os("ID3D12Device::CreateCommandAllocator")
}

pub(crate) fn command_list(
    device: &ID3D12Device,
    allocator: &ID3D12CommandAllocator,
) -> Result<ID3D12VideoDecodeCommandList, WindowsError> {
    let list: ID3D12VideoDecodeCommandList = unsafe {
        device.CreateCommandList(
            0,
            D3D12_COMMAND_LIST_TYPE_VIDEO_DECODE,
            allocator,
            None::<&ID3D12PipelineState>,
        )
    }
    .os("ID3D12Device::CreateCommandList")?;
    unsafe { list.Close() }.os("ID3D12VideoDecodeCommandList::Close")?;
    Ok(list)
}

pub(crate) fn submit(
    queue: &ID3D12CommandQueue,
    list: &ID3D12VideoDecodeCommandList,
    fence: &ID3D12Fence,
    value: u64,
) -> Result<(), WindowsError> {
    let list: ID3D12CommandList = list.cast().os("ID3D12VideoDecodeCommandList::QueryInterface")?;
    unsafe { queue.ExecuteCommandLists(&[Some(list)]) };
    unsafe { queue.Signal(fence, value) }.os("ID3D12CommandQueue::Signal")
}

pub(crate) fn texture(
    device: &ID3D12Device,
    size: Size,
    format: DXGI_FORMAT,
    flags: D3D12_RESOURCE_FLAGS,
) -> Result<ID3D12Resource, WindowsError> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Alignment: 0,
        Width: u64::from(size.w),
        Height: size.h,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: SINGLE_SAMPLE,
        Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
        Flags: flags,
    };
    committed(
        device,
        D3D12_HEAP_TYPE_DEFAULT,
        &desc,
        D3D12_RESOURCE_STATE_COMMON,
    )
}

pub(crate) fn upload_buffer(device: &ID3D12Device, bytes: u64) -> Result<ID3D12Resource, WindowsError> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Alignment: 0,
        Width: bytes.max(1),
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: DXGI_FORMAT_UNKNOWN,
        SampleDesc: SINGLE_SAMPLE,
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: D3D12_RESOURCE_FLAG_NONE,
    };
    committed(
        device,
        D3D12_HEAP_TYPE_UPLOAD,
        &desc,
        D3D12_RESOURCE_STATE_GENERIC_READ,
    )
}

fn committed(
    device: &ID3D12Device,
    heap: D3D12_HEAP_TYPE,
    desc: &D3D12_RESOURCE_DESC,
    state: D3D12_RESOURCE_STATES,
) -> Result<ID3D12Resource, WindowsError> {
    let properties = D3D12_HEAP_PROPERTIES {
        Type: heap,
        CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_UNKNOWN,
        MemoryPoolPreference: D3D12_MEMORY_POOL_UNKNOWN,
        CreationNodeMask: 0,
        VisibleNodeMask: 0,
    };
    let mut resource: Option<ID3D12Resource> = None;
    unsafe {
        device.CreateCommittedResource(
            &raw const properties,
            D3D12_HEAP_FLAG_NONE,
            desc,
            state,
            None,
            &raw mut resource,
        )
    }
    .os("ID3D12Device::CreateCommittedResource")?;
    resource.ok_or(WindowsError::Unavailable("a video decode resource"))
}

pub(crate) fn fill(buffer: &ID3D12Resource, bytes: &[u8]) -> Result<(), WindowsError> {
    let memory = map(buffer)?;
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), memory.cast::<u8>(), bytes.len()) };
    unsafe { buffer.Unmap(0, None) };
    Ok(())
}

fn map(buffer: &ID3D12Resource) -> Result<*mut c_void, WindowsError> {
    let mut memory: *mut c_void = std::ptr::null_mut();
    unsafe { buffer.Map(0, Some(std::ptr::from_ref(&NOTHING_READ)), Some(&raw mut memory)) }
        .os("ID3D12Resource::Map")?;
    if memory.is_null() {
        return Err(WindowsError::Unavailable("mapped bitstream memory"));
    }
    Ok(memory)
}
