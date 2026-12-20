use openremote_media::{Chroma, Size};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Picture {
    pub(crate) size: Size,
    pub(crate) chroma_size: Size,
    pub(crate) bit_depth: u8,
    pub(crate) luma: Vec<u8>,
    pub(crate) chroma: Vec<u8>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Plane<'a> {
    pub(crate) data: &'a [u8],
    pub(crate) stride: usize,
}

pub(crate) const fn chroma_size(size: Size, chroma: Chroma) -> Size {
    match chroma {
        Chroma::Yuv420 => Size::new(size.w.div_ceil(2), size.h.div_ceil(2)),
        Chroma::Yuv422 => Size::new(size.w.div_ceil(2), size.h),
        Chroma::Yuv444 => size,
    }
}

pub(crate) const fn sample_bytes(bit_depth: u8) -> usize {
    if bit_depth > 8 { 2 } else { 1 }
}

pub(crate) fn pack_luma(plane: Plane<'_>, size: Size, bit_depth: u8) -> Option<Vec<u8>> {
    let row_bytes = size.w as usize * sample_bytes(bit_depth);
    let mut packed = Vec::with_capacity(row_bytes * size.h as usize);
    for row in rows(plane, size.h, row_bytes)? {
        if bit_depth > 8 {
            raise_to_sixteen_bits(row, bit_depth, &mut packed);
        } else {
            packed.extend_from_slice(row);
        }
    }
    Some(packed)
}

pub(crate) fn pack_chroma(blue: Plane<'_>, red: Plane<'_>, size: Size, bit_depth: u8) -> Option<Vec<u8>> {
    let width = sample_bytes(bit_depth);
    let row_bytes = size.w as usize * width;
    let mut packed = Vec::with_capacity(row_bytes * 2 * size.h as usize);
    for (blue_row, red_row) in rows(blue, size.h, row_bytes)?.zip(rows(red, size.h, row_bytes)?) {
        for (blue_sample, red_sample) in blue_row.chunks_exact(width).zip(red_row.chunks_exact(width)) {
            if bit_depth > 8 {
                raise_to_sixteen_bits(blue_sample, bit_depth, &mut packed);
                raise_to_sixteen_bits(red_sample, bit_depth, &mut packed);
            } else {
                packed.extend_from_slice(&[blue_sample[0], red_sample[0]]);
            }
        }
    }
    Some(packed)
}

fn rows(plane: Plane<'_>, count: u32, row_bytes: usize) -> Option<impl Iterator<Item = &[u8]>> {
    let count = count as usize;
    let last_end = count
        .checked_sub(1)
        .map_or(0, |last| last * plane.stride + row_bytes);
    (plane.stride >= row_bytes && plane.data.len() >= last_end).then(|| {
        plane
            .data
            .chunks(plane.stride.max(1))
            .take(count)
            .map(move |row| &row[..row_bytes])
    })
}

fn raise_to_sixteen_bits(little_endian: &[u8], bit_depth: u8, packed: &mut Vec<u8>) {
    let shift = 16 - u32::from(bit_depth.min(16));
    for sample in little_endian.as_chunks::<2>().0 {
        let raised = u16::from_le_bytes(*sample) << shift;
        packed.extend_from_slice(&raised.to_le_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chroma_planes_are_subsampled_by_the_layout() {
        let size = Size::new(5, 3);
        assert_eq!(chroma_size(size, Chroma::Yuv420), Size::new(3, 2));
        assert_eq!(chroma_size(size, Chroma::Yuv422), Size::new(3, 3));
        assert_eq!(chroma_size(size, Chroma::Yuv444), size);
    }

    #[test]
    fn luma_rows_lose_their_padding() {
        let data = [1, 2, 3, 0, 0, 4, 5, 6, 0, 0];
        let plane = Plane {
            data: &data,
            stride: 5,
        };
        assert_eq!(pack_luma(plane, Size::new(3, 2), 8), Some(vec![1, 2, 3, 4, 5, 6]));
    }

    #[test]
    fn the_last_row_does_not_need_its_padding() {
        let data = [1, 2, 3, 0, 0, 4, 5, 6];
        let plane = Plane {
            data: &data,
            stride: 5,
        };
        assert_eq!(pack_luma(plane, Size::new(3, 2), 8), Some(vec![1, 2, 3, 4, 5, 6]));
    }

    #[test]
    fn a_plane_shorter_than_its_size_is_refused() {
        let data = [1, 2, 3, 0, 0, 4, 5];
        let plane = Plane {
            data: &data,
            stride: 5,
        };
        assert_eq!(pack_luma(plane, Size::new(3, 2), 8), None);
        let narrow = Plane {
            data: &data,
            stride: 2,
        };
        assert_eq!(pack_luma(narrow, Size::new(3, 2), 8), None);
    }

    #[test]
    fn ten_bit_luma_moves_to_the_high_bits_of_sixteen() {
        let data = 940u16.to_le_bytes();
        let plane = Plane {
            data: &data,
            stride: 2,
        };
        let packed = pack_luma(plane, Size::new(1, 1), 10).unwrap();
        assert_eq!(u16::from_le_bytes([packed[0], packed[1]]), 940 << 6);
    }

    #[test]
    fn blue_and_red_differences_alternate_in_the_chroma_plane() {
        let blue = Plane {
            data: &[10, 11, 12, 13],
            stride: 2,
        };
        let red = Plane {
            data: &[20, 21, 22, 23],
            stride: 2,
        };
        assert_eq!(
            pack_chroma(blue, red, Size::new(2, 2), 8),
            Some(vec![10, 20, 11, 21, 12, 22, 13, 23])
        );
    }

    #[test]
    fn ten_bit_chroma_alternates_raised_samples() {
        let blue = 512u16.to_le_bytes();
        let red = 960u16.to_le_bytes();
        let packed = pack_chroma(
            Plane {
                data: &blue,
                stride: 2,
            },
            Plane {
                data: &red,
                stride: 2,
            },
            Size::new(1, 1),
            10,
        )
        .unwrap();
        assert_eq!(
            [
                u16::from_le_bytes([packed[0], packed[1]]),
                u16::from_le_bytes([packed[2], packed[3]])
            ],
            [512 << 6, 960 << 6]
        );
    }
}
