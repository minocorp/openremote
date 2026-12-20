use std::{
    fmt,
    os::fd::OwnedFd,
    sync::{Arc, Mutex, PoisonError},
};

use ashpd::desktop::{
    Request,
    inhibit::{InhibitFlags, InhibitOptions, InhibitProxy},
};
use openremote_media::{CallError, IndicatorInfo, IndicatorText, SystemBackend, SystemSink, SystemState};
use tokio::sync::mpsc;

use super::{logind, notify};
use crate::{
    bus::Bus,
    conditions::{HostFacts, system_state},
    error::LinuxError,
};

const INHIBIT_REASON: &str = "A remote session is active";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Inhibitor {
    Portal,
    Logind,
}

pub(crate) struct Facts {
    stops_when_locked: bool,
    inner: Mutex<FactsInner>,
}

struct FactsInner {
    locked: bool,
    consent_required: bool,
    input_granted: bool,
    reported: SystemState,
    sink: Option<Arc<dyn SystemSink>>,
}

impl Facts {
    pub(crate) fn new(stops_when_locked: bool, input_granted: bool) -> Arc<Self> {
        let mut inner = FactsInner {
            locked: false,
            consent_required: false,
            input_granted,
            reported: SystemState::default(),
            sink: None,
        };
        inner.reported = inner.state(stops_when_locked);
        Arc::new(Self {
            stops_when_locked,
            inner: Mutex::new(inner),
        })
    }

    pub(crate) fn set_locked(&self, locked: bool) {
        self.update(|inner| inner.locked = locked);
    }

    pub(crate) fn set_consent_required(&self, required: bool) {
        self.update(|inner| inner.consent_required = required);
    }

    pub(crate) fn set_input_granted(&self, granted: bool) {
        self.update(|inner| inner.input_granted = granted);
    }

    fn update(&self, change: impl FnOnce(&mut FactsInner)) {
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        change(&mut inner);
        let state = inner.state(self.stops_when_locked);
        if state != inner.reported {
            inner.reported = state.clone();
            if let Some(sink) = &inner.sink {
                sink.changed(state);
            }
        }
    }

    fn state(&self) -> SystemState {
        self.inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .reported
            .clone()
    }

    fn watch(&self, sink: Arc<dyn SystemSink>) {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner).sink = Some(sink);
    }

    fn end_requested(&self) {
        let sink = self
            .inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .sink
            .clone();
        if let Some(sink) = sink {
            sink.end_requested();
        }
    }
}

impl FactsInner {
    fn state(&self, stops_when_locked: bool) -> SystemState {
        system_state(HostFacts {
            locked_unviewable: self.locked && stops_when_locked,
            consent_required: self.consent_required,
            input_granted: self.input_granted,
        })
    }
}

enum AwakeHold {
    Portal(Box<Request<()>>),
    Logind(OwnedFd),
}

pub(crate) struct DesktopSystem {
    bus: &'static Bus,
    facts: Arc<Facts>,
    inhibitor: Inhibitor,
    awake: Option<AwakeHold>,
    indicator: mpsc::UnboundedSender<Option<IndicatorInfo>>,
}

impl DesktopSystem {
    pub(crate) fn start(
        facts: Arc<Facts>,
        inhibitor: Inhibitor,
        text: IndicatorText,
    ) -> Result<Self, LinuxError> {
        let bus = Bus::shared()?;
        let (indicator, requests) = mpsc::unbounded_channel();
        let ending = Arc::clone(&facts);
        bus.spawn_task(async move {
            if let Err(error) = notify::run_indicator(text, requests, move || ending.end_requested()).await {
                tracing::warn!(%error, "the connection notification is unavailable");
            }
        });
        let locking = Arc::clone(&facts);
        bus.spawn_task(async move {
            if let Err(error) = logind::watch_lock(move |locked| locking.set_locked(locked)).await {
                tracing::warn!(%error, "the session lock state is unavailable");
            }
        });
        Ok(Self {
            bus,
            facts,
            inhibitor,
            awake: None,
            indicator,
        })
    }

    fn hold(&self) -> Result<AwakeHold, LinuxError> {
        match self.inhibitor {
            Inhibitor::Portal => self.bus.run(async {
                let portal = InhibitProxy::new()
                    .await
                    .map_err(|error| LinuxError::failed("Inhibit portal", error))?;
                let request = portal
                    .inhibit(
                        None,
                        InhibitFlags::IDLE | InhibitFlags::SUSPEND,
                        InhibitOptions::default().set_reason(INHIBIT_REASON),
                    )
                    .await
                    .map_err(|error| LinuxError::failed("Inhibit portal", error))?;
                Ok(AwakeHold::Portal(Box::new(request)))
            }),
            Inhibitor::Logind => self
                .bus
                .run(logind::inhibit_idle_and_sleep())
                .map(AwakeHold::Logind),
        }
    }

    fn release(&self, hold: AwakeHold) {
        match hold {
            AwakeHold::Portal(request) => {
                let result = self.bus.run(async move {
                    request
                        .close()
                        .await
                        .map_err(|error| LinuxError::failed("Inhibit portal", error))
                });
                if let Err(error) = result {
                    tracing::debug!(%error, "could not release the inhibition");
                }
            }
            AwakeHold::Logind(inhibitor) => drop(inhibitor),
        }
    }
}

impl fmt::Debug for DesktopSystem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DesktopSystem")
            .field("inhibitor", &self.inhibitor)
            .field("awake", &self.awake.is_some())
            .finish_non_exhaustive()
    }
}

impl SystemBackend for DesktopSystem {
    fn state(&self) -> SystemState {
        self.facts.state()
    }

    fn watch(&mut self, sink: Box<dyn SystemSink>) {
        self.facts.watch(Arc::from(sink));
    }

    fn lock_screen(&mut self) -> Result<(), CallError> {
        Ok(self.bus.run(logind::lock_own_session())?)
    }

    fn hold_awake(&mut self, on: bool) {
        if on && self.awake.is_none() {
            match self.hold() {
                Ok(hold) => self.awake = Some(hold),
                Err(error) => tracing::warn!(%error, "could not keep the computer awake"),
            }
        } else if !on && let Some(hold) = self.awake.take() {
            self.release(hold);
        }
    }

    fn set_indicator(&mut self, indicator: Option<IndicatorInfo>) {
        let _ = self.indicator.send(indicator);
    }
}

impl Drop for DesktopSystem {
    fn drop(&mut self) {
        if let Some(hold) = self.awake.take() {
            self.release(hold);
        }
    }
}

#[cfg(test)]
mod tests {
    use openremote_media::{HostCondition, PermissionKind};

    use super::*;

    #[derive(Default)]
    struct Recorder(Mutex<Vec<SystemState>>);

    impl SystemSink for Recorder {
        fn changed(&self, state: SystemState) {
            self.0.lock().unwrap().push(state);
        }

        fn end_requested(&self) {}
    }

    #[test]
    fn only_real_changes_reach_the_sink() {
        let facts = Facts::new(true, true);
        let recorder = Arc::new(Recorder::default());
        facts.watch(Arc::clone(&recorder) as Arc<dyn SystemSink>);
        facts.set_locked(false);
        facts.set_locked(true);
        facts.set_locked(true);
        assert_eq!(
            *recorder.0.lock().unwrap(),
            vec![SystemState {
                conditions: vec![HostCondition::LockedUnviewable],
                ..SystemState::default()
            }]
        );
    }

    #[test]
    fn a_lock_that_does_not_stop_capture_is_not_a_condition() {
        let facts = Facts::new(false, true);
        facts.set_locked(true);
        assert_eq!(facts.state(), SystemState::default());
    }

    #[test]
    fn consent_and_input_feed_the_reported_state() {
        let facts = Facts::new(false, false);
        facts.set_consent_required(true);
        let state = facts.state();
        assert_eq!(
            state.conditions,
            vec![
                HostCondition::InputPermissionMissing,
                HostCondition::ConsentRequired
            ]
        );
        assert_eq!(state.missing_permissions, vec![PermissionKind::Input]);
        facts.set_consent_required(false);
        facts.set_input_granted(true);
        assert_eq!(facts.state(), SystemState::default());
    }
}
