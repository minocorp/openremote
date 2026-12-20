use openremote_media::{Rect, Size};

pub(crate) fn clip(rect: Rect, size: Size) -> Option<Rect> {
    rect.intersect(Rect::new(0, 0, size.w, size.h))
}

pub(crate) fn bgra_to_rgba(rows: &[u8], pitch: usize, width: u32, height: u32) -> Option<Vec<u8>> {
    let width = usize::try_from(width).ok()?;
    let height = usize::try_from(height).ok()?;
    let row_bytes = width.checked_mul(4)?;
    if pitch < row_bytes || rows.len() < pitch.checked_mul(height.checked_sub(1)?)? + row_bytes {
        return None;
    }
    let mut rgba = Vec::with_capacity(row_bytes * height);
    for row in 0..height {
        let start = row * pitch;
        for [blue, green, red, _] in rows[start..start + row_bytes].as_chunks::<4>().0 {
            rgba.extend_from_slice(&[*red, *green, *blue, u8::MAX]);
        }
    }
    Some(rgba)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_are_clipped_to_the_frame() {
        let size = Size::new(300, 200);
        assert_eq!(
            clip(Rect::new(256, 0, 256, 256), size),
            Some(Rect::new(256, 0, 44, 200))
        );
        assert_eq!(
            clip(Rect::new(0, 0, 256, 256), size),
            Some(Rect::new(0, 0, 256, 200))
        );
        assert_eq!(clip(Rect::new(300, 0, 10, 10), size), None);
    }

    #[test]
    fn padded_bgra_rows_become_tight_opaque_rgba() {
        let rows = [1, 2, 3, 0, 4, 5, 6, 0, 9, 9, 7, 8, 9, 0, 10, 11, 12, 0];
        assert_eq!(
            bgra_to_rgba(&rows, 10, 2, 2),
            Some(vec![3, 2, 1, 255, 6, 5, 4, 255, 9, 8, 7, 255, 12, 11, 10, 255])
        );
    }

    #[test]
    fn short_or_misaligned_pixel_rows_are_rejected() {
        assert_eq!(bgra_to_rgba(&[0; 15], 8, 2, 2), None);
        assert_eq!(bgra_to_rgba(&[0; 64], 4, 2, 2), None);
        assert_eq!(bgra_to_rgba(&[], 8, 2, 0), None);
    }
}
