use std::{
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::Duration,
};

use objc2_core_graphics::{CGMainDisplayID, CGPreflightScreenCaptureAccess};
use openremote_media::{Chroma, Codec, Size};

use crate::{
    capture::{self, CaptureEvent, CaptureSettings, ScreenCapture},
    decoder::Decoder,
    encoder::{EncodedSample, Encoder, EncoderConfig},
    error::AppleError,
    pattern,
    pixels::SendablePixelBuffer,
    render::{Pipeline, Renderer},
    surface, system,
};

const SYNTHETIC_FRAMES: u32 = 3;
const SYNTHETIC_SCROLL: u32 = 18;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Screen,
    Synthetic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoopbackSettings {
    pub display: u32,
    pub codec: Codec,
    pub chroma: Chroma,
    pub bit_depth: u8,
    pub fps: u32,
    pub bitrate: u32,
    pub duration: Duration,
    pub source: Source,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Spread {
    pub p50_us: u64,
    pub p95_us: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoopbackReport {
    pub size: Size,
    pub frames: usize,
    pub chroma: Option<Chroma>,
    pub bit_depth: Option<u8>,
    pub capture_to_encoded: Spread,
    pub encode: Spread,
    pub decode: Spread,
    pub present: Spread,
}

struct Encoded {
    sample: EncodedSample,
    capture_us: u64,
    submitted_us: u64,
    finished_us: u64,
}

#[derive(Default)]
struct Timings {
    capture_to_encoded: Vec<u64>,
    encode: Vec<u64>,
    decode: Vec<u64>,
    present: Vec<u64>,
    first_format: Option<(Chroma, u8)>,
}

pub fn main_display() -> u32 {
    CGMainDisplayID()
}

pub fn screen_permission() -> bool {
    CGPreflightScreenCaptureAccess()
}

pub const fn ladder() -> [(Codec, Chroma, u8); 4] {
    [
        (Codec::Hevc, Chroma::Yuv444, 8),
        (Codec::Hevc, Chroma::Yuv422, 10),
        (Codec::Hevc, Chroma::Yuv420, 8),
        (Codec::H264, Chroma::Yuv420, 8),
    ]
}

pub fn loopback(settings: &LoopbackSettings) -> Result<LoopbackReport, AppleError> {
    let size = capture::display_pixel_size(settings.display).ok_or(AppleError::Unavailable("display"))?;
    let config = EncoderConfig {
        codec: settings.codec,
        chroma: settings.chroma,
        bit_depth: settings.bit_depth,
        size,
        fps: settings.fps,
        bitrate: settings.bitrate,
        color: capture::display_color(settings.display),
    };
    let encoder = Encoder::new(&config)?;
    let (frames, captured) = mpsc::channel();
    let feed = Feed::open(settings, config, frames)?;
    let (handoff, to_present) = mpsc::channel();
    let pipeline = Pipeline::new()?;
    let presenter = system::spawn_interactive("openremote-bench-present", move || {
        present_all(&to_present, pipeline, config)
    })
    .map_err(|_| AppleError::Unavailable("bench thread"))?;
    system::raise_current_thread_to_user_interactive();
    let deadline = system::monotonic_us() + u64::try_from(settings.duration.as_micros()).unwrap_or(u64::MAX);
    let mut first = true;
    while let Some(wait) = deadline
        .checked_sub(system::monotonic_us())
        .map(Duration::from_micros)
    {
        let (image, capture_us) = match captured.recv_timeout(wait) {
            Ok(frame) => captured.try_iter().last().unwrap_or(frame),
            Err(_) => break,
        };
        let done = handoff.clone();
        let submitted_us = system::monotonic_us();
        encoder.encode(
            image.buffer(),
            capture_us,
            std::mem::take(&mut first),
            move |result| {
                let finished_us = system::monotonic_us();
                if let Ok(Some(sample)) = result {
                    let _ = done.send(Some(Encoded {
                        sample,
                        capture_us,
                        submitted_us,
                        finished_us,
                    }));
                }
            },
        )?;
    }
    drop(feed);
    encoder.flush()?;
    let _ = handoff.send(None);
    let timings = presenter
        .join()
        .map_err(|_| AppleError::Unavailable("bench thread"))??;
    Ok(timings.report(size))
}

enum Feed {
    Screen {
        _capture: ScreenCapture,
    },
    Synthetic {
        stop: mpsc::Sender<()>,
        painter: Option<thread::JoinHandle<()>>,
    },
}

impl Feed {
    fn open(
        settings: &LoopbackSettings,
        config: EncoderConfig,
        frames: mpsc::Sender<(SendablePixelBuffer, u64)>,
    ) -> Result<Self, AppleError> {
        match settings.source {
            Source::Screen => {
                let capture_settings = CaptureSettings {
                    size: config.size,
                    fps: config.fps,
                    color: config.color,
                };
                let capture = ScreenCapture::start(
                    settings.display,
                    capture_settings,
                    Box::new(move |event| {
                        if let CaptureEvent::Frame(capture) = event {
                            let _ = frames.send((capture.image, capture.at_us));
                        }
                    }),
                )?;
                Ok(Self::Screen { _capture: capture })
            }
            Source::Synthetic => {
                let images = (0..SYNTHETIC_FRAMES)
                    .map(|index| synthetic_frame(config.size, index * SYNTHETIC_SCROLL))
                    .collect::<Result<Vec<_>, _>>()?;
                let (stop, stopped) = mpsc::channel();
                let interval = Duration::from_micros(1_000_000 / u64::from(config.fps.max(1)));
                let painter = system::spawn_interactive("openremote-bench-feed", move || {
                    for image in images.iter().cycle() {
                        if !matches!(stopped.recv_timeout(interval), Err(RecvTimeoutError::Timeout)) {
                            return;
                        }
                        if frames.send((image.clone(), system::monotonic_us())).is_err() {
                            return;
                        }
                    }
                })
                .map_err(|_| AppleError::Unavailable("bench thread"))?;
                Ok(Self::Synthetic {
                    stop,
                    painter: Some(painter),
                })
            }
        }
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        if let Self::Synthetic { stop, painter } = self {
            let _ = stop.send(());
            if let Some(painter) = painter.take() {
                let _ = painter.join();
            }
        }
    }
}

fn synthetic_frame(size: Size, scroll: u32) -> Result<SendablePixelBuffer, AppleError> {
    let image = surface::new_bgra(size)?;
    surface::write_bgra(&image, |bytes, stride| {
        pattern::paint_code_screen(bytes, stride, size, scroll);
    })?;
    Ok(image)
}

fn present_all(
    encoded: &mpsc::Receiver<Option<Encoded>>,
    pipeline: Pipeline,
    config: EncoderConfig,
) -> Result<Timings, AppleError> {
    let renderer = Renderer::new(pipeline, config.size)?;
    let target = renderer.offscreen_target(config.size)?;
    let mut decoder = Decoder::new(config.codec, config.chroma, config.bit_depth);
    let mut timings = Timings::default();
    while let Ok(Some(frame)) = encoded.recv() {
        if let Some(format) = frame.sample.format {
            timings
                .first_format
                .get_or_insert((format.chroma, format.bit_depth));
        }
        let decode_start = system::monotonic_us();
        let Some(image) = decoder.decode(&frame.sample.annexb)? else {
            continue;
        };
        let present_start = system::monotonic_us();
        renderer.draw(&image, &target)?.finish();
        let presented = system::monotonic_us();
        timings
            .capture_to_encoded
            .push(frame.finished_us.saturating_sub(frame.capture_us));
        timings
            .encode
            .push(frame.finished_us.saturating_sub(frame.submitted_us));
        timings.decode.push(present_start - decode_start);
        timings.present.push(presented - present_start);
    }
    Ok(timings)
}

impl Timings {
    fn report(mut self, size: Size) -> LoopbackReport {
        LoopbackReport {
            size,
            frames: self.encode.len(),
            chroma: self.first_format.map(|(chroma, _)| chroma),
            bit_depth: self.first_format.map(|(_, bit_depth)| bit_depth),
            capture_to_encoded: spread(&mut self.capture_to_encoded),
            encode: spread(&mut self.encode),
            decode: spread(&mut self.decode),
            present: spread(&mut self.present),
        }
    }
}

fn spread(samples: &mut [u64]) -> Spread {
    samples.sort_unstable();
    Spread {
        p50_us: nearest_rank(samples, 50),
        p95_us: nearest_rank(samples, 95),
    }
}

fn nearest_rank(sorted: &[u64], percent: usize) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let rank = (percent * sorted.len()).div_ceil(100).max(1);
    sorted[rank - 1]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_use_the_nearest_rank() {
        let mut samples: Vec<u64> = (1..=100).rev().collect();
        assert_eq!(
            spread(&mut samples),
            Spread {
                p50_us: 50,
                p95_us: 95
            }
        );
        assert_eq!(spread(&mut [7]), Spread { p50_us: 7, p95_us: 7 });
        assert_eq!(spread(&mut []), Spread::default());
        assert_eq!(spread(&mut [1, 2, 3]), Spread { p50_us: 2, p95_us: 3 });
    }

    #[test]
    fn a_short_synthetic_loopback_measures_every_stage() {
        let settings = LoopbackSettings {
            display: main_display(),
            codec: Codec::Hevc,
            chroma: Chroma::Yuv420,
            bit_depth: 8,
            fps: 60,
            bitrate: 20_000_000,
            duration: Duration::from_millis(300),
            source: Source::Synthetic,
        };
        let report = loopback(&settings).unwrap();
        assert!(report.frames > 0);
        assert_eq!((report.chroma, report.bit_depth), (Some(Chroma::Yuv420), Some(8)));
        assert!(report.encode.p50_us > 0 && report.present.p50_us > 0);
        assert!(report.encode.p50_us <= report.encode.p95_us);
    }
}
