use std::{fs, path::Path, sync::Arc};

use openremote_media::{Chroma, Codec, CodecCaps, ColorSpace, EncodeCap, Size, bitstream::SpsFormat};
use windows::Win32::Graphics::{
    Direct3D11::{D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE},
    Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
};

use super::{
    Candidate, Completion, PROBE_FRAMES,
    cache::{from_cache, to_cache, writable},
    judge,
    pattern::code_screen,
};
use crate::{
    error::WindowsError,
    gpu::{Gpu, SharedFence, SharedTexture, d3d12_device},
    host::{
        capture::DisplayOutput,
        dirty::whole,
        encode::{
            CapturedFrame, EncoderConfig, limits,
            ltr::{FramePlan, Reference},
            open,
        },
    },
    viewer::decode::decode_caps,
    win::clock::monotonic_us,
};

const LADDER: [Candidate; 3] = [
    Candidate::new(Codec::Hevc, Chroma::Yuv444, 8),
    Candidate::new(Codec::Hevc, Chroma::Yuv420, 8),
    Candidate::new(Codec::H264, Chroma::Yuv420, 8),
];
const TIERS: [Size; 3] = [
    Size::new(2560, 1440),
    Size::new(3840, 2160),
    Size::new(5120, 2880),
];
const BITRATE: u32 = 20_000_000;
const FPS: u32 = 60;
const SCROLL: u32 = 18;

pub(crate) fn codec_caps(cache: &Path) -> CodecCaps {
    let gpu = match DisplayOutput::primary().and_then(|output| Gpu::open(output.adapter)) {
        Ok(gpu) => gpu,
        Err(error) => {
            tracing::warn!(%error, "no GPU to probe codecs on");
            return CodecCaps::default();
        }
    };
    let probed_with = gpu.adapter.identity();
    let cached = fs::read_to_string(cache)
        .ok()
        .and_then(|text| from_cache(&text, &probed_with));
    if let Some(caps) = cached {
        return caps;
    }
    let caps = CodecCaps {
        encode: encode_caps(&gpu),
        decode: d3d12_device(&gpu.adapter).map_or_else(|_| Vec::new(), |device| decode_caps(&device)),
        probed_with,
    };
    if let Err(error) = write_atomically(cache, &to_cache(&caps)) {
        tracing::warn!(%error, path = %cache.display(), "could not cache codec capabilities");
    }
    caps
}

fn encode_caps(gpu: &Gpu) -> Vec<EncodeCap> {
    LADDER
        .iter()
        .flat_map(|candidate| {
            let Some(limits) = limits(gpu, candidate.codec, candidate.chroma, candidate.bit_depth) else {
                return Vec::new();
            };
            TIERS
                .iter()
                .filter(|tier| tier.fits_within(limits.max))
                .map_while(|tier| {
                    let completions = run(gpu, *candidate, *tier, limits.ltr).ok()?;
                    Some(EncodeCap {
                        codec: candidate.codec,
                        chroma: candidate.chroma,
                        bit_depth: candidate.bit_depth,
                        max: *tier,
                        max_fps: judge(*candidate, &completions)?,
                        ltr: limits.ltr,
                    })
                })
                .collect()
        })
        .filter(writable)
        .collect()
}

fn run(gpu: &Gpu, candidate: Candidate, size: Size, ltr: bool) -> Result<Vec<Completion>, WindowsError> {
    let config = EncoderConfig {
        codec: candidate.codec,
        chroma: candidate.chroma,
        bit_depth: candidate.bit_depth,
        size,
        fps: FPS,
        bitrate: BITRATE,
        ltr,
        color: ColorSpace::Srgb,
    };
    let mut encoder = open(gpu, &config)?;
    let fence = Arc::new(SharedFence::new(gpu)?);
    let screens = [0, SCROLL]
        .map(|scroll| painted(gpu, size, scroll))
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?;
    let mut completions = Vec::with_capacity(PROBE_FRAMES);
    for (index, screen) in (0..PROBE_FRAMES).zip(screens.iter().cycle()) {
        let frame = CapturedFrame {
            texture: Arc::clone(screen),
            fence: Arc::clone(&fence),
            fence_value: fence.signal(&gpu.context)?,
            capture_us: monotonic_us(),
            dirty: vec![whole(size)],
        };
        let plan = FramePlan {
            keyframe: index == 0,
            reference: Reference::Previous,
            mark: None,
        };
        let data = encoder.encode(&frame, plan)?;
        completions.push(Completion {
            at_us: monotonic_us(),
            format: plan
                .keyframe
                .then(|| SpsFormat::find_in_annexb(candidate.codec, &data))
                .flatten(),
        });
    }
    Ok(completions)
}

fn painted(gpu: &Gpu, size: Size, scroll: u32) -> Result<Arc<SharedTexture>, WindowsError> {
    let texture = SharedTexture::new(
        gpu,
        size,
        DXGI_FORMAT_B8G8R8A8_UNORM,
        D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE,
    )?;
    let pixels = code_screen(size, scroll);
    unsafe {
        gpu.context
            .UpdateSubresource(&texture.texture, 0, None, pixels.as_ptr().cast(), size.w * 4, 0);
    }
    Ok(Arc::new(texture))
}

fn write_atomically(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let staged = path.with_extension("partial");
    fs::write(&staged, text)?;
    fs::rename(&staged, path)
}
