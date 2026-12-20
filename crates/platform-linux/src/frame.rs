use std::os::fd::OwnedFd;

use openremote_media::{Rect, Size};

pub(crate) const fn fourcc(code: [u8; 4]) -> u32 {
    u32::from_le_bytes(code)
}

pub(crate) const XRGB8888: u32 = fourcc(*b"XR24");
pub(crate) const ARGB8888: u32 = fourcc(*b"AR24");
pub(crate) const XBGR8888: u32 = fourcc(*b"XB24");
pub(crate) const ABGR8888: u32 = fourcc(*b"AB24");

pub(crate) const LINEAR_MODIFIER: u64 = 0;
pub(crate) const INVALID_MODIFIER: u64 = 0x00ff_ffff_ffff_ffff;

#[derive(Debug)]
pub(crate) struct Plane {
    pub(crate) fd: OwnedFd,
    pub(crate) offset: u32,
    pub(crate) stride: u32,
}

#[derive(Debug)]
pub(crate) struct Dmabuf {
    pub(crate) size: Size,
    pub(crate) fourcc: u32,
    pub(crate) modifier: u64,
    pub(crate) planes: Vec<Plane>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Memory {
    pub(crate) size: Size,
    pub(crate) fourcc: u32,
    pub(crate) stride: u32,
    pub(crate) data: Vec<u8>,
}

#[derive(Debug)]
pub(crate) enum Pixels {
    Dmabuf(Dmabuf),
    Memory(Memory),
}

impl Pixels {
    pub(crate) const fn size(&self) -> Size {
        match self {
            Self::Dmabuf(dmabuf) => dmabuf.size,
            Self::Memory(memory) => memory.size,
        }
    }
}

pub(crate) fn rgba_region(memory: &Memory, rect: Rect) -> Option<Vec<u8>> {
    let order = channel_order(memory.fourcc)?;
    if rect.right() > memory.size.w || rect.bottom() > memory.size.h {
        return None;
    }
    let stride = usize::try_from(memory.stride).ok()?;
    let (left, width) = (rect.x as usize, rect.w as usize);
    let mut rgba = Vec::with_capacity(width * rect.h as usize * 4);
    for row in rect.y..rect.bottom() {
        let start = row as usize * stride + left * 4;
        let line = memory.data.get(start..start + width * 4)?;
        for &[a, b, c, d] in line.as_chunks::<4>().0 {
            let pixel = [a, b, c, d];
            rgba.extend_from_slice(&[pixel[order[0]], pixel[order[1]], pixel[order[2]], 255]);
        }
    }
    Some(rgba)
}

fn channel_order(fourcc: u32) -> Option<[usize; 3]> {
    match fourcc {
        XRGB8888 | ARGB8888 => Some([2, 1, 0]),
        XBGR8888 | ABGR8888 => Some([0, 1, 2]),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory(fourcc: u32) -> Memory {
        Memory {
            size: Size::new(2, 2),
            fourcc,
            stride: 12,
            data: vec![
                1, 2, 3, 0, 4, 5, 6, 0, 99, 99, 99, 99, 7, 8, 9, 0, 10, 11, 12, 0, 99, 99, 99, 99,
            ],
        }
    }

    #[test]
    fn xrgb_memory_is_read_as_rgba_with_opaque_alpha() {
        let rgba = rgba_region(&memory(XRGB8888), Rect::new(1, 0, 1, 2));
        assert_eq!(rgba, Some(vec![6, 5, 4, 255, 12, 11, 10, 255]));
    }

    #[test]
    fn xbgr_memory_keeps_its_channel_order() {
        let rgba = rgba_region(&memory(XBGR8888), Rect::new(0, 1, 2, 1));
        assert_eq!(rgba, Some(vec![7, 8, 9, 255, 10, 11, 12, 255]));
    }

    #[test]
    fn regions_outside_the_frame_or_in_unknown_formats_are_refused() {
        assert_eq!(rgba_region(&memory(XRGB8888), Rect::new(1, 1, 2, 1)), None);
        assert_eq!(
            rgba_region(&memory(fourcc(*b"NV12")), Rect::new(0, 0, 1, 1)),
            None
        );
    }

    #[test]
    fn fourcc_codes_match_drm_fourcc_h() {
        assert_eq!(XRGB8888, 0x3432_5258);
        assert_eq!(ABGR8888, 0x3432_4241);
    }
}
