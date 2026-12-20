use openremote_media::{Chroma, Size};
use windows::Win32::Graphics::{
    Direct3D12::{
        D3D12_COMPUTE_PIPELINE_STATE_DESC, D3D12_CPU_DESCRIPTOR_HANDLE,
        D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING, D3D12_DESCRIPTOR_HEAP_DESC,
        D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE, D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
        D3D12_GPU_DESCRIPTOR_HANDLE, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_SHADER_BYTECODE, D3D12_SHADER_RESOURCE_VIEW_DESC,
        D3D12_SHADER_RESOURCE_VIEW_DESC_0, D3D12_SRV_DIMENSION_TEXTURE2D, D3D12_TEX2D_SRV, D3D12_TEX2D_UAV,
        D3D12_UAV_DIMENSION_TEXTURE2D, D3D12_UNORDERED_ACCESS_VIEW_DESC, D3D12_UNORDERED_ACCESS_VIEW_DESC_0,
        ID3D12DescriptorHeap, ID3D12Device, ID3D12GraphicsCommandList, ID3D12PipelineState, ID3D12Resource,
        ID3D12RootSignature,
    },
    Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_R8_UNORM, DXGI_FORMAT_R8G8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM},
};

use super::resources::{Usage, borrowed, enter, leave};
use crate::{
    error::{OsContext, WindowsError},
    gpu::compile_shader,
};

const NV12_SHADER: &str = r#"
#define ROOT "DescriptorTable(SRV(t0), UAV(u0, numDescriptors = 2))"
Texture2D<float4> source : register(t0);
RWTexture2D<unorm float> luma : register(u0);
RWTexture2D<unorm float2> chroma : register(u1);
static const float3 BT709 = float3(0.2126, 0.7152, 0.0722);

[RootSignature(ROOT)]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint width, height, source_width, source_height;
    chroma.GetDimensions(width, height);
    source.GetDimensions(source_width, source_height);
    if (id.x >= width || id.y >= height)
        return;
    uint2 last = uint2(source_width, source_height) - 1;
    float2 difference = float2(0.0, 0.0);
    [unroll]
    for (uint i = 0; i < 4; i++)
    {
        uint2 pixel = id.xy * 2 + uint2(i & 1, i >> 1);
        float3 rgb = source.Load(int3(int2(min(pixel, last)), 0)).rgb;
        float y = dot(rgb, BT709);
        luma[pixel] = (16.0 + 219.0 * y) / 255.0;
        difference += float2((rgb.b - y) / 1.8556, (rgb.r - y) / 1.5748);
    }
    chroma[id.xy] = (128.0 + 56.0 * difference) / 255.0;
}
"#;

const AYUV_SHADER: &str = r#"
#define ROOT "DescriptorTable(SRV(t0), UAV(u0))"
Texture2D<float4> source : register(t0);
RWTexture2D<unorm float4> picture : register(u0);
static const float3 BT709 = float3(0.2126, 0.7152, 0.0722);

[RootSignature(ROOT)]
[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint width, height, source_width, source_height;
    picture.GetDimensions(width, height);
    source.GetDimensions(source_width, source_height);
    if (id.x >= width || id.y >= height)
        return;
    uint2 pixel = min(id.xy, uint2(source_width, source_height) - 1);
    float3 rgb = source.Load(int3(int2(pixel), 0)).rgb;
    float y = dot(rgb, BT709);
    float cb = (rgb.b - y) / 1.8556;
    float cr = (rgb.r - y) / 1.5748;
    picture[id.xy] = float4(float3(128.0 + 224.0 * cr, 128.0 + 224.0 * cb, 16.0 + 219.0 * y) / 255.0, 1.0);
}
"#;

const GROUP: u32 = 8;
const SOURCE_SLOT: usize = 0;
const NV12_VIEWS: [(DXGI_FORMAT, u32); 2] = [(DXGI_FORMAT_R8_UNORM, 0), (DXGI_FORMAT_R8G8_UNORM, 1)];
const AYUV_VIEWS: [(DXGI_FORMAT, u32); 1] = [(DXGI_FORMAT_R8G8B8A8_UNORM, 0)];

#[derive(Debug)]
pub(crate) struct Converter {
    root: ID3D12RootSignature,
    pipeline: ID3D12PipelineState,
    heap: ID3D12DescriptorHeap,
    cpu: D3D12_CPU_DESCRIPTOR_HANDLE,
    gpu: D3D12_GPU_DESCRIPTOR_HANDLE,
    increment: usize,
    groups: Size,
}

impl Converter {
    pub(crate) fn new(
        device: &ID3D12Device,
        picture: &ID3D12Resource,
        size: Size,
        chroma: Chroma,
    ) -> Result<Self, WindowsError> {
        let (source, views, threads): (&str, &[(DXGI_FORMAT, u32)], Size) = match chroma {
            Chroma::Yuv444 => (AYUV_SHADER, &AYUV_VIEWS, size),
            Chroma::Yuv420 | Chroma::Yuv422 => (
                NV12_SHADER,
                &NV12_VIEWS,
                Size::new(size.w.div_ceil(2), size.h.div_ceil(2)),
            ),
        };
        let code = compile_shader(source, "main", "cs_5_1")?;
        let root: ID3D12RootSignature =
            unsafe { device.CreateRootSignature(0, &code) }.os("ID3D12Device::CreateRootSignature")?;
        let pipeline = pipeline(device, &root, &code)?;
        let heap = descriptor_heap(device, views.len() + 1)?;
        let converter = Self {
            cpu: unsafe { heap.GetCPUDescriptorHandleForHeapStart() },
            gpu: unsafe { heap.GetGPUDescriptorHandleForHeapStart() },
            increment: unsafe {
                device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV)
            } as usize,
            root,
            pipeline,
            heap,
            groups: Size::new(threads.w.div_ceil(GROUP), threads.h.div_ceil(GROUP)),
        };
        for (index, (format, plane)) in views.iter().enumerate() {
            converter.write_target(device, picture, *format, *plane, SOURCE_SLOT + 1 + index);
        }
        Ok(converter)
    }

    pub(crate) fn record(
        &self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        source: &ID3D12Resource,
        format: DXGI_FORMAT,
        picture: &ID3D12Resource,
    ) {
        self.write_source(device, source, format);
        let usages = [
            Usage::whole(source, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE),
            Usage::whole(picture, D3D12_RESOURCE_STATE_UNORDERED_ACCESS),
        ];
        unsafe {
            list.ResourceBarrier(&enter(&usages));
            list.SetComputeRootSignature(&self.root);
            list.SetPipelineState(&self.pipeline);
            list.SetDescriptorHeaps(&[Some(self.heap.clone())]);
            list.SetComputeRootDescriptorTable(0, self.gpu);
            list.Dispatch(self.groups.w, self.groups.h, 1);
            list.ResourceBarrier(&leave(&usages));
        }
    }

    fn slot(&self, index: usize) -> D3D12_CPU_DESCRIPTOR_HANDLE {
        D3D12_CPU_DESCRIPTOR_HANDLE {
            ptr: self.cpu.ptr + index * self.increment,
        }
    }

    fn write_source(&self, device: &ID3D12Device, source: &ID3D12Resource, format: DXGI_FORMAT) {
        let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: format,
            ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_SRV {
                    MipLevels: 1,
                    ..Default::default()
                },
            },
        };
        unsafe { device.CreateShaderResourceView(source, Some(&raw const view), self.slot(SOURCE_SLOT)) };
    }

    fn write_target(
        &self,
        device: &ID3D12Device,
        picture: &ID3D12Resource,
        format: DXGI_FORMAT,
        plane: u32,
        slot: usize,
    ) {
        let view = D3D12_UNORDERED_ACCESS_VIEW_DESC {
            Format: format,
            ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
            Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_UAV {
                    MipSlice: 0,
                    PlaneSlice: plane,
                },
            },
        };
        unsafe {
            device.CreateUnorderedAccessView(
                picture,
                None::<&ID3D12Resource>,
                Some(&raw const view),
                self.slot(slot),
            );
        };
    }
}

fn pipeline(
    device: &ID3D12Device,
    root: &ID3D12RootSignature,
    code: &[u8],
) -> Result<ID3D12PipelineState, WindowsError> {
    let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
        pRootSignature: borrowed(root),
        CS: D3D12_SHADER_BYTECODE {
            pShaderBytecode: code.as_ptr().cast(),
            BytecodeLength: code.len(),
        },
        ..Default::default()
    };
    unsafe { device.CreateComputePipelineState(&raw const desc) }
        .os("ID3D12Device::CreateComputePipelineState")
}

fn descriptor_heap(device: &ID3D12Device, descriptors: usize) -> Result<ID3D12DescriptorHeap, WindowsError> {
    let desc = D3D12_DESCRIPTOR_HEAP_DESC {
        Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
        NumDescriptors: u32::try_from(descriptors).unwrap_or(u32::MAX),
        Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
        NodeMask: 0,
    };
    unsafe { device.CreateDescriptorHeap(&raw const desc) }.os("ID3D12Device::CreateDescriptorHeap")
}
