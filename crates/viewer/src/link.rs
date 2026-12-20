use openremote_auth::{Fingerprint, certificate_fingerprint};
use openremote_media::CodecCaps;
use openremote_proto::wire;
use openremote_transport::ConnectError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewerInfo {
    pub app_version: String,
    pub device_name: String,
    pub os: wire::Os,
    pub decode_caps: CodecCaps,
    pub screen: wire::Screen,
    pub audio: bool,
    pub biometric_public_key: Option<Vec<u8>>,
}

impl ViewerInfo {
    pub(crate) fn features(&self) -> Vec<wire::Feature> {
        let mut features = vec![
            wire::Feature::LtrRecovery,
            wire::Feature::Fec,
            wire::Feature::Refine,
            wire::Feature::ClipboardRich,
            wire::Feature::Files,
            wire::Feature::VirtualDisplay,
        ];
        if self.audio {
            features.push(wire::Feature::Audio);
        }
        if self.biometric_public_key.is_some() {
            features.push(wire::Feature::Biometric);
        }
        features
    }

    pub(crate) fn hello(&self, purpose: wire::Purpose) -> wire::Hello {
        wire::Hello {
            protocol_minor: 0,
            app_version: self.app_version.clone(),
            device_name: self.device_name.clone(),
            device_os: self.os as i32,
            purpose: purpose as i32,
            decode_caps: Some(wire::CodecCaps::from_decoders(&self.decode_caps)),
            viewer_screen: Some(self.screen),
            features: self
                .features()
                .into_iter()
                .map(|feature| feature as i32)
                .collect(),
            resume_token: bytes::Bytes::new(),
            biometric_public_key: self.biometric_public_key.clone().unwrap_or_default().into(),
            prepare_display_id: 0,
        }
    }

    pub(crate) fn shares(&self, theirs: &[i32], feature: wire::Feature) -> bool {
        self.features().contains(&feature) && theirs.contains(&(feature as i32))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ConnectFailure {
    TimedOut,
    AlpnMismatch,
    PinRejected,
    Other(String),
}

pub(crate) fn pin_accepts(pin: Option<Fingerprint>, certificate_der: &[u8]) -> bool {
    pin.is_none_or(|pin| certificate_fingerprint(certificate_der).is_ok_and(|presented| presented == pin))
}

impl From<&ConnectError> for ConnectFailure {
    fn from(error: &ConnectError) -> Self {
        match error {
            ConnectError::TimedOut | ConnectError::Connection(_) => Self::TimedOut,
            ConnectError::AlpnMismatch => Self::AlpnMismatch,
            ConnectError::PinRejected => Self::PinRejected,
            ConnectError::Start(start) => Self::Other(format!("connect-{start}")),
        }
    }
}

#[cfg(test)]
pub(crate) mod fixtures {
    use super::*;

    pub(crate) fn viewer(biometric: bool) -> ViewerInfo {
        ViewerInfo {
            app_version: "1.0.0".into(),
            device_name: "iPad".into(),
            os: wire::Os::Ipados,
            decode_caps: CodecCaps::default(),
            screen: wire::Screen {
                logical_size: Some(wire::Size {
                    width: 1180,
                    height: 820,
                }),
                scale_milli: 2_000,
                refresh_millihz: 120_000,
            },
            audio: true,
            biometric_public_key: biometric.then(|| vec![0x30, 0x59, 1, 2, 3]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hello_advertises_audio_and_biometric_only_when_available() {
        let with = fixtures::viewer(true).hello(wire::Purpose::Session);
        assert!(with.features.contains(&(wire::Feature::Audio as i32)));
        assert!(with.features.contains(&(wire::Feature::Biometric as i32)));
        assert_eq!(with.biometric_public_key.as_ref(), [0x30, 0x59, 1, 2, 3]);
        let mut plain = fixtures::viewer(false);
        plain.audio = false;
        let without = plain.hello(wire::Purpose::Probe);
        assert!(!without.features.contains(&(wire::Feature::Audio as i32)));
        assert!(!without.features.contains(&(wire::Feature::Biometric as i32)));
        assert!(without.biometric_public_key.is_empty());
        assert_eq!(without.purpose, wire::Purpose::Probe as i32);
    }

    #[test]
    fn an_unpinned_host_is_trusted_on_first_use_and_a_pinned_one_must_match() {
        let identity = openremote_auth::generate_tls_identity(std::time::SystemTime::UNIX_EPOCH).unwrap();
        let der = identity.certificate_der;
        let pin = certificate_fingerprint(&der).unwrap();
        assert!(pin_accepts(None, &der));
        assert!(pin_accepts(Some(pin), &der));
        assert!(!pin_accepts(Some(Fingerprint([7; 32])), &der));
        assert!(!pin_accepts(Some(pin), b"not a certificate"));
    }

    #[test]
    fn a_feature_is_used_only_when_both_sides_advertise_it() {
        let viewer = fixtures::viewer(false);
        let host = [wire::Feature::Refine as i32, wire::Feature::Biometric as i32];
        assert!(viewer.shares(&host, wire::Feature::Refine));
        assert!(!viewer.shares(&host, wire::Feature::Biometric));
        assert!(!viewer.shares(&host, wire::Feature::Audio));
    }
}
