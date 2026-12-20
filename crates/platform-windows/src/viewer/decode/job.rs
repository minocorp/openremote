use openremote_media::Size;

use super::{
    dxva::SliceShort,
    h264::dxva::{H264PictureParameters, H264QuantizationMatrix},
    hevc::dxva::{HevcPictureParameters, HevcQuantizationMatrix, HevcRangeExtensionParameters},
};
use crate::error::WindowsError;

const START_CODE: [u8; 3] = [0, 0, 1];
const ALIGNMENT: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Geometry {
    pub(crate) coded: Size,
    pub(crate) visible: Size,
    pub(crate) slots: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Arguments {
    Hevc {
        picture: HevcPictureParameters,
        matrix: Option<HevcQuantizationMatrix>,
    },
    HevcRangeExtension {
        picture: HevcRangeExtensionParameters,
        matrix: Option<HevcQuantizationMatrix>,
    },
    H264 {
        picture: H264PictureParameters,
        matrix: H264QuantizationMatrix,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Job {
    pub(crate) geometry: Geometry,
    pub(crate) arguments: Arguments,
    pub(crate) bitstream: Bitstream,
    pub(crate) target: usize,
    pub(crate) references: Vec<usize>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Bitstream {
    bytes: Vec<u8>,
    slices: Vec<SliceShort>,
}

impl Bitstream {
    pub(crate) fn from_slices<'a>(nals: impl IntoIterator<Item = &'a [u8]>) -> Result<Self, WindowsError> {
        let mut bitstream = Self::default();
        for nal in nals {
            bitstream.push(nal)?;
        }
        bitstream.pad()?;
        Ok(bitstream)
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub(crate) fn slices(&self) -> &[SliceShort] {
        &self.slices
    }

    fn push(&mut self, nal: &[u8]) -> Result<(), WindowsError> {
        let location = u32::try_from(self.bytes.len()).map_err(|_| WindowsError::Bitstream)?;
        let size = u32::try_from(START_CODE.len() + nal.len()).map_err(|_| WindowsError::Bitstream)?;
        self.bytes.extend_from_slice(&START_CODE);
        self.bytes.extend_from_slice(nal);
        self.slices.push(SliceShort {
            location,
            size,
            bad_slice_chopping: 0,
        });
        Ok(())
    }

    fn pad(&mut self) -> Result<(), WindowsError> {
        let padded = self.bytes.len().next_multiple_of(ALIGNMENT);
        let padding = u32::try_from(padded - self.bytes.len()).map_err(|_| WindowsError::Bitstream)?;
        self.bytes.resize(padded, 0);
        if let Some(last) = self.slices.last_mut() {
            last.size = last.size.checked_add(padding).ok_or(WindowsError::Bitstream)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slices_are_prefixed_with_three_byte_start_codes_and_padded_to_128_bytes() {
        let first = [0x26_u8, 0x01, 0xaf];
        let second = [0x02_u8, 0x01, 0xd0, 0x11];
        let bitstream = Bitstream::from_slices([&first[..], &second[..]]).unwrap();
        assert_eq!(bitstream.bytes().len(), 128);
        assert_eq!(
            &bitstream.bytes()[..13],
            &[0, 0, 1, 0x26, 0x01, 0xaf, 0, 0, 1, 0x02, 0x01, 0xd0, 0x11]
        );
        assert!(bitstream.bytes()[13..].iter().all(|&byte| byte == 0));
        let slices: Vec<(u32, u32)> = bitstream
            .slices()
            .iter()
            .map(|slice| (slice.location, slice.size))
            .collect();
        assert_eq!(slices, vec![(0, 6), (6, 122)]);
    }

    #[test]
    fn an_already_aligned_bitstream_gets_no_padding() {
        let nal = [0x26_u8; 125];
        let bitstream = Bitstream::from_slices([&nal[..]]).unwrap();
        assert_eq!(bitstream.bytes().len(), 128);
        assert_eq!({ bitstream.slices()[0].size }, 128);
    }
}
