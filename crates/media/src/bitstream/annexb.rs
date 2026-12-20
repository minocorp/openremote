use crate::types::Codec;

const START_CODE: [u8; 4] = [0, 0, 0, 1];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NalKind {
    Vps,
    Sps,
    Pps,
    Delimiter,
    Payload,
}

impl NalKind {
    pub fn of(codec: Codec, nal: &[u8]) -> Self {
        let Some(&first) = nal.first() else {
            return Self::Delimiter;
        };
        match (codec, nal_type(codec, first)) {
            (Codec::Hevc, 32) => Self::Vps,
            (Codec::Hevc, 33) | (Codec::H264, 7) => Self::Sps,
            (Codec::Hevc, 34) | (Codec::H264, 8) => Self::Pps,
            (Codec::Hevc, 35) | (Codec::H264, 9) => Self::Delimiter,
            _ => Self::Payload,
        }
    }

    pub const fn is_parameter_set(self) -> bool {
        matches!(self, Self::Vps | Self::Sps | Self::Pps)
    }
}

const fn nal_type(codec: Codec, first: u8) -> u8 {
    match codec {
        Codec::Hevc => (first >> 1) & 0x3f,
        Codec::H264 => first & 0x1f,
    }
}

pub fn nal_units(stream: &[u8]) -> impl Iterator<Item = &[u8]> {
    let starts = start_code_ends(stream);
    let ends: Vec<usize> = starts
        .iter()
        .skip(1)
        .map(|&end| end - 3)
        .chain([stream.len()])
        .collect();
    starts
        .into_iter()
        .zip(ends)
        .map(|(start, end)| trim_trailing_zeros(&stream[start..end.max(start)]))
        .filter(|nal| !nal.is_empty())
}

pub fn push_nal(out: &mut Vec<u8>, nal: &[u8]) {
    out.extend_from_slice(&START_CODE);
    out.extend_from_slice(nal);
}

fn start_code_ends(stream: &[u8]) -> Vec<usize> {
    stream
        .windows(3)
        .enumerate()
        .filter(|(_, window)| *window == [0, 0, 1])
        .map(|(index, _)| index + 3)
        .collect()
}

fn trim_trailing_zeros(nal: &[u8]) -> &[u8] {
    let end = nal.iter().rposition(|&byte| byte != 0).map_or(0, |last| last + 1);
    &nal[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_on_three_and_four_byte_start_codes() {
        let cases: [(&[u8], Vec<&[u8]>); 2] = [
            (
                &[0, 0, 0, 1, 0x40, 1, 0, 0, 1, 0x42, 2, 3, 0, 0, 0, 1, 0x44, 4],
                vec![&[0x40, 1], &[0x42, 2, 3], &[0x44, 4]],
            ),
            (
                &[0, 0, 0, 1, 0x40, 1, 0, 0, 1, 0x42, 2, 3, 0, 0, 0, 1, 0x44, 0],
                vec![&[0x40, 1], &[0x42, 2, 3], &[0x44]],
            ),
        ];
        for (stream, expected) in cases {
            assert_eq!(nal_units(stream).collect::<Vec<_>>(), expected, "{stream:?}");
        }
    }

    #[test]
    fn data_before_the_first_start_code_is_ignored() {
        let nals: Vec<&[u8]> = nal_units(&[9, 9, 0, 0, 1, 0x26, 7]).collect();
        assert_eq!(nals, vec![&[0x26, 7][..]]);
    }

    #[test]
    fn a_stream_without_start_codes_has_no_units() {
        assert_eq!(nal_units(&[1, 2, 3]).count(), 0);
    }

    #[test]
    fn start_codes_with_nothing_between_them_yield_no_units() {
        let nals: Vec<&[u8]> = nal_units(&[0, 0, 1, 0, 0, 0, 1, 0x26, 7, 0, 0, 1, 0, 0]).collect();
        assert_eq!(nals, vec![&[0x26, 7][..]]);
    }

    #[test]
    fn classifies_hevc_and_h264_nal_units() {
        let cases = [
            (Codec::Hevc, 0x40, NalKind::Vps),
            (Codec::Hevc, 0x42, NalKind::Sps),
            (Codec::Hevc, 0x44, NalKind::Pps),
            (Codec::Hevc, 0x46, NalKind::Delimiter),
            (Codec::Hevc, 0x26, NalKind::Payload),
            (Codec::Hevc, 0x02, NalKind::Payload),
            (Codec::Hevc, 0x4e, NalKind::Payload),
            (Codec::H264, 0x67, NalKind::Sps),
            (Codec::H264, 0x68, NalKind::Pps),
            (Codec::H264, 0x09, NalKind::Delimiter),
            (Codec::H264, 0x65, NalKind::Payload),
            (Codec::H264, 0x41, NalKind::Payload),
        ];
        for (codec, first, expected) in cases {
            assert_eq!(NalKind::of(codec, &[first, 0]), expected, "{codec:?} {first:#x}");
        }
    }

    #[test]
    fn an_empty_nal_unit_reads_as_a_delimiter() {
        assert_eq!(NalKind::of(Codec::Hevc, &[]), NalKind::Delimiter);
        assert_eq!(NalKind::of(Codec::H264, &[]), NalKind::Delimiter);
    }

    #[test]
    fn video_sequence_and_picture_parameter_sets_are_the_parameter_sets() {
        let cases = [
            (NalKind::Vps, true),
            (NalKind::Sps, true),
            (NalKind::Pps, true),
            (NalKind::Delimiter, false),
            (NalKind::Payload, false),
        ];
        for (kind, expected) in cases {
            assert_eq!(kind.is_parameter_set(), expected, "{kind:?}");
        }
    }

    #[test]
    fn pushed_units_split_back_into_the_same_units() {
        let mut stream = Vec::new();
        push_nal(&mut stream, &[0x40, 1, 2]);
        push_nal(&mut stream, &[0x26, 9]);
        assert_eq!(&stream[..4], &START_CODE);
        assert_eq!(
            nal_units(&stream).collect::<Vec<_>>(),
            vec![&[0x40, 1, 2][..], &[0x26, 9][..]]
        );
    }
}
