use windows::Win32::Graphics::{
    Direct3D::ID3DBlob,
    Direct3D12::{
        D3D_ROOT_SIGNATURE_VERSION_1, D3D12_BLEND_DESC, D3D12_BLEND_ONE, D3D12_BLEND_OP_ADD,
        D3D12_BLEND_ZERO, D3D12_COLOR_WRITE_ENABLE_ALL, D3D12_COMPARISON_FUNC_ALWAYS, D3D12_CULL_MODE_NONE,
        D3D12_DEPTH_STENCIL_DESC, D3D12_DEPTH_WRITE_MASK_ZERO, D3D12_DESCRIPTOR_RANGE,
        D3D12_DESCRIPTOR_RANGE_TYPE, D3D12_DESCRIPTOR_RANGE_TYPE_SAMPLER, D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
        D3D12_FILL_MODE_SOLID, D3D12_GRAPHICS_PIPELINE_STATE_DESC, D3D12_LOGIC_OP_NOOP,
        D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE, D3D12_RASTERIZER_DESC, D3D12_RENDER_TARGET_BLEND_DESC,
        D3D12_ROOT_CONSTANTS, D3D12_ROOT_DESCRIPTOR_TABLE, D3D12_ROOT_PARAMETER, D3D12_ROOT_PARAMETER_0,
        D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS, D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
        D3D12_ROOT_SIGNATURE_DESC, D3D12_ROOT_SIGNATURE_FLAG_NONE, D3D12_SHADER_BYTECODE,
        D3D12_SHADER_VISIBILITY_PIXEL, D3D12SerializeRootSignature, ID3D12Device, ID3D12PipelineState,
        ID3D12RootSignature,
    },
    Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC},
};

use crate::{
    error::{OsContext, WindowsError},
    gpu::compile_shader,
    viewer::present::resources::borrowed,
};

const SHADER: &str = include_str!("../../../generated/present.hlsl");
const VERTEX: &str = "present_vertex";
const FRAGMENT: &str = "present_fragment";
pub(crate) const TARGET_FORMAT: DXGI_FORMAT = DXGI_FORMAT_B8G8R8A8_UNORM;
pub(crate) const TEXTURES: u32 = 4;
pub(crate) const SAMPLER_SLOTS: u32 = 2048;
pub(crate) const CONSTANTS: u32 = 16;
pub(crate) const TEXTURE_TABLE: u32 = 0;
pub(crate) const SAMPLER_TABLE: u32 = 1;
pub(crate) const CONSTANT_TABLE: u32 = 2;

#[derive(Debug, Clone)]
pub(crate) struct Pipeline {
    pub(crate) signature: ID3D12RootSignature,
    pub(crate) state: ID3D12PipelineState,
}

impl Pipeline {
    pub(crate) fn new(device: &ID3D12Device) -> Result<Self, WindowsError> {
        let vertex = compile_shader(SHADER, VERTEX, "vs_5_1")?;
        let fragment = compile_shader(SHADER, FRAGMENT, "ps_5_1")?;
        let signature = root_signature(device)?;
        let state = pipeline_state(device, &signature, &vertex, &fragment)?;
        Ok(Self { signature, state })
    }
}

fn root_signature(device: &ID3D12Device) -> Result<ID3D12RootSignature, WindowsError> {
    let textures = [range(D3D12_DESCRIPTOR_RANGE_TYPE_SRV, TEXTURES)];
    let samplers = [range(D3D12_DESCRIPTOR_RANGE_TYPE_SAMPLER, SAMPLER_SLOTS)];
    let parameters = [table(&textures), table(&samplers), constants()];
    let desc = D3D12_ROOT_SIGNATURE_DESC {
        NumParameters: u32::try_from(parameters.len()).unwrap_or_default(),
        pParameters: parameters.as_ptr(),
        NumStaticSamplers: 0,
        pStaticSamplers: std::ptr::null(),
        Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
    };
    let blob = serialised(&desc)?;
    unsafe { device.CreateRootSignature(0, &blob) }.os("ID3D12Device::CreateRootSignature")
}

const fn range(kind: D3D12_DESCRIPTOR_RANGE_TYPE, count: u32) -> D3D12_DESCRIPTOR_RANGE {
    D3D12_DESCRIPTOR_RANGE {
        RangeType: kind,
        NumDescriptors: count,
        BaseShaderRegister: 0,
        RegisterSpace: 0,
        OffsetInDescriptorsFromTableStart: 0,
    }
}

fn table(ranges: &[D3D12_DESCRIPTOR_RANGE; 1]) -> D3D12_ROOT_PARAMETER {
    D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
        Anonymous: D3D12_ROOT_PARAMETER_0 {
            DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                NumDescriptorRanges: 1,
                pDescriptorRanges: ranges.as_ptr(),
            },
        },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
    }
}

fn constants() -> D3D12_ROOT_PARAMETER {
    D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
        Anonymous: D3D12_ROOT_PARAMETER_0 {
            Constants: D3D12_ROOT_CONSTANTS {
                ShaderRegister: 0,
                RegisterSpace: 0,
                Num32BitValues: CONSTANTS,
            },
        },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
    }
}

fn serialised(desc: &D3D12_ROOT_SIGNATURE_DESC) -> Result<Vec<u8>, WindowsError> {
    let mut blob: Option<ID3DBlob> = None;
    let mut errors: Option<ID3DBlob> = None;
    let serialised = unsafe {
        D3D12SerializeRootSignature(
            desc,
            D3D_ROOT_SIGNATURE_VERSION_1,
            &raw mut blob,
            Some(&raw mut errors),
        )
    };
    if let Err(error) = serialised {
        if let Some(errors) = &errors {
            tracing::warn!(diagnostics = %String::from_utf8_lossy(&blob_bytes(errors)), "root signature rejected");
        }
        return Err(WindowsError::Os {
            call: "D3D12SerializeRootSignature",
            code: error.code().0,
        });
    }
    blob.map(|blob| blob_bytes(&blob))
        .ok_or(WindowsError::Unavailable("a serialised root signature"))
}

fn blob_bytes(blob: &ID3DBlob) -> Vec<u8> {
    let pointer = unsafe { blob.GetBufferPointer() }.cast::<u8>().cast_const();
    let length = unsafe { blob.GetBufferSize() };
    if pointer.is_null() || length == 0 {
        return Vec::new();
    }
    unsafe { std::slice::from_raw_parts(pointer, length) }.to_vec()
}

fn pipeline_state(
    device: &ID3D12Device,
    signature: &ID3D12RootSignature,
    vertex: &[u8],
    fragment: &[u8],
) -> Result<ID3D12PipelineState, WindowsError> {
    let mut formats = [DXGI_FORMAT::default(); 8];
    formats[0] = TARGET_FORMAT;
    let desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
        pRootSignature: borrowed(signature),
        VS: bytecode(vertex),
        PS: bytecode(fragment),
        BlendState: opaque(),
        SampleMask: u32::MAX,
        RasterizerState: D3D12_RASTERIZER_DESC {
            FillMode: D3D12_FILL_MODE_SOLID,
            CullMode: D3D12_CULL_MODE_NONE,
            DepthClipEnable: true.into(),
            ..D3D12_RASTERIZER_DESC::default()
        },
        DepthStencilState: D3D12_DEPTH_STENCIL_DESC {
            DepthEnable: false.into(),
            DepthWriteMask: D3D12_DEPTH_WRITE_MASK_ZERO,
            DepthFunc: D3D12_COMPARISON_FUNC_ALWAYS,
            ..D3D12_DEPTH_STENCIL_DESC::default()
        },
        PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
        NumRenderTargets: 1,
        RTVFormats: formats,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        ..D3D12_GRAPHICS_PIPELINE_STATE_DESC::default()
    };
    unsafe { device.CreateGraphicsPipelineState(&raw const desc) }
        .os("ID3D12Device::CreateGraphicsPipelineState")
}

fn bytecode(code: &[u8]) -> D3D12_SHADER_BYTECODE {
    D3D12_SHADER_BYTECODE {
        pShaderBytecode: code.as_ptr().cast(),
        BytecodeLength: code.len(),
    }
}

fn opaque() -> D3D12_BLEND_DESC {
    let mut blend = D3D12_BLEND_DESC::default();
    blend.RenderTarget[0] = D3D12_RENDER_TARGET_BLEND_DESC {
        BlendEnable: false.into(),
        LogicOpEnable: false.into(),
        SrcBlend: D3D12_BLEND_ONE,
        DestBlend: D3D12_BLEND_ZERO,
        BlendOp: D3D12_BLEND_OP_ADD,
        SrcBlendAlpha: D3D12_BLEND_ONE,
        DestBlendAlpha: D3D12_BLEND_ZERO,
        BlendOpAlpha: D3D12_BLEND_OP_ADD,
        LogicOp: D3D12_LOGIC_OP_NOOP,
        RenderTargetWriteMask: u8::try_from(D3D12_COLOR_WRITE_ENABLE_ALL.0).unwrap_or(u8::MAX),
    };
    blend
}
