mod choice;
mod convert;
mod nvenc;
mod probe;
mod rate;
mod stream;
mod vaapi;

use std::path::Path;

use openremote_media::{Chroma, Codec, CodecCaps, ColorSpace, EncodeCap, Rect, Size, bitstream::SpsFormat};

use self::choice::Backend;
use crate::{
    caps_cache::{CapsCache, FILE_NAME},
    clock::monotonic_us,
    error::LinuxError,
    frame::Pixels,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct EncoderConfig {
    pub(crate) codec: Codec,
    pub(crate) chroma: Chroma,
    pub(crate) bit_depth: u8,
    pub(crate) size: Size,
    pub(crate) fps: u32,
    pub(crate) bitrate: u32,
    pub(crate) color: ColorSpace,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Encoded {
    pub(crate) data: Vec<u8>,
    pub(crate) keyframe: bool,
}

pub(crate) trait VideoEncoder: Send {
    fn format(&self) -> SpsFormat;
    fn encode(&mut self, pixels: &Pixels, keyframe: bool) -> Result<Encoded, LinuxError>;
    fn set_bitrate(&mut self, bps: u32) -> Result<(), LinuxError>;
    fn set_fps(&mut self, fps: u32) -> Result<(), LinuxError>;
    fn read_rgba(&mut self, pixels: &Pixels, rect: Rect) -> Result<Vec<u8>, LinuxError>;
}

impl EncoderConfig {
    fn wanted_format(self) -> SpsFormat {
        SpsFormat {
            chroma: self.chroma,
            bit_depth: self.bit_depth,
        }
    }

    fn validate(self) -> Result<(), LinuxError> {
        let representable = self.bit_depth == 8
            && self.chroma != Chroma::Yuv422
            && self.size.w > 0
            && self.size.h > 0
            && self.size.w.is_multiple_of(2)
            && self.size.h.is_multiple_of(2)
            && self.fps > 0
            && self.bitrate > 0;
        if representable {
            Ok(())
        } else {
            Err(LinuxError::Unavailable("this video format"))
        }
    }
}

pub(crate) fn open(config: EncoderConfig) -> Result<Box<dyn VideoEncoder>, LinuxError> {
    config.validate()?;
    let backends = choice::backends(&choice::system_nodes());
    choice::open_first(&backends, |backend| open_backend(backend, config))
}

fn open_backend(backend: &Backend, config: EncoderConfig) -> Result<Box<dyn VideoEncoder>, LinuxError> {
    let encoder = match backend {
        Backend::Nvenc(node) => nvenc::open(config, node)?,
        Backend::Vaapi(node) => vaapi::open(config, node)?,
    };
    if encoder.format() == config.wanted_format() {
        Ok(encoder)
    } else {
        Err(LinuxError::failed(
            "opening the encoder",
            format!("the stream came out as {:?}", encoder.format()),
        ))
    }
}

pub(crate) fn encode_caps(cache_dir: &Path) -> CodecCaps {
    let backends = choice::backends(&choice::system_nodes());
    let identities: Vec<String> = backends.iter().filter_map(identity).collect();
    let probed_with = choice::probe_key(&identities);
    let path = cache_dir.join(FILE_NAME);
    let cached = openremote_store::load::<CapsCache>(&path)
        .ok()
        .and_then(|cache| cache.caps_for(&probed_with));
    let encode = cached.unwrap_or_else(|| {
        let probed = probe_hardware(&backends);
        if !probed_with.is_empty()
            && let Err(error) = openremote_store::save(&path, &CapsCache::new(&probed_with, &probed))
        {
            tracing::warn!(%error, path = %path.display(), "could not cache codec capabilities");
        }
        probed
    });
    CodecCaps {
        encode,
        decode: Vec::new(),
        probed_with,
    }
}

fn identity(backend: &Backend) -> Option<String> {
    match backend {
        Backend::Nvenc(node) => nvenc::identity(node),
        Backend::Vaapi(node) => vaapi::identity(node),
    }
}

fn probe_hardware(backends: &[Backend]) -> Vec<EncodeCap> {
    let mut pattern: Option<Pixels> = None;
    probe::caps_with(backends, |backend, candidate, size| {
        if pattern.as_ref().map(Pixels::size) != Some(size) {
            pattern = Some(Pixels::Memory(probe::pattern(size)));
        }
        run_probe(backend, candidate, size, pattern.as_ref()?)
    })
}

fn run_probe(
    backend: &Backend,
    candidate: probe::Candidate,
    size: Size,
    frame: &Pixels,
) -> Option<Vec<probe::Completion>> {
    let mut session = open_backend(backend, probe::probe_config(candidate, size)).ok()?;
    let format = session.format();
    (0..probe::PROBE_FRAMES)
        .map(|index| {
            let output = session.encode(frame, index == 0).ok()?;
            (!output.data.is_empty()).then(|| probe::Completion {
                at_us: monotonic_us(),
                format,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> EncoderConfig {
        EncoderConfig {
            codec: Codec::Hevc,
            chroma: Chroma::Yuv444,
            bit_depth: 8,
            size: Size::new(1920, 1080),
            fps: 60,
            bitrate: 20_000_000,
            color: ColorSpace::Srgb,
        }
    }

    #[test]
    fn eight_bit_444_and_420_at_even_sizes_are_representable() {
        assert!(config().validate().is_ok());
        assert!(
            EncoderConfig {
                chroma: Chroma::Yuv420,
                ..config()
            }
            .validate()
            .is_ok()
        );
    }

    #[test]
    fn what_the_parameter_set_writer_cannot_describe_is_refused() {
        let refused = [
            EncoderConfig {
                bit_depth: 10,
                ..config()
            },
            EncoderConfig {
                chroma: Chroma::Yuv422,
                ..config()
            },
            EncoderConfig {
                size: Size::new(1921, 1080),
                ..config()
            },
            EncoderConfig {
                size: Size::new(0, 1080),
                ..config()
            },
            EncoderConfig { fps: 0, ..config() },
            EncoderConfig {
                bitrate: 0,
                ..config()
            },
        ];
        for bad in refused {
            assert!(
                matches!(bad.validate(), Err(LinuxError::Unavailable(_))),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn the_wanted_format_follows_the_config() {
        assert_eq!(
            config().wanted_format(),
            SpsFormat {
                chroma: Chroma::Yuv444,
                bit_depth: 8
            }
        );
    }

    #[test]
    fn a_machine_without_a_usable_gpu_reports_no_encoders_and_caches_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let caps = encode_caps(dir.path());
        if caps.probed_with.is_empty() {
            assert_eq!(caps.encode.len(), 0);
            assert_eq!(caps.decode.len(), 0);
            assert!(!dir.path().join(FILE_NAME).exists());
        }
    }

    #[test]
    fn cached_caps_are_returned_without_probing() {
        let dir = tempfile::tempdir().unwrap();
        let first = encode_caps(dir.path());
        let second = encode_caps(dir.path());
        assert_eq!(first, second);
    }
}
