use std::any::Any;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use quinn::Connection;
use quinn_proto::RttEstimator;
use quinn_proto::congestion::{Controller, ControllerFactory};

const MIN_WINDOW: u64 = 64 * 1024;

#[derive(Debug, Default)]
pub struct CongestionLink {
    target_bps: AtomicU64,
    lost_bytes: AtomicU64,
}

impl CongestionLink {
    pub(crate) fn new(target_bps: u64) -> Arc<Self> {
        Arc::new(Self {
            target_bps: AtomicU64::new(target_bps),
            lost_bytes: AtomicU64::new(0),
        })
    }

    pub fn set_target_bps(&self, bps: u64) {
        self.target_bps.store(bps, Ordering::Relaxed);
    }

    pub fn target_bps(&self) -> u64 {
        self.target_bps.load(Ordering::Relaxed)
    }

    pub fn lost_bytes(&self) -> u64 {
        self.lost_bytes.load(Ordering::Relaxed)
    }

    fn report_loss(&self, bytes: u64) {
        self.lost_bytes.fetch_add(bytes, Ordering::Relaxed);
    }
}

pub fn congestion_link(connection: &Connection) -> Option<Arc<CongestionLink>> {
    connection
        .congestion_state()
        .into_any()
        .downcast::<Permissive>()
        .ok()
        .map(|controller| controller.link)
}

#[derive(Debug, Clone)]
pub(crate) struct Permissive {
    link: Arc<CongestionLink>,
    srtt: Duration,
}

impl Permissive {
    fn new(link: Arc<CongestionLink>) -> Self {
        Self {
            link,
            srtt: Duration::ZERO,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct PerConnection {
    start_bps: u64,
}

impl PerConnection {
    pub(crate) const fn new(start_bps: u64) -> Self {
        Self { start_bps }
    }
}

fn window_bytes(target_bps: u64, srtt: Duration) -> u64 {
    let bytes = u128::from(target_bps) * srtt.as_micros() * 2 / 8 / 1_000_000;
    u64::try_from(bytes).unwrap_or(u64::MAX).max(MIN_WINDOW)
}

impl Controller for Permissive {
    fn on_ack(&mut self, _now: Instant, _sent: Instant, _bytes: u64, _app_limited: bool, rtt: &RttEstimator) {
        self.srtt = rtt.get();
    }

    fn on_congestion_event(&mut self, _now: Instant, _sent: Instant, _persistent: bool, lost_bytes: u64) {
        self.link.report_loss(lost_bytes);
    }

    fn on_mtu_update(&mut self, _new_mtu: u16) {}

    fn window(&self) -> u64 {
        window_bytes(self.link.target_bps(), self.srtt)
    }

    fn clone_box(&self) -> Box<dyn Controller> {
        Box::new(self.clone())
    }

    fn initial_window(&self) -> u64 {
        MIN_WINDOW
    }

    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}

impl ControllerFactory for PerConnection {
    fn build(self: Arc<Self>, _now: Instant, _current_mtu: u16) -> Box<dyn Controller> {
        Box::new(Permissive::new(CongestionLink::new(self.start_bps)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_is_twice_the_bandwidth_delay_product_but_never_below_64_kib() {
        let cases = [
            (0, 0, MIN_WINDOW),
            (10_000_000, 0, MIN_WINDOW),
            (10_000_000, 10, MIN_WINDOW),
            (10_000_000, 50, 125_000),
            (100_000_000, 20, 500_000),
        ];
        for (target_bps, srtt_ms, window) in cases {
            assert_eq!(
                window_bytes(target_bps, Duration::from_millis(srtt_ms)),
                window,
                "{target_bps} {srtt_ms}"
            );
        }
    }

    fn link_of(controller: &dyn Controller) -> Arc<CongestionLink> {
        controller
            .clone_box()
            .into_any()
            .downcast::<Permissive>()
            .unwrap()
            .link
    }

    #[test]
    fn every_connection_gets_its_own_link_starting_at_the_configured_rate() {
        let factory = Arc::new(PerConnection::new(10_000_000));
        let mut first = Arc::clone(&factory).build(Instant::now(), 1232);
        let second = factory.build(Instant::now(), 1232);
        assert_eq!(first.window(), MIN_WINDOW);
        assert_eq!(first.initial_window(), MIN_WINDOW);
        let (first_link, second_link) = (link_of(first.as_ref()), link_of(second.as_ref()));
        assert!(!Arc::ptr_eq(&first_link, &second_link));
        assert_eq!(first_link.target_bps(), 10_000_000);
        first.on_congestion_event(Instant::now(), Instant::now(), false, 1_500);
        first.on_congestion_event(Instant::now(), Instant::now(), true, 500);
        first_link.set_target_bps(20_000_000);
        assert_eq!(
            (first_link.lost_bytes(), first_link.target_bps()),
            (2_000, 20_000_000)
        );
        assert_eq!(
            (second_link.lost_bytes(), second_link.target_bps()),
            (0, 10_000_000)
        );
    }

    #[test]
    fn a_clone_of_a_controller_reads_the_same_link_live() {
        let controller = Arc::new(PerConnection::new(10_000_000)).build(Instant::now(), 1232);
        let link = link_of(controller.as_ref());
        link.set_target_bps(30_000_000);
        assert_eq!(link_of(controller.as_ref()).target_bps(), 30_000_000);
        assert_eq!(
            controller
                .clone_box()
                .into_any()
                .downcast::<Permissive>()
                .unwrap()
                .srtt,
            Duration::ZERO
        );
    }

    #[test]
    fn the_window_grows_with_the_measured_rtt() {
        let link = CongestionLink::new(80_000_000);
        let mut controller = Permissive::new(link);
        controller.srtt = Duration::from_millis(40);
        assert_eq!(controller.window(), 800_000);
    }
}
