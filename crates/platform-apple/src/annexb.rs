#[cfg(target_os = "macos")]
use openremote_media::bitstream::push_nal;

pub(crate) const LENGTH_PREFIX_SIZE: i32 = 4;
#[cfg(target_os = "macos")]
const LENGTH_PREFIX: usize = LENGTH_PREFIX_SIZE.unsigned_abs() as usize;

#[cfg(target_os = "macos")]
pub(crate) fn length_prefixed_to_annexb(data: &[u8], out: &mut Vec<u8>) -> Option<()> {
    let mut rest = data;
    while !rest.is_empty() {
        let (length, tail) = rest.split_first_chunk::<LENGTH_PREFIX>()?;
        let length = usize::try_from(u32::from_be_bytes(*length)).ok()?;
        let nal = tail.get(..length)?;
        push_nal(out, nal);
        rest = &tail[length..];
    }
    Some(())
}

pub(crate) fn length_prefixed<'a>(nals: impl Iterator<Item = &'a [u8]>) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    for nal in nals {
        out.extend_from_slice(&u32::try_from(nal.len()).ok()?.to_be_bytes());
        out.extend_from_slice(nal);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn length_prefixing_writes_each_size_as_four_big_endian_bytes() {
        let nals: [&[u8]; 2] = [&[0x26, 1, 2, 3], &[0x02, 9]];
        let prefixed = length_prefixed(nals.into_iter()).unwrap();
        assert_eq!(prefixed, vec![0, 0, 0, 4, 0x26, 1, 2, 3, 0, 0, 0, 2, 0x02, 9]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn length_prefixed_round_trips_through_annexb() {
        let nals: [&[u8]; 2] = [&[0x26, 1, 2, 3], &[0x02, 9]];
        let prefixed = length_prefixed(nals.into_iter()).unwrap();
        let mut annexb = Vec::new();
        length_prefixed_to_annexb(&prefixed, &mut annexb).unwrap();
        assert_eq!(
            openremote_media::bitstream::nal_units(&annexb).collect::<Vec<_>>(),
            nals.to_vec()
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn lengths_past_the_end_are_rejected() {
        assert_eq!(
            length_prefixed_to_annexb(&[0, 0, 0, 9, 1, 2], &mut Vec::new()),
            None
        );
        assert_eq!(length_prefixed_to_annexb(&[0, 0, 1], &mut Vec::new()), None);
    }
}
