mod awake;
mod conditions;
mod indicator;
mod lock;
mod watch;

use std::sync::Arc;

use objc2_core_foundation::{CFBoolean, CFDictionary, CFRetained, CFString, CFType};
use objc2_core_graphics::{CGDisplayIsAsleep, CGSessionCopyCurrentDictionary};
use openremote_media::{CallError, IndicatorInfo, PermissionKind, SystemBackend, SystemSink, SystemState};

pub use self::indicator::HostIndicator;
use self::{
    awake::AwakeAssertion,
    conditions::{Facts, system_state},
    watch::SystemWatch,
};
use crate::{display_ids, permissions};

const SCREEN_IS_LOCKED: &str = "CGSSessionScreenIsLocked";

#[derive(Debug)]
pub struct MacSystem {
    indicator: HostIndicator,
    awake: Option<AwakeAssertion>,
    watch: Option<SystemWatch>,
}

impl MacSystem {
    pub fn new(indicator: HostIndicator) -> Self {
        Self {
            indicator,
            awake: None,
            watch: None,
        }
    }
}

impl SystemBackend for MacSystem {
    fn state(&self) -> SystemState {
        current_state()
    }

    fn watch(&mut self, sink: Box<dyn SystemSink>) {
        let sink: Arc<dyn SystemSink> = Arc::from(sink);
        self.indicator.attach(Arc::clone(&sink));
        self.watch = None;
        self.watch = SystemWatch::start(sink, current_state)
            .inspect_err(|error| tracing::warn!(%error, "could not watch the system state"))
            .ok();
    }

    fn lock_screen(&mut self) -> Result<(), CallError> {
        lock::lock_now()
    }

    fn hold_awake(&mut self, on: bool) {
        if !on {
            self.awake = None;
        } else if self.awake.is_none() {
            self.awake = AwakeAssertion::hold()
                .inspect_err(|error| tracing::warn!(%error, "could not keep the display awake"))
                .ok();
        }
    }

    fn set_indicator(&mut self, indicator: Option<IndicatorInfo>) {
        self.indicator.show(indicator);
    }
}

fn current_state() -> SystemState {
    system_state(Facts {
        missing_permissions: [PermissionKind::Screen, PermissionKind::Input]
            .into_iter()
            .filter(|kind| !permissions::granted(*kind))
            .collect(),
        locked: session_locked(),
        displays_asleep: display_ids::online_displays()
            .into_iter()
            .all(|display| CGDisplayIsAsleep(display)),
    })
}

fn session_locked() -> bool {
    let Some(session) = CGSessionCopyCurrentDictionary() else {
        return false;
    };
    let session: CFRetained<CFDictionary<CFString, CFType>> = unsafe { CFRetained::cast_unchecked(session) };
    session
        .get(&CFString::from_static_str(SCREEN_IS_LOCKED))
        .and_then(|value| value.downcast::<CFBoolean>().ok())
        .is_some_and(|locked| locked.as_bool())
}

#[cfg(test)]
mod tests {
    use std::{sync::mpsc, time::Duration};

    use openremote_media::HostCondition;

    use super::*;

    struct States(std::sync::Mutex<mpsc::Sender<SystemState>>);

    impl SystemSink for States {
        fn changed(&self, state: SystemState) {
            let _ = self.0.lock().unwrap().send(state);
        }

        fn end_requested(&self) {}
    }

    #[test]
    fn every_missing_permission_is_also_a_condition() {
        let state = MacSystem::new(HostIndicator::new()).state();
        assert!(!state.secure_desktop);
        for kind in &state.missing_permissions {
            let condition = match kind {
                PermissionKind::Screen => HostCondition::ScreenPermissionMissing,
                PermissionKind::Input => HostCondition::InputPermissionMissing,
            };
            assert!(state.conditions.contains(&condition));
        }
    }

    #[test]
    #[ignore = "needs this Mac locked with every display asleep"]
    fn a_locked_mac_with_sleeping_displays_is_unviewable() {
        let state = MacSystem::new(HostIndicator::new()).state();
        assert!(state.conditions.contains(&HostCondition::LockedUnviewable));
    }

    #[test]
    fn watching_reports_the_current_state_first() {
        let (sender, receiver) = mpsc::channel();
        let mut system = MacSystem::new(HostIndicator::new());
        system.watch(Box::new(States(std::sync::Mutex::new(sender))));
        let first = receiver.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(first, system.state());
    }

    #[test]
    fn holding_awake_twice_keeps_one_assertion_and_releasing_drops_it() {
        let mut system = MacSystem::new(HostIndicator::new());
        system.hold_awake(true);
        system.hold_awake(true);
        assert!(system.awake.is_some());
        system.hold_awake(false);
        assert!(system.awake.is_none());
    }

    #[test]
    fn the_indicator_follows_set_indicator() {
        let indicator = HostIndicator::new();
        let mut system = MacSystem::new(indicator.clone());
        let info = IndicatorInfo {
            device_name: "Mac mini".to_owned(),
            user_name: "alice@example.com".to_owned(),
            role: openremote_media::Role::Control,
        };
        system.set_indicator(Some(info.clone()));
        assert_eq!(indicator.current(), Some(info));
    }

    #[test]
    #[ignore = "locks this Mac's screen"]
    fn locking_the_screen_succeeds() {
        MacSystem::new(HostIndicator::new()).lock_screen().unwrap();
    }
}
