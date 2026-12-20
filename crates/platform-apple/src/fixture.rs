use std::{
    io::Cursor,
    sync::{Arc, Mutex, mpsc},
};

use openremote_media::{
    BackendFailure, ColorSpace, CursorPosition, CursorShape, EncodedFrame, Rect, RefineTile, Size, StreamSink,
};

use crate::{
    encoder::{EncodedSample, Encoder, EncoderConfig},
    pattern,
    pixels::SendablePixelBuffer,
    probe::Candidate,
    surface,
};

pub(crate) const SIZE: Size = Size::new(320, 192);
pub(crate) const SCROLL_PER_FRAME: u32 = 6;

pub(crate) fn code_screen(scroll: u32) -> SendablePixelBuffer {
    let image = surface::new_bgra(SIZE).unwrap();
    surface::write_bgra(&image, |bytes, stride| {
        pattern::paint_code_screen(bytes, stride, SIZE, scroll);
    })
    .unwrap();
    image
}

pub(crate) fn source_bgra(scroll: u32) -> Vec<u8> {
    let stride = SIZE.w as usize * 4;
    let mut bytes = vec![0; stride * SIZE.h as usize];
    pattern::paint_code_screen(&mut bytes, stride, SIZE, scroll);
    bytes
}

pub(crate) fn encode_all(candidate: Candidate, frames: u32) -> Vec<EncodedSample> {
    encode_with_keyframes(candidate, frames, &[0])
}

pub(crate) fn encode_with_keyframes(
    candidate: Candidate,
    frames: u32,
    keyframes: &[u32],
) -> Vec<EncodedSample> {
    let config = EncoderConfig {
        codec: candidate.codec,
        chroma: candidate.chroma,
        bit_depth: candidate.bit_depth,
        size: SIZE,
        fps: 60,
        bitrate: 40_000_000,
        color: ColorSpace::Srgb,
    };
    let encoder = Encoder::new(&config).unwrap();
    let samples = Arc::new(Mutex::new(Vec::new()));
    for frame in 0..frames {
        let sink = Arc::clone(&samples);
        let image = code_screen(frame * SCROLL_PER_FRAME);
        encoder
            .encode(
                image.buffer(),
                u64::from(frame) * 16_667,
                keyframes.contains(&frame),
                move |result| {
                    sink.lock().unwrap().push(result.unwrap().unwrap());
                },
            )
            .unwrap();
    }
    encoder.flush().unwrap();
    samples.lock().unwrap().clone()
}

pub(crate) fn mean_error(a: &[u8], b: &[u8]) -> f64 {
    assert_eq!(a.len(), b.len());
    let total: f64 = a
        .iter()
        .zip(b)
        .enumerate()
        .filter(|(index, _)| index % 4 != 3)
        .map(|(_, (x, y))| f64::from(x.abs_diff(*y)))
        .sum();
    total / (f64::from(u32::try_from(a.len()).unwrap()) * 0.75)
}

pub(crate) fn decode_png(png: &[u8]) -> (Size, Vec<u8>) {
    let mut reader = png::Decoder::new(Cursor::new(png)).read_info().unwrap();
    let mut rgba = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut rgba).unwrap();
    rgba.truncate(info.buffer_size());
    (Size::new(info.width, info.height), rgba)
}

pub(crate) fn crop(pixels: &[u8], width: u32, rect: Rect) -> Vec<u8> {
    let stride = width as usize * 4;
    (rect.y as usize..rect.bottom() as usize)
        .flat_map(|row| {
            let start = row * stride + rect.x as usize * 4;
            pixels[start..start + rect.w as usize * 4].iter().copied()
        })
        .collect()
}

pub(crate) fn bgra_to_rgba(bgra: &[u8]) -> Vec<u8> {
    bgra.as_chunks::<4>()
        .0
        .iter()
        .flat_map(|pixel| [pixel[2], pixel[1], pixel[0], pixel[3]])
        .collect()
}

#[derive(Debug)]
pub(crate) enum SinkEvent {
    Frame(EncodedFrame),
    Dirty(u32, Vec<Rect>),
    Shape(CursorShape),
    Position(CursorPosition),
    Tiles(u32, Vec<RefineTile>),
    Failed(BackendFailure),
}

pub(crate) struct RecordingSink(pub(crate) mpsc::Sender<SinkEvent>);

impl StreamSink for RecordingSink {
    fn frame(&self, frame: EncodedFrame) {
        let _ = self.0.send(SinkEvent::Frame(frame));
    }

    fn dirty(&self, frame: u32, rects: &[Rect]) {
        let _ = self.0.send(SinkEvent::Dirty(frame, rects.to_vec()));
    }

    fn cursor_shape(&self, shape: CursorShape) {
        let _ = self.0.send(SinkEvent::Shape(shape));
    }

    fn cursor_position(&self, position: CursorPosition) {
        let _ = self.0.send(SinkEvent::Position(position));
    }

    fn tiles(&self, frame: u32, tiles: Vec<RefineTile>) {
        let _ = self.0.send(SinkEvent::Tiles(frame, tiles));
    }

    fn failed(&self, failure: BackendFailure) {
        let _ = self.0.send(SinkEvent::Failed(failure));
    }
}
