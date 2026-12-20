use std::sync::Arc;

use openremote_proto::ipc::UnsupportedReason;

use super::{
    kms::{Card, Target},
    plan::{self, DisplayFacts},
};
use crate::error::LinuxError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DeviceState {
    Missing,
    Denied,
    Ready { connectors: usize },
}

impl DeviceState {
    pub(crate) fn unsupported(self) -> Option<UnsupportedReason> {
        match self {
            Self::Missing | Self::Ready { connectors: 0 } => Some(UnsupportedReason::NoSupportedSession),
            Self::Denied | Self::Ready { .. } => None,
        }
    }

    pub(crate) fn screen_granted(self) -> bool {
        matches!(self, Self::Ready { .. })
    }
}

#[derive(Debug)]
pub(crate) struct View {
    card: Option<Card>,
    virtual_names: Vec<String>,
}

impl View {
    pub(crate) fn open(virtual_names: Vec<String>) -> (Arc<Self>, DeviceState) {
        let (card, state) = match Card::open_preferred() {
            Ok(card) => {
                let connectors = card.connector_count();
                (Some(card), DeviceState::Ready { connectors })
            }
            Err(LinuxError::NotAllowed(_)) => (None, DeviceState::Denied),
            Err(error) => {
                tracing::warn!(%error, "no DRM device can be used for system mode");
                (None, DeviceState::Missing)
            }
        };
        (Arc::new(Self { card, virtual_names }), state)
    }

    pub(crate) fn card(&self) -> Result<&Card, LinuxError> {
        self.card.as_ref().ok_or(LinuxError::Unavailable("a DRM device"))
    }

    pub(crate) fn displays(&self) -> Vec<DisplayFacts> {
        let Ok(card) = self.card() else {
            return Vec::new();
        };
        match card.probe_all() {
            Ok(probed) => {
                let facts: Vec<_> = probed.into_iter().map(|entry| entry.facts).collect();
                plan::displays(&facts, &self.virtual_names)
            }
            Err(error) => {
                tracing::warn!(%error, "listing the display connectors failed");
                Vec::new()
            }
        }
    }

    pub(crate) fn target(&self, display: u32) -> Option<Target> {
        let card = self.card().ok()?;
        let probed = card.probe_all().ok()?;
        let facts: Vec<_> = probed.iter().map(|entry| entry.facts.clone()).collect();
        let shown = plan::displays(&facts, &self.virtual_names)
            .into_iter()
            .find(|candidate| candidate.id == display && candidate.capturable)?;
        let entry = probed.iter().find(|entry| entry.facts.name == shown.name)?;
        Some(Target {
            connector: entry.handle,
            name: shown.name,
            crtc: shown.crtc,
            size: shown.size,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_machine_without_a_drm_device_or_connector_is_unsupported() {
        assert_eq!(
            DeviceState::Missing.unsupported(),
            Some(UnsupportedReason::NoSupportedSession)
        );
        assert_eq!(
            DeviceState::Ready { connectors: 0 }.unsupported(),
            Some(UnsupportedReason::NoSupportedSession)
        );
    }

    #[test]
    fn a_card_without_a_monitor_or_without_permission_is_still_supported() {
        assert_eq!(DeviceState::Ready { connectors: 2 }.unsupported(), None);
        assert_eq!(DeviceState::Denied.unsupported(), None);
    }

    #[test]
    fn only_a_ready_device_grants_screen_access() {
        assert!(DeviceState::Ready { connectors: 1 }.screen_granted());
        assert!(!DeviceState::Denied.screen_granted());
        assert!(!DeviceState::Missing.screen_granted());
    }
}
