pub(crate) mod capsule {
    pub(crate) const FILES_REVEAL_MS: u32 = 2000;
    pub(crate) const REVEAL_DWELL_MS: u32 = 300;
    pub(crate) const REVEAL_EDGE: f64 = 8.0;
}
pub(crate) mod card {
    pub(crate) const ASPECT: f64 = 1.6;
    pub(crate) const GAP: f64 = 24.0;
    pub(crate) const MAX_WIDTH: f64 = 420.0;
    pub(crate) const MIN_WIDTH: f64 = 220.0;
}
pub(crate) mod motion {
    pub(crate) mod capsule {
        pub(crate) const DURATION_MS: u32 = 180;
    }
    pub(crate) mod open {
        pub(crate) const DURATION_MS: u32 = 350;
        pub(crate) const SPRING_DAMPING: f64 = 0.86;
    }
    pub(crate) mod reduced {
        pub(crate) const DURATION_MS: u32 = 0;
    }
}
pub(crate) mod notice {
    pub(crate) const COLLAPSE_MS: u32 = 5000;
}
pub(crate) mod presence {
    pub(crate) const CHIP: f64 = 26.0;
    pub(crate) const DIM_OFFLINE: f64 = 0.4;
    pub(crate) const INSET: f64 = 12.0;
    pub(crate) const RING: f64 = 2.0;
    pub(crate) const RING_GAP: f64 = 2.0;
    pub(crate) mod pulse {
        pub(crate) const DURATION_MS: u32 = 600;
        pub(crate) const MIN_INTERVAL_MS: u32 = 800;
        pub(crate) const OPACITY_FROM: f64 = 0.6;
        pub(crate) const SCALE: f64 = 1.5;
    }
    pub(crate) mod pulse_reduced {
        pub(crate) const DURATION_MS: u32 = 200;
    }
}
pub(crate) mod radius {
    pub(crate) const CAPSULE: f64 = 999.0;
    pub(crate) const POPOVER: f64 = 12.0;
    pub(crate) const THUMB: f64 = 6.0;
}
pub(crate) mod session {
    pub(crate) const PROGRESS_DELAY_MS: u32 = 500;
}
pub(crate) mod space {
    pub(crate) const L: f64 = 16.0;
    pub(crate) const M: f64 = 12.0;
    pub(crate) const S: f64 = 8.0;
    pub(crate) const XL: f64 = 24.0;
    pub(crate) const XS: f64 = 4.0;
    pub(crate) const XXL: f64 = 32.0;
}
pub(crate) mod r#type {
    pub(crate) const APPROVAL_CODE: &str = "large_title";
    pub(crate) const CARD_TITLE: &str = "headline";
}
