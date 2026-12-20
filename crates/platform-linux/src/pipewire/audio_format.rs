use ::pipewire as pw;
use pw::spa::{
    param::{
        ParamType,
        audio::{AudioFormat, AudioInfoRaw},
    },
    pod::Object,
    sys,
    utils::SpaTypes,
};

use crate::pcm::{CHANNELS, SAMPLE_RATE};

pub(super) const FRAME_BYTES: usize = CHANNELS as usize * size_of::<f32>();

pub(super) fn wanted_format() -> Object {
    let mut info = AudioInfoRaw::new();
    info.set_format(AudioFormat::F32LE);
    info.set_rate(SAMPLE_RATE);
    info.set_channels(CHANNELS);
    let mut position = [0; sys::SPA_AUDIO_MAX_CHANNELS as usize];
    position[0] = sys::SPA_AUDIO_CHANNEL_FL;
    position[1] = sys::SPA_AUDIO_CHANNEL_FR;
    info.set_position(position);
    Object {
        type_: SpaTypes::ObjectParamFormat.as_raw(),
        id: ParamType::EnumFormat.as_raw(),
        properties: info.into(),
    }
}

pub(super) fn is_wanted(info: &AudioInfoRaw) -> bool {
    info.format() == AudioFormat::F32LE && info.rate() == SAMPLE_RATE && info.channels() == CHANNELS
}

pub(super) fn decode_f32le(bytes: &[u8], out: &mut Vec<f32>) {
    out.clear();
    out.extend(
        bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&sample| f32::from_le_bytes(sample)),
    );
}

#[cfg(test)]
mod tests {
    use pw::spa::pod::Pod;

    use super::*;
    use crate::pipewire::pod;

    #[test]
    fn the_wanted_format_is_48_khz_stereo_f32_and_parses_back() {
        let bytes = pod::serialize(wanted_format()).unwrap();
        let mut info = AudioInfoRaw::new();
        info.parse(Pod::from_bytes(&bytes).unwrap()).unwrap();
        assert!(is_wanted(&info));
        assert_eq!(
            info.position()[..2],
            [sys::SPA_AUDIO_CHANNEL_FL, sys::SPA_AUDIO_CHANNEL_FR]
        );
    }

    #[test]
    fn other_rates_and_channel_counts_are_not_wanted() {
        let mut info = AudioInfoRaw::new();
        info.set_format(AudioFormat::F32LE);
        info.set_rate(44_100);
        info.set_channels(2);
        assert!(!is_wanted(&info));
        info.set_rate(48_000);
        info.set_channels(6);
        assert!(!is_wanted(&info));
        info.set_channels(2);
        info.set_format(AudioFormat::S16LE);
        assert!(!is_wanted(&info));
    }

    #[test]
    fn little_endian_floats_are_decoded_and_a_ragged_tail_is_ignored() {
        let mut bytes = Vec::new();
        for sample in [0.5f32, -1.0, 0.25] {
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        bytes.push(9);
        let mut out = vec![7.0];
        decode_f32le(&bytes, &mut out);
        assert_eq!(out, [0.5, -1.0, 0.25]);
    }

    #[test]
    fn a_frame_is_one_float_per_channel() {
        assert_eq!(FRAME_BYTES, 8);
    }
}
