use std::ops::Range;

use openremote_media::Size;

pub(super) const fn carries_pixels(chunk_size: u32, corrupted: bool) -> bool {
    chunk_size > 0 && !corrupted
}

pub(super) fn plane_stride(chunk_stride: i32, width: u32) -> Option<u32> {
    match chunk_stride {
        0 => width.checked_mul(4),
        stride => u32::try_from(stride).ok(),
    }
}

pub(super) fn memory_span(
    chunk_offset: u32,
    chunk_size: u32,
    stride: u32,
    size: Size,
    available: usize,
) -> Option<Range<usize>> {
    if size.w == 0 || size.h == 0 || u64::from(stride) < u64::from(size.w) * 4 {
        return None;
    }
    let needed = u64::from(stride) * u64::from(size.h - 1) + u64::from(size.w) * 4;
    let start = u64::from(chunk_offset);
    let end = start.checked_add(needed)?;
    if u64::from(chunk_size) < needed || end > u64::try_from(available).ok()? {
        return None;
    }
    Some(usize::try_from(start).ok()?..usize::try_from(end).ok()?)
}

pub(super) fn chunk_bytes(data: &[u8], chunk_offset: u32, chunk_size: u32) -> Option<&[u8]> {
    let start = usize::try_from(chunk_offset).ok()?;
    let end = start.checked_add(usize::try_from(chunk_size).ok()?)?;
    data.get(start..end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_or_corrupted_chunks_carry_no_pixels() {
        assert!(carries_pixels(4096, false));
        assert!(!carries_pixels(0, false));
        assert!(!carries_pixels(4096, true));
    }

    #[test]
    fn a_missing_stride_means_tightly_packed_rows() {
        assert_eq!(plane_stride(0, 1920), Some(7680));
        assert_eq!(plane_stride(8192, 1920), Some(8192));
    }

    #[test]
    fn a_negative_stride_is_refused() {
        assert_eq!(plane_stride(-7680, 1920), None);
    }

    #[test]
    fn a_whole_frame_in_the_chunk_is_copied_from_its_offset() {
        let size = Size::new(4, 3);
        assert_eq!(memory_span(0, 48, 16, size, 48), Some(0..48));
        assert_eq!(memory_span(8, 48, 16, size, 100), Some(8..56));
    }

    #[test]
    fn the_padding_after_the_last_row_is_not_required() {
        let size = Size::new(4, 3);
        assert_eq!(memory_span(0, 56, 20, size, 56), Some(0..56));
        assert_eq!(memory_span(0, 55, 20, size, 56), None);
    }

    #[test]
    fn a_chunk_smaller_than_the_frame_is_refused() {
        assert_eq!(memory_span(0, 47, 16, Size::new(4, 3), 48), None);
    }

    #[test]
    fn a_frame_running_past_the_mapped_memory_is_refused() {
        assert_eq!(memory_span(8, 48, 16, Size::new(4, 3), 50), None);
    }

    #[test]
    fn a_stride_narrower_than_a_row_is_refused() {
        assert_eq!(memory_span(0, 48, 12, Size::new(4, 3), 48), None);
    }

    #[test]
    fn an_empty_frame_size_is_refused() {
        assert_eq!(memory_span(0, 48, 16, Size::new(0, 3), 48), None);
        assert_eq!(memory_span(0, 48, 16, Size::new(4, 0), 48), None);
    }

    #[test]
    fn audio_bytes_come_from_the_chunk_window() {
        let data = [1, 2, 3, 4, 5, 6];
        assert_eq!(chunk_bytes(&data, 2, 3), Some(&data[2..5]));
        assert_eq!(chunk_bytes(&data, 0, 0), Some(&data[..0]));
        assert_eq!(chunk_bytes(&data, 4, 3), None);
        assert_eq!(chunk_bytes(&data, u32::MAX, u32::MAX), None);
    }
}
