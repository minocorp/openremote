use std::net::SocketAddr;

use openremote_auth::{Access, Fingerprint, Peer};
use openremote_media::CodecCaps;
use openremote_proto::wire::{ClientMessage, Feature, Hello, Os, Purpose, Screen};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Verdict {
    Pending,
    RateLimited,
    Allowed(Access),
    Denied,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Viewer {
    pub(super) device_name: String,
    pub(super) user_name: String,
    pub(super) os: Os,
    pub(super) caps: CodecCaps,
    pub(super) screen: Option<Screen>,
    pub(super) features: Vec<Feature>,
    pub(super) biometric_key: Vec<u8>,
    pub(super) prepare_display: u32,
}

impl Viewer {
    pub(super) fn new(hello: &Hello, peer: &Peer) -> Self {
        Self {
            device_name: hello.device_name.clone(),
            user_name: user_name(peer),
            os: Os::try_from(hello.device_os).unwrap_or(Os::Unspecified),
            caps: hello
                .decode_caps
                .as_ref()
                .map_or_default(openremote_proto::wire::CodecCaps::decoders),
            screen: hello.viewer_screen,
            features: hello
                .features
                .iter()
                .filter_map(|&raw| Feature::try_from(raw).ok())
                .collect(),
            biometric_key: hello.biometric_public_key.to_vec(),
            prepare_display: hello.prepare_display_id,
        }
    }

    pub(super) fn has(&self, feature: Feature) -> bool {
        self.features.contains(&feature)
    }

    pub(super) fn holds(&self, key: Fingerprint) -> bool {
        !self.biometric_key.is_empty() && Fingerprint::of(&self.biometric_key) == key
    }
}

pub(super) fn user_name(peer: &Peer) -> String {
    if peer.display_name.is_empty() {
        peer.login_name.clone()
    } else {
        peer.display_name.clone()
    }
}

#[derive(Debug)]
pub(super) struct Conn {
    pub(super) remote: SocketAddr,
    pub(super) device: Fingerprint,
    pub(super) exporter: [u8; 32],
    pub(super) verdict: Verdict,
    pub(super) peer: Option<Peer>,
    pub(super) queued: Vec<ClientMessage>,
    pub(super) purpose: Option<Purpose>,
    pub(super) viewer: Option<Viewer>,
    pub(super) close_at_us: Option<u64>,
    pub(super) closing: bool,
}

impl Conn {
    pub(super) const fn new(
        remote: SocketAddr,
        device: Fingerprint,
        exporter: [u8; 32],
        verdict: Verdict,
    ) -> Self {
        Self {
            remote,
            device,
            exporter,
            verdict,
            peer: None,
            queued: Vec::new(),
            purpose: None,
            viewer: None,
            close_at_us: None,
            closing: false,
        }
    }

    pub(super) const fn access(&self) -> Option<Access> {
        match self.verdict {
            Verdict::Allowed(access) => Some(access),
            Verdict::Pending | Verdict::RateLimited | Verdict::Denied => None,
        }
    }
}
