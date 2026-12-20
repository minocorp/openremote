use objc2_core_foundation::{CFDictionary, CFRetained, CFString, CFType};
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetHeight, CVPixelBufferGetWidth, kCVPixelBufferIOSurfacePropertiesKey,
    kCVPixelBufferMetalCompatibilityKey, kCVPixelBufferPixelFormatTypeKey,
};
use openremote_media::{Rect, Size};

use crate::cf;

#[derive(Debug, Clone)]
pub(crate) struct SendablePixelBuffer(CFRetained<CVPixelBuffer>);

unsafe impl Send for SendablePixelBuffer {}
unsafe impl Sync for SendablePixelBuffer {}

impl SendablePixelBuffer {
    pub(crate) fn new(buffer: CFRetained<CVPixelBuffer>) -> Self {
        Self(buffer)
    }

    pub(crate) fn buffer(&self) -> &CVPixelBuffer {
        &self.0
    }

    pub(crate) fn size(&self) -> Size {
        let to_u32 = |value: usize| u32::try_from(value).unwrap_or(u32::MAX);
        Size::new(
            to_u32(CVPixelBufferGetWidth(&self.0)),
            to_u32(CVPixelBufferGetHeight(&self.0)),
        )
    }
}

pub(crate) fn surface_attributes(pixel_format: u32) -> cf::Dictionary {
    let empty: CFRetained<CFDictionary<CFString, CFType>> = CFDictionary::empty();
    let format = cf::int(i64::from(pixel_format));
    cf::dictionary(&[
        (key_pixel_format(), &format),
        (key_io_surface_properties(), &empty),
        (key_metal_compatibility(), cf::boolean(true)),
    ])
}

pub(crate) fn bgra_to_rgba(bytes: &[u8], stride: usize, rect: Rect) -> Vec<u8> {
    let (x, y, w, h) = (rect.x as usize, rect.y as usize, rect.w as usize, rect.h as usize);
    let mut rgba = Vec::with_capacity(w * h * 4);
    for row in y..y + h {
        let start = row * stride + x * 4;
        for pixel in bytes[start..start + w * 4].as_chunks::<4>().0 {
            rgba.extend_from_slice(&[pixel[2], pixel[1], pixel[0], pixel[3]]);
        }
    }
    rgba
}

pub(crate) fn encode_png(size: Size, rgba: &[u8]) -> Option<Vec<u8>> {
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, size.w, size.h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(rgba).ok()?;
    writer.finish().ok()?;
    Some(png)
}

fn key_pixel_format() -> &'static CFString {
    unsafe { kCVPixelBufferPixelFormatTypeKey }
}

fn key_io_surface_properties() -> &'static CFString {
    unsafe { kCVPixelBufferIOSurfacePropertiesKey }
}

fn key_metal_compatibility() -> &'static CFString {
    unsafe { kCVPixelBufferMetalCompatibilityKey }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bgra_rows_become_rgba_tiles() {
        let stride = 16;
        let mut bytes = vec![0u8; stride * 2];
        bytes[4..8].copy_from_slice(&[1, 2, 3, 255]);
        bytes[stride + 4..stride + 8].copy_from_slice(&[4, 5, 6, 255]);
        assert_eq!(
            bgra_to_rgba(&bytes, stride, Rect::new(1, 0, 1, 2)),
            vec![3, 2, 1, 255, 6, 5, 4, 255]
        );
    }
}
