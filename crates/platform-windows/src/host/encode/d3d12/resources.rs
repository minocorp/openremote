use std::{
    ffi::c_void,
    mem::{ManuallyDrop, transmute_copy},
    ptr,
};

use openremote_media::Size;
use windows::{
    Win32::Graphics::{
        Direct3D12::{
            D3D12_HEAP_FLAG_NONE, D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE_DEFAULT, D3D12_HEAP_TYPE_READBACK,
            D3D12_RANGE, D3D12_RESOURCE_BARRIER, D3D12_RESOURCE_BARRIER_0,
            D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES, D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
            D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_BUFFER, D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            D3D12_RESOURCE_FLAGS, D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATES,
            D3D12_RESOURCE_TRANSITION_BARRIER, D3D12_TEXTURE_LAYOUT_ROW_MAJOR, ID3D12Device, ID3D12Resource,
        },
        Dxgi::Common::{DXGI_FORMAT, DXGI_SAMPLE_DESC},
    },
    core::Interface,
};

use crate::error::{OsContext, WindowsError};

pub(crate) const WHOLE: u32 = D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Memory {
    Gpu,
    Readback,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Usage<'a> {
    pub(crate) resource: &'a ID3D12Resource,
    pub(crate) subresource: u32,
    pub(crate) state: D3D12_RESOURCE_STATES,
}

impl<'a> Usage<'a> {
    pub(crate) const fn whole(resource: &'a ID3D12Resource, state: D3D12_RESOURCE_STATES) -> Self {
        Self {
            resource,
            subresource: WHOLE,
            state,
        }
    }
}

pub(crate) fn buffer(
    device: &ID3D12Device,
    size: u64,
    memory: Memory,
) -> Result<ID3D12Resource, WindowsError> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: single_sample(),
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..Default::default()
    };
    committed(device, &heap(device, memory), &desc)
}

pub(crate) fn texture(
    device: &ID3D12Device,
    size: Size,
    format: DXGI_FORMAT,
    layers: u16,
    flags: D3D12_RESOURCE_FLAGS,
) -> Result<ID3D12Resource, WindowsError> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: u64::from(size.w),
        Height: size.h,
        DepthOrArraySize: layers,
        MipLevels: 1,
        Format: format,
        SampleDesc: single_sample(),
        Flags: flags,
        ..Default::default()
    };
    committed(device, &heap(device, Memory::Gpu), &desc)
}

pub(crate) fn read(resource: &ID3D12Resource, length: usize) -> Result<Vec<u8>, WindowsError> {
    let range = D3D12_RANGE {
        Begin: 0,
        End: length,
    };
    let mut data: *mut c_void = ptr::null_mut();
    unsafe { resource.Map(0, Some(&raw const range), Some(&raw mut data)) }.os("ID3D12Resource::Map")?;
    let bytes = copy_mapped(data, length);
    let nothing = D3D12_RANGE::default();
    unsafe { resource.Unmap(0, Some(&raw const nothing)) };
    bytes.ok_or(WindowsError::Unavailable("mapped GPU memory"))
}

pub(crate) fn enter(usages: &[Usage<'_>]) -> Vec<D3D12_RESOURCE_BARRIER> {
    usages
        .iter()
        .map(|usage| transition(usage, D3D12_RESOURCE_STATE_COMMON, usage.state))
        .collect()
}

pub(crate) fn leave(usages: &[Usage<'_>]) -> Vec<D3D12_RESOURCE_BARRIER> {
    usages
        .iter()
        .map(|usage| transition(usage, usage.state, D3D12_RESOURCE_STATE_COMMON))
        .collect()
}

pub(crate) fn transition(
    usage: &Usage<'_>,
    before: D3D12_RESOURCE_STATES,
    after: D3D12_RESOURCE_STATES,
) -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            Transition: ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                pResource: borrowed(usage.resource),
                Subresource: usage.subresource,
                StateBefore: before,
                StateAfter: after,
            }),
        },
        ..Default::default()
    }
}

pub(crate) fn borrowed<T: Interface>(interface: &T) -> ManuallyDrop<Option<T>> {
    unsafe { transmute_copy(interface) }
}

fn heap(device: &ID3D12Device, memory: Memory) -> D3D12_HEAP_PROPERTIES {
    match memory {
        Memory::Gpu => D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_DEFAULT,
            ..Default::default()
        },
        Memory::Readback => unsafe { device.GetCustomHeapProperties(0, D3D12_HEAP_TYPE_READBACK) },
    }
}

fn committed(
    device: &ID3D12Device,
    heap: &D3D12_HEAP_PROPERTIES,
    desc: &D3D12_RESOURCE_DESC,
) -> Result<ID3D12Resource, WindowsError> {
    let mut resource: Option<ID3D12Resource> = None;
    unsafe {
        device.CreateCommittedResource(
            ptr::from_ref(heap),
            D3D12_HEAP_FLAG_NONE,
            ptr::from_ref(desc),
            D3D12_RESOURCE_STATE_COMMON,
            None,
            &raw mut resource,
        )
    }
    .os("ID3D12Device::CreateCommittedResource")?;
    resource.ok_or(WindowsError::Unavailable("a GPU resource"))
}

const fn single_sample() -> DXGI_SAMPLE_DESC {
    DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }
}

fn copy_mapped(data: *mut c_void, length: usize) -> Option<Vec<u8>> {
    if data.is_null() {
        return None;
    }
    Some(unsafe { std::slice::from_raw_parts(data.cast::<u8>().cast_const(), length) }.to_vec())
}
