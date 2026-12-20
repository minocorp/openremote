use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use openremote_media::{IndicatorInfo, SystemSink};

type Observer = Arc<dyn Fn(Option<&IndicatorInfo>) + Send + Sync>;

#[derive(Clone, Default)]
pub struct HostIndicator {
    shared: Arc<Mutex<Shared>>,
}

#[derive(Default)]
struct Shared {
    current: Option<IndicatorInfo>,
    observers: Vec<Observer>,
    session: Option<Arc<dyn SystemSink>>,
}

impl HostIndicator {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn observe(&self, observer: impl Fn(Option<&IndicatorInfo>) + Send + Sync + 'static) {
        let observer: Observer = Arc::new(observer);
        let current = {
            let mut shared = self.lock();
            shared.observers.push(Arc::clone(&observer));
            shared.current.clone()
        };
        observer(current.as_ref());
    }

    pub fn current(&self) -> Option<IndicatorInfo> {
        self.lock().current.clone()
    }

    pub fn request_end(&self) {
        let session = self.lock().session.clone();
        if let Some(session) = session {
            session.end_requested();
        }
    }

    pub(crate) fn show(&self, indicator: Option<IndicatorInfo>) {
        let (observers, current) = {
            let mut shared = self.lock();
            if shared.current == indicator {
                return;
            }
            shared.current = indicator;
            (shared.observers.clone(), shared.current.clone())
        };
        for observer in observers {
            observer(current.as_ref());
        }
    }

    pub(crate) fn attach(&self, session: Arc<dyn SystemSink>) {
        self.lock().session = Some(session);
    }

    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl std::fmt::Debug for HostIndicator {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("HostIndicator")
            .field("current", &self.current())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use openremote_media::{Role, SystemState};

    use super::*;

    fn alice(role: Role) -> IndicatorInfo {
        IndicatorInfo {
            device_name: "Mac mini".to_owned(),
            user_name: "alice@example.com".to_owned(),
            role,
        }
    }

    fn recording(indicator: &HostIndicator) -> Arc<Mutex<Vec<Option<IndicatorInfo>>>> {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        indicator.observe(move |current| sink.lock().unwrap().push(current.cloned()));
        seen
    }

    #[derive(Default)]
    struct EndCounter(AtomicUsize);

    impl SystemSink for EndCounter {
        fn changed(&self, _state: SystemState) {}

        fn end_requested(&self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn an_observer_sees_the_current_indicator_at_once_and_every_change_after() {
        let indicator = HostIndicator::new();
        indicator.show(Some(alice(Role::View)));
        let seen = recording(&indicator);
        indicator.show(Some(alice(Role::Control)));
        indicator.show(None);
        assert_eq!(
            *seen.lock().unwrap(),
            [Some(alice(Role::View)), Some(alice(Role::Control)), None]
        );
        assert_eq!(indicator.current(), None);
    }

    #[test]
    fn showing_the_same_indicator_again_notifies_nobody() {
        let indicator = HostIndicator::new();
        let seen = recording(&indicator);
        indicator.show(Some(alice(Role::View)));
        indicator.show(Some(alice(Role::View)));
        assert_eq!(seen.lock().unwrap().len(), 2);
    }

    #[test]
    fn ending_from_the_shell_reaches_the_watching_session() {
        let indicator = HostIndicator::new();
        indicator.request_end();
        let session = Arc::new(EndCounter::default());
        indicator.attach(Arc::clone(&session) as Arc<dyn SystemSink>);
        indicator.clone().request_end();
        assert_eq!(session.0.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn an_observer_may_read_the_indicator_while_being_notified() {
        let indicator = HostIndicator::new();
        let inner = indicator.clone();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        indicator.observe(move |_| sink.lock().unwrap().push(inner.current()));
        indicator.show(Some(alice(Role::View)));
        assert_eq!(*seen.lock().unwrap(), [None, Some(alice(Role::View))]);
    }
}
