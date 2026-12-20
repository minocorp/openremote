use std::{ffi::c_void, mem::ManuallyDrop};

use openremote_media::{Rect, Size};
use windows::Win32::{
    Foundation::RECT,
    Graphics::{
        Direct3D12::{
            D3D12_CLEAR_VALUE, D3D12_CLEAR_VALUE_0, D3D12_CPU_PAGE_PROPERTY_UNKNOWN, D3D12_HEAP_FLAG_NONE,
            D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE, D3D12_HEAP_TYPE_DEFAULT, D3D12_MEMORY_POOL_UNKNOWN,
            D3D12_PLACED_SUBRESOURCE_FOOTPRINT, D3D12_RANGE, D3D12_RESOURCE_BARRIER,
            D3D12_RESOURCE_BARRIER_0, D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
            D3D12_RESOURCE_BARRIER_FLAG_NONE, D3D12_RESOURCE_BARRIER_TYPE_TRANSITION, D3D12_RESOURCE_DESC,
            D3D12_RESOURCE_DIMENSION_BUFFER, D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET, D3D12_RESOURCE_FLAG_NONE,
            D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATES, D3D12_RESOURCE_TRANSITION_BARRIER,
            D3D12_SUBRESOURCE_FOOTPRINT, D3D12_TEXTURE_COPY_LOCATION, D3D12_TEXTURE_COPY_LOCATION_0,
            D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            D3D12_TEXTURE_LAYOUT_ROW_MAJOR, D3D12_TEXTURE_LAYOUT_UNKNOWN, ID3D12Device,
            ID3D12GraphicsCommandList, ID3D12Resource,
        },
        Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC},
    },
};
use windows_core::Interface;

use crate::error::{OsContext, WindowsError};

const NOTHING: D3D12_RANGE = D3D12_RANGE { Begin: 0, End: 0 };
const SINGLE_SAMPLE: DXGI_SAMPLE_DESC = DXGI_SAMPLE_DESC { Count: 1, Quality: 0 };

pub(crate) fn borrowed<T: Interface>(object: &T) -> ManuallyDrop<Option<T>> {
    unsafe { std::mem::transmute_copy(object) }
}

pub(crate) fn render_target(
    device: &ID3D12Device,
    size: Size,
    format: DXGI_FORMAT,
    clear: [f32; 4],
) -> Result<ID3D12Resource, WindowsError> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Alignment: 0,
        Width: u64::from(size.w.max(1)),
        Height: size.h.max(1),
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: SINGLE_SAMPLE,
        Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
        Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
    };
    let clear = D3D12_CLEAR_VALUE {
        Format: format,
        Anonymous: D3D12_CLEAR_VALUE_0 { Color: clear },
    };
    committed(
        device,
        D3D12_HEAP_TYPE_DEFAULT,
        &desc,
        D3D12_RESOURCE_STATE_RENDER_TARGET,
        Some(&clear),
    )
}

pub(crate) fn buffer(
    device: &ID3D12Device,
    heap: D3D12_HEAP_TYPE,
    bytes: u64,
    state: D3D12_RESOURCE_STATES,
) -> Result<ID3D12Resource, WindowsError> {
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
    committed(device, heap, &desc, state, None)
}

fn committed(
    device: &ID3D12Device,
    heap: D3D12_HEAP_TYPE,
    desc: &D3D12_RESOURCE_DESC,
    state: D3D12_RESOURCE_STATES,
    clear: Option<&D3D12_CLEAR_VALUE>,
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
            clear.map(std::ptr::from_ref),
            &raw mut resource,
        )
    }
    .os("ID3D12Device::CreateCommittedResource")?;
    resource.ok_or(WindowsError::Unavailable("a Direct3D 12 resource"))
}

pub(crate) fn extent(texture: &ID3D12Resource) -> Size {
    let desc = unsafe { texture.GetDesc() };
    Size::new(u32::try_from(desc.Width).unwrap_or(u32::MAX), desc.Height)
}

pub(crate) fn write(
    buffer: &ID3D12Resource,
    length: usize,
    fill: impl FnOnce(&mut [u8]),
) -> Result<(), WindowsError> {
    let memory = map(buffer, &NOTHING)?;
    fill(unsafe { std::slice::from_raw_parts_mut(memory.cast::<u8>(), length) });
    unsafe { buffer.Unmap(0, None) };
    Ok(())
}

pub(crate) fn read(buffer: &ID3D12Resource, length: usize) -> Result<Vec<u8>, WindowsError> {
    let memory = map(
        buffer,
        &D3D12_RANGE {
            Begin: 0,
            End: length,
        },
    )?;
    let bytes = unsafe { std::slice::from_raw_parts(memory.cast::<u8>().cast_const(), length) }.to_vec();
    unsafe { buffer.Unmap(0, Some(std::ptr::from_ref(&NOTHING))) };
    Ok(bytes)
}

fn map(buffer: &ID3D12Resource, read: &D3D12_RANGE) -> Result<*mut c_void, WindowsError> {
    let mut memory: *mut c_void = std::ptr::null_mut();
    unsafe { buffer.Map(0, Some(std::ptr::from_ref(read)), Some(&raw mut memory)) }
        .os("ID3D12Resource::Map")?;
    if memory.is_null() {
        return Err(WindowsError::Unavailable("mapped GPU memory"));
    }
    Ok(memory)
}

pub(crate) fn transition(
    list: &ID3D12GraphicsCommandList,
    resource: &ID3D12Resource,
    before: D3D12_RESOURCE_STATES,
    after: D3D12_RESOURCE_STATES,
) {
    if before == after {
        return;
    }
    let barrier = D3D12_RESOURCE_BARRIER {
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
    };
    unsafe { list.ResourceBarrier(&[barrier]) };
}

pub(crate) fn subresource(texture: &ID3D12Resource) -> D3D12_TEXTURE_COPY_LOCATION {
    D3D12_TEXTURE_COPY_LOCATION {
        pResource: borrowed(texture),
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
    }
}

pub(crate) fn rows(
    buffer: &ID3D12Resource,
    format: DXGI_FORMAT,
    size: Size,
    pitch: u32,
) -> D3D12_TEXTURE_COPY_LOCATION {
    D3D12_TEXTURE_COPY_LOCATION {
        pResource: borrowed(buffer),
        Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
            PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                Offset: 0,
                Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                    Format: format,
                    Width: size.w,
                    Height: size.h,
                    Depth: 1,
                    RowPitch: pitch,
                },
            },
        },
    }
}

pub(crate) fn copy(
    list: &ID3D12GraphicsCommandList,
    destination: &D3D12_TEXTURE_COPY_LOCATION,
    at: (u32, u32),
    source: &D3D12_TEXTURE_COPY_LOCATION,
) {
    unsafe { list.CopyTextureRegion(destination, at.0, at.1, 0, source, None) };
}

pub(crate) fn rect(rect: Rect) -> RECT {
    RECT {
        left: signed(rect.x),
        top: signed(rect.y),
        right: signed(rect.x.saturating_add(rect.w)),
        bottom: signed(rect.y.saturating_add(rect.h)),
    }
}

fn signed(value: u32) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}
