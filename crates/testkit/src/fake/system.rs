use std::fmt;
use std::sync::Arc;

use openremote_media::{CallError, IndicatorInfo, SystemBackend, SystemSink, SystemState};
use parking_lot::Mutex;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SystemCall {
    Watch,
    LockScreen,
    HoldAwake(bool),
    SetIndicator(Option<IndicatorInfo>),
}

#[derive(Clone, Default)]
pub struct FakeSystem {
    shared: Arc<Mutex<Shared>>,
}

#[derive(Default)]
struct Shared {
    state: SystemState,
    calls: Vec<SystemCall>,
    sink: Option<Arc<dyn SystemSink>>,
}

impl FakeSystem {
    pub fn calls(&self) -> Vec<SystemCall> {
        self.shared.lock().calls.clone()
    }

    pub fn set_state(&self, state: SystemState) {
        let sink = {
            let mut shared = self.shared.lock();
            shared.state.clone_from(&state);
            shared.sink.clone()
        };
        if let Some(sink) = sink {
            sink.changed(state);
        }
    }

    pub fn request_end(&self) {
        let sink = self.shared.lock().sink.clone();
        if let Some(sink) = sink {
            sink.end_requested();
        }
    }
}

impl fmt::Debug for FakeSystem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FakeSystem")
            .field("state", &self.shared.lock().state)
            .finish_non_exhaustive()
    }
}

impl SystemBackend for FakeSystem {
    fn state(&self) -> SystemState {
        self.shared.lock().state.clone()
    }

    fn watch(&mut self, sink: Box<dyn SystemSink>) {
        let mut shared = self.shared.lock();
        shared.calls.push(SystemCall::Watch);
        shared.sink = Some(Arc::from(sink));
    }

    fn lock_screen(&mut self) -> Result<(), CallError> {
        self.shared.lock().calls.push(SystemCall::LockScreen);
        Ok(())
    }

    fn hold_awake(&mut self, on: bool) {
        self.shared.lock().calls.push(SystemCall::HoldAwake(on));
    }

    fn set_indicator(&mut self, indicator: Option<IndicatorInfo>) {
        self.shared.lock().calls.push(SystemCall::SetIndicator(indicator));
    }
}

#[cfg(test)]
mod tests {
    use openremote_media::{HostCondition, PermissionKind, Role};

    use super::*;
    use crate::fake::witness::{Seen, Witness};

    #[test]
    fn a_scripted_state_change_reaches_the_watcher_and_is_reported_afterwards() {
        let mut system = FakeSystem::default();
        let witness = Witness::default();
        system.watch(witness.boxed());
        let locked = SystemState {
            conditions: vec![HostCondition::LockedUnviewable],
            missing_permissions: vec![PermissionKind::Input],
            secure_desktop: true,
        };
        system.set_state(locked.clone());
        assert_eq!(witness.take(), vec![Seen::System(locked.clone())]);
        assert_eq!(system.state(), locked);
    }

    #[test]
    fn the_person_at_the_host_can_ask_to_end_the_session() {
        let mut system = FakeSystem::default();
        let witness = Witness::default();
        system.watch(witness.boxed());
        system.request_end();
        assert_eq!(witness.take(), vec![Seen::EndRequested]);
    }

    #[test]
    fn session_side_effects_are_recorded_in_order() {
        let mut system = FakeSystem::default();
        let indicator = IndicatorInfo {
            device_name: "Mac mini".to_owned(),
            user_name: "alice@example.com".to_owned(),
            role: Role::Control,
        };
        system.set_indicator(Some(indicator.clone()));
        system.hold_awake(true);
        system.hold_awake(false);
        system.lock_screen().unwrap();
        system.set_indicator(None);
        assert_eq!(
            system.calls(),
            vec![
                SystemCall::SetIndicator(Some(indicator)),
                SystemCall::HoldAwake(true),
                SystemCall::HoldAwake(false),
                SystemCall::LockScreen,
                SystemCall::SetIndicator(None),
            ]
        );
    }
}
