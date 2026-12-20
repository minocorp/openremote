use std::ptr::{self, NonNull};

use objc2_core_foundation::CFDictionary;
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferCreate, CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow,
    CVPixelBufferGetHeight, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags,
    CVPixelBufferUnlockBaseAddress, kCVPixelFormatType_32BGRA,
};
use openremote_media::{Rect, Size};

use crate::{
    cf,
    error::AppleError,
    pixels::{self, SendablePixelBuffer},
};

pub(crate) fn new_bgra(size: Size) -> Result<SendablePixelBuffer, AppleError> {
    let attributes = pixels::surface_attributes(kCVPixelFormatType_32BGRA);
    let mut buffer: *mut CVPixelBuffer = ptr::null_mut();
    let status = create_pixel_buffer(size, attributes.as_opaque(), &mut buffer);
    AppleError::check("CVPixelBufferCreate", status)?;
    cf::take_created(buffer)
        .map(SendablePixelBuffer::new)
        .ok_or(AppleError::Unavailable("pixel buffer"))
}

pub(crate) fn write_bgra(
    buffer: &SendablePixelBuffer,
    paint: impl FnOnce(&mut [u8], usize),
) -> Result<(), AppleError> {
    let flags = CVPixelBufferLockFlags(0);
    AppleError::check("CVPixelBufferLockBaseAddress", lock(buffer.buffer(), flags))?;
    paint_locked_bytes(buffer.buffer(), paint);
    unlock(buffer.buffer(), flags);
    Ok(())
}

pub(crate) fn read_rgba(buffer: &SendablePixelBuffer, rect: Rect) -> Result<Vec<u8>, AppleError> {
    let size = buffer.size();
    if rect.intersect(Rect::new(0, 0, size.w, size.h)) != Some(rect) {
        return Err(AppleError::Unavailable("pixels outside the capture"));
    }
    let flags = CVPixelBufferLockFlags::ReadOnly;
    AppleError::check("CVPixelBufferLockBaseAddress", lock(buffer.buffer(), flags))?;
    let stride = CVPixelBufferGetBytesPerRow(buffer.buffer());
    let pixels = locked_bytes(buffer.buffer()).map(|bytes| pixels::bgra_to_rgba(bytes, stride, rect));
    unlock(buffer.buffer(), flags);
    pixels.ok_or(AppleError::Unavailable("pixel memory"))
}

fn create_pixel_buffer(size: Size, attributes: &CFDictionary, out: &mut *mut CVPixelBuffer) -> i32 {
    unsafe {
        CVPixelBufferCreate(
            None,
            size.w as usize,
            size.h as usize,
            kCVPixelFormatType_32BGRA,
            Some(attributes),
            NonNull::from(out),
        )
    }
}

fn lock(buffer: &CVPixelBuffer, flags: CVPixelBufferLockFlags) -> i32 {
    unsafe { CVPixelBufferLockBaseAddress(buffer, flags) }
}

fn unlock(buffer: &CVPixelBuffer, flags: CVPixelBufferLockFlags) {
    unsafe { CVPixelBufferUnlockBaseAddress(buffer, flags) };
}

fn locked_bytes(buffer: &CVPixelBuffer) -> Option<&[u8]> {
    let base = NonNull::new(CVPixelBufferGetBaseAddress(buffer))?;
    let length = CVPixelBufferGetBytesPerRow(buffer) * CVPixelBufferGetHeight(buffer);
    Some(unsafe { std::slice::from_raw_parts(base.as_ptr().cast::<u8>(), length) })
}

fn paint_locked_bytes(buffer: &CVPixelBuffer, paint: impl FnOnce(&mut [u8], usize)) {
    let Some(base) = NonNull::new(CVPixelBufferGetBaseAddress(buffer)) else {
        return;
    };
    let stride = CVPixelBufferGetBytesPerRow(buffer);
    let length = stride * CVPixelBufferGetHeight(buffer);
    paint(
        unsafe { std::slice::from_raw_parts_mut(base.as_ptr().cast::<u8>(), length) },
        stride,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_painted_surface_reads_back_as_rgba() {
        let buffer = new_bgra(Size::new(64, 32)).unwrap();
        write_bgra(&buffer, |bytes, stride| {
            for row in bytes.chunks_mut(stride) {
                for pixel in row[..64 * 4].as_chunks_mut::<4>().0 {
                    *pixel = [10, 20, 30, 255];
                }
            }
        })
        .unwrap();
        let rgba = read_rgba(&buffer, Rect::new(60, 30, 4, 2)).unwrap();
        assert_eq!(rgba.len(), 4 * 2 * 4);
        assert!(
            rgba.as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| *pixel == [30, 20, 10, 255])
        );
        assert!(read_rgba(&buffer, Rect::new(62, 0, 4, 1)).is_err());
    }
}
