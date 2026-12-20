use windows::Win32::Graphics::{
    Direct3D12::{
        D3D12_BUFFER_SRV, D3D12_BUFFER_SRV_FLAG_NONE, D3D12_COMPARISON_FUNC_NEVER,
        D3D12_CPU_DESCRIPTOR_HANDLE, D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING, D3D12_DESCRIPTOR_HEAP_DESC,
        D3D12_DESCRIPTOR_HEAP_FLAG_NONE, D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
        D3D12_DESCRIPTOR_HEAP_FLAGS, D3D12_DESCRIPTOR_HEAP_TYPE, D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
        D3D12_DESCRIPTOR_HEAP_TYPE_RTV, D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER, D3D12_FILTER_MIN_MAG_MIP_LINEAR,
        D3D12_FLOAT32_MAX, D3D12_GPU_DESCRIPTOR_HANDLE, D3D12_SAMPLER_DESC, D3D12_SHADER_RESOURCE_VIEW_DESC,
        D3D12_SHADER_RESOURCE_VIEW_DESC_0, D3D12_SRV_DIMENSION_BUFFER, D3D12_SRV_DIMENSION_TEXTURE2D,
        D3D12_TEX2D_SRV, D3D12_TEXTURE_ADDRESS_MODE_CLAMP, ID3D12DescriptorHeap, ID3D12Device,
        ID3D12GraphicsCommandList, ID3D12Resource,
    },
    Dxgi::Common::{
        DXGI_FORMAT, DXGI_FORMAT_AYUV, DXGI_FORMAT_NV12, DXGI_FORMAT_R8_UNORM, DXGI_FORMAT_R8G8_UNORM,
        DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_UNKNOWN,
    },
};

use crate::{
    error::{OsContext, WindowsError},
    viewer::present::{
        pipeline::{SAMPLER_SLOTS, SAMPLER_TABLE, TEXTURE_TABLE, TEXTURES},
        swap_chain::BACK_BUFFERS,
        views::{AYUV_CHROMA, AYUV_LUMA, component_mapping},
    },
};

pub(crate) const SETS: u32 = 2;
pub(crate) const OVERLAY_TARGET: u32 = BACK_BUFFERS;
pub(crate) const THUMBNAIL_TARGET: u32 = BACK_BUFFERS + 1;
const TARGETS: u32 = BACK_BUFFERS + 2;

#[derive(Debug)]
pub(crate) struct Heaps {
    views: ID3D12DescriptorHeap,
    samplers: ID3D12DescriptorHeap,
    targets: ID3D12DescriptorHeap,
    view_step: u32,
    target_step: u32,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Sources<'a> {
    pub(crate) picture: &'a ID3D12Resource,
    pub(crate) format: DXGI_FORMAT,
    pub(crate) overlay: &'a ID3D12Resource,
    pub(crate) sampler_index: &'a ID3D12Resource,
}

impl Heaps {
    pub(crate) fn new(device: &ID3D12Device) -> Result<Self, WindowsError> {
        let visible = D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE;
        let heaps = Self {
            views: heap(
                device,
                D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                TEXTURES * SETS,
                visible,
            )?,
            samplers: heap(device, D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER, SAMPLER_SLOTS, visible)?,
            targets: heap(
                device,
                D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
                TARGETS,
                D3D12_DESCRIPTOR_HEAP_FLAG_NONE,
            )?,
            view_step: step(device, D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV),
            target_step: step(device, D3D12_DESCRIPTOR_HEAP_TYPE_RTV),
        };
        heaps.fill_samplers(device);
        Ok(heaps)
    }

    pub(crate) fn target(&self, slot: u32) -> D3D12_CPU_DESCRIPTOR_HANDLE {
        cpu(&self.targets, slot, self.target_step)
    }

    pub(crate) fn view_target(&self, device: &ID3D12Device, slot: u32, resource: &ID3D12Resource) {
        unsafe { device.CreateRenderTargetView(resource, None, self.target(slot)) };
    }

    pub(crate) fn write_views(
        &self,
        device: &ID3D12Device,
        set: u32,
        sources: Sources<'_>,
    ) -> Result<(), WindowsError> {
        let [luma, chroma] = plane_views(sources.format)?;
        let slot = |index: u32| cpu(&self.views, set * TEXTURES + index, self.view_step);
        unsafe {
            device.CreateShaderResourceView(sources.picture, Some(&raw const luma), slot(0));
            device.CreateShaderResourceView(sources.picture, Some(&raw const chroma), slot(1));
            device.CreateShaderResourceView(sources.overlay, None, slot(2));
            device.CreateShaderResourceView(
                sources.sampler_index,
                Some(std::ptr::from_ref(&INDEX_VIEW)),
                slot(3),
            );
        }
        Ok(())
    }

    pub(crate) fn bind(&self, list: &ID3D12GraphicsCommandList, set: u32) {
        let textures = gpu(&self.views, set * TEXTURES, self.view_step);
        let samplers = gpu(&self.samplers, 0, 0);
        unsafe {
            list.SetDescriptorHeaps(&[Some(self.views.clone()), Some(self.samplers.clone())]);
            list.SetGraphicsRootDescriptorTable(TEXTURE_TABLE, textures);
            list.SetGraphicsRootDescriptorTable(SAMPLER_TABLE, samplers);
        }
    }

    fn fill_samplers(&self, device: &ID3D12Device) {
        let step = step(device, D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER);
        for slot in 0..SAMPLER_SLOTS {
            unsafe { device.CreateSampler(&LINEAR_CLAMP, cpu(&self.samplers, slot, step)) };
        }
    }
}

const LINEAR_CLAMP: D3D12_SAMPLER_DESC = D3D12_SAMPLER_DESC {
    Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
    AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
    AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
    AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
    MipLODBias: 0.0,
    MaxAnisotropy: 1,
    ComparisonFunc: D3D12_COMPARISON_FUNC_NEVER,
    BorderColor: [0.0; 4],
    MinLOD: 0.0,
    MaxLOD: D3D12_FLOAT32_MAX,
};

const INDEX_VIEW: D3D12_SHADER_RESOURCE_VIEW_DESC = D3D12_SHADER_RESOURCE_VIEW_DESC {
    Format: DXGI_FORMAT_UNKNOWN,
    ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
    Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
    Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
        Buffer: D3D12_BUFFER_SRV {
            FirstElement: 0,
            NumElements: 1,
            StructureByteStride: 4,
            Flags: D3D12_BUFFER_SRV_FLAG_NONE,
        },
    },
};

fn plane_views(format: DXGI_FORMAT) -> Result<[D3D12_SHADER_RESOURCE_VIEW_DESC; 2], WindowsError> {
    match format {
        DXGI_FORMAT_NV12 => Ok([
            plane(DXGI_FORMAT_R8_UNORM, 0, D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING),
            plane(
                DXGI_FORMAT_R8G8_UNORM,
                1,
                D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            ),
        ]),
        DXGI_FORMAT_AYUV => Ok([
            plane(DXGI_FORMAT_R8G8B8A8_UNORM, 0, component_mapping(AYUV_LUMA)),
            plane(DXGI_FORMAT_R8G8B8A8_UNORM, 0, component_mapping(AYUV_CHROMA)),
        ]),
        _ => Err(WindowsError::Unsupported("this decoded picture format")),
    }
}

const fn plane(format: DXGI_FORMAT, slice: u32, mapping: u32) -> D3D12_SHADER_RESOURCE_VIEW_DESC {
    D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: format,
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
        Shader4ComponentMapping: mapping,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_SRV {
                MostDetailedMip: 0,
                MipLevels: 1,
                PlaneSlice: slice,
                ResourceMinLODClamp: 0.0,
            },
        },
    }
}

fn heap(
    device: &ID3D12Device,
    kind: D3D12_DESCRIPTOR_HEAP_TYPE,
    count: u32,
    flags: D3D12_DESCRIPTOR_HEAP_FLAGS,
) -> Result<ID3D12DescriptorHeap, WindowsError> {
    let desc = D3D12_DESCRIPTOR_HEAP_DESC {
        Type: kind,
        NumDescriptors: count,
        Flags: flags,
        NodeMask: 0,
    };
    unsafe { device.CreateDescriptorHeap(&raw const desc) }.os("ID3D12Device::CreateDescriptorHeap")
}

fn step(device: &ID3D12Device, kind: D3D12_DESCRIPTOR_HEAP_TYPE) -> u32 {
    unsafe { device.GetDescriptorHandleIncrementSize(kind) }
}

fn cpu(heap: &ID3D12DescriptorHeap, index: u32, step: u32) -> D3D12_CPU_DESCRIPTOR_HANDLE {
    let start = unsafe { heap.GetCPUDescriptorHandleForHeapStart() };
    D3D12_CPU_DESCRIPTOR_HANDLE {
        ptr: start.ptr + (index * step) as usize,
    }
}

fn gpu(heap: &ID3D12DescriptorHeap, index: u32, step: u32) -> D3D12_GPU_DESCRIPTOR_HANDLE {
    let start = unsafe { heap.GetGPUDescriptorHandleForHeapStart() };
    D3D12_GPU_DESCRIPTOR_HANDLE {
        ptr: start.ptr + u64::from(index * step),
    }
}
