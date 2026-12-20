use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Debug, Clone, Default)]
pub(crate) struct CaptureVisibility {
    blind_to_secure_desktop: Arc<AtomicBool>,
}

impl CaptureVisibility {
    pub(crate) fn set_blind_to_secure_desktop(&self, blind: bool) {
        self.blind_to_secure_desktop.store(blind, Ordering::Release);
    }

    pub(crate) fn blind_to_secure_desktop(&self) -> bool {
        self.blind_to_secure_desktop.load(Ordering::Acquire)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clones_share_whether_the_capture_can_see_secure_desktops() {
        let capture = CaptureVisibility::default();
        let system = capture.clone();
        assert!(!system.blind_to_secure_desktop());
        capture.set_blind_to_secure_desktop(true);
        assert!(system.blind_to_secure_desktop());
    }
}
