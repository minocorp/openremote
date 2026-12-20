use openremote_media::Size;
use windows::Win32::Graphics::{
    Direct3D::D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
    Direct3D11::{
        D3D11_BIND_SHADER_RESOURCE, D3D11_COMPARISON_NEVER, D3D11_FILTER_MIN_MAG_MIP_LINEAR,
        D3D11_SAMPLER_DESC, D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
        D3D11_VIEWPORT, ID3D11PixelShader, ID3D11RenderTargetView, ID3D11SamplerState,
        ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader,
    },
    Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC},
};

use crate::{
    error::{OsContext, WindowsError},
    gpu::{Gpu, SharedTexture, compile_shader},
};

const SCALE_HLSL: &str = r"
Texture2D desktop : register(t0);
SamplerState linear_clamp : register(s0);

struct Varyings {
    float4 position : SV_Position;
    float2 uv : TEXCOORD0;
};

Varyings fullscreen(uint id : SV_VertexID) {
    Varyings varyings;
    varyings.uv = float2((id << 1) & 2, id & 2);
    varyings.position = float4(varyings.uv * float2(2.0, -2.0) + float2(-1.0, 1.0), 0.0, 1.0);
    return varyings;
}

float4 resample(Varyings varyings) : SV_Target {
    return float4(desktop.Sample(linear_clamp, varyings.uv).rgb, 1.0);
}
";

#[derive(Debug)]
pub(super) struct Scaler {
    vertex: ID3D11VertexShader,
    pixel: ID3D11PixelShader,
    sampler: ID3D11SamplerState,
    staging: Option<Staging>,
}

#[derive(Debug)]
struct Staging {
    texture: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
    size: Size,
}

impl Scaler {
    pub(super) fn new(gpu: &Gpu) -> Result<Self, WindowsError> {
        let vertex_code = compile_shader(SCALE_HLSL, "fullscreen", "vs_5_0")?;
        let pixel_code = compile_shader(SCALE_HLSL, "resample", "ps_5_0")?;
        let mut vertex = None;
        let mut pixel = None;
        let mut sampler = None;
        let sampler_description = D3D11_SAMPLER_DESC {
            Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
            MipLODBias: 0.0,
            MaxAnisotropy: 1,
            ComparisonFunc: D3D11_COMPARISON_NEVER,
            BorderColor: [0.0; 4],
            MinLOD: 0.0,
            MaxLOD: f32::MAX,
        };
        unsafe {
            gpu.device
                .CreateVertexShader(&vertex_code, None, Some(&raw mut vertex))
                .os("ID3D11Device::CreateVertexShader")?;
            gpu.device
                .CreatePixelShader(&pixel_code, None, Some(&raw mut pixel))
                .os("ID3D11Device::CreatePixelShader")?;
            gpu.device
                .CreateSamplerState(&raw const sampler_description, Some(&raw mut sampler))
                .os("ID3D11Device::CreateSamplerState")?;
        }
        Ok(Self {
            vertex: vertex.ok_or(WindowsError::Unavailable("the scaling vertex shader"))?,
            pixel: pixel.ok_or(WindowsError::Unavailable("the scaling pixel shader"))?,
            sampler: sampler.ok_or(WindowsError::Unavailable("a sampler"))?,
            staging: None,
        })
    }

    pub(super) fn copy(
        &mut self,
        gpu: &Gpu,
        desktop: &ID3D11Texture2D,
        target: &SharedTexture,
    ) -> Result<(), WindowsError> {
        let size = texture_size(desktop);
        if size == target.size {
            unsafe { gpu.context.CopyResource(&target.texture, desktop) };
            return Ok(());
        }
        let view = self.staged(gpu, desktop, size)?;
        self.draw(gpu, &view, target)
    }

    fn staged(
        &mut self,
        gpu: &Gpu,
        desktop: &ID3D11Texture2D,
        size: Size,
    ) -> Result<ID3D11ShaderResourceView, WindowsError> {
        if self.staging.as_ref().is_none_or(|staging| staging.size != size) {
            self.staging = Some(Staging::new(gpu, size)?);
        }
        let staging = self
            .staging
            .as_ref()
            .ok_or(WindowsError::Unavailable("a staging texture"))?;
        unsafe { gpu.context.CopyResource(&staging.texture, desktop) };
        Ok(staging.view.clone())
    }

    fn draw(
        &self,
        gpu: &Gpu,
        source: &ID3D11ShaderResourceView,
        target: &SharedTexture,
    ) -> Result<(), WindowsError> {
        let mut render_target: Option<ID3D11RenderTargetView> = None;
        unsafe {
            gpu.device
                .CreateRenderTargetView(&target.texture, None, Some(&raw mut render_target))
        }
        .os("ID3D11Device::CreateRenderTargetView")?;
        let viewport = D3D11_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: dimension(target.size.w),
            Height: dimension(target.size.h),
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };
        let context = &gpu.context;
        unsafe {
            context.OMSetRenderTargets(Some(&[render_target]), None);
            context.RSSetViewports(Some(&[viewport]));
            context.IASetInputLayout(None);
            context.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            context.VSSetShader(&self.vertex, None);
            context.PSSetShader(&self.pixel, None);
            context.PSSetShaderResources(0, Some(&[Some(source.clone())]));
            context.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            context.Draw(3, 0);
            context.PSSetShaderResources(0, Some(&[None]));
            context.OMSetRenderTargets(Some(&[None]), None);
        }
        Ok(())
    }
}

impl Staging {
    fn new(gpu: &Gpu, size: Size) -> Result<Self, WindowsError> {
        let description = D3D11_TEXTURE2D_DESC {
            Width: size.w,
            Height: size.h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0.cast_unsigned(),
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let mut texture = None;
        unsafe {
            gpu.device
                .CreateTexture2D(&raw const description, None, Some(&raw mut texture))
        }
        .os("ID3D11Device::CreateTexture2D")?;
        let texture: ID3D11Texture2D = texture.ok_or(WindowsError::Unavailable("a staging texture"))?;
        let mut view = None;
        unsafe {
            gpu.device
                .CreateShaderResourceView(&texture, None, Some(&raw mut view))
        }
        .os("ID3D11Device::CreateShaderResourceView")?;
        Ok(Self {
            texture,
            view: view.ok_or(WindowsError::Unavailable("a shader resource view"))?,
            size,
        })
    }
}

pub(super) fn texture_size(texture: &ID3D11Texture2D) -> Size {
    let mut description = D3D11_TEXTURE2D_DESC::default();
    unsafe { texture.GetDesc(&raw mut description) };
    Size::new(description.Width, description.Height)
}

fn dimension(pixels: u32) -> f32 {
    f32::from(u16::try_from(pixels).unwrap_or(u16::MAX))
}
