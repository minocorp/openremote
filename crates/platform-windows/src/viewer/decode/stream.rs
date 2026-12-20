use super::{h264::stream::H264Stream, hevc::stream::HevcStream, job::Job, profile::Profile};
use crate::error::WindowsError;

#[derive(Debug)]
pub(crate) enum Stream {
    Hevc(HevcStream),
    H264(H264Stream),
}

impl Stream {
    pub(crate) fn new(profile: Profile) -> Self {
        match profile {
            Profile::HevcMain | Profile::HevcMain444 => Self::Hevc(HevcStream::new(profile.chroma())),
            Profile::H264 => Self::H264(H264Stream::new()),
        }
    }

    pub(crate) fn decode(&mut self, annexb: &[u8]) -> Result<Option<Job>, WindowsError> {
        match self {
            Self::Hevc(stream) => stream.decode(annexb),
            Self::H264(stream) => stream.decode(annexb),
        }
    }
}

#[cfg(test)]
mod tests {
    use openremote_media::bitstream::RECORDED;

    use super::*;

    #[test]
    fn every_recorded_keyframe_with_a_profile_decodes_into_a_job() {
        let mut decoded = 0;
        for keyframe in RECORDED {
            let Some(profile) = Profile::for_stream(keyframe.codec, keyframe.chroma, keyframe.bit_depth)
            else {
                continue;
            };
            let job = Stream::new(profile).decode(keyframe.annexb).unwrap().unwrap();
            assert!(job.references.is_empty(), "{profile:?}");
            assert!(job.geometry.slots > 2, "{profile:?}");
            decoded += 1;
        }
        assert_eq!(decoded, 3);
    }

    #[test]
    fn an_empty_access_unit_produces_no_picture() {
        for profile in Profile::ALL {
            assert_eq!(Stream::new(profile).decode(&[]), Ok(None), "{profile:?}");
        }
    }
}
