use openremote_media::{HostCondition, SystemState};

pub(crate) fn system_state(secure_desktop: bool, blind_to_secure_desktop: bool) -> SystemState {
    let unviewable = secure_desktop && blind_to_secure_desktop;
    SystemState {
        conditions: unviewable
            .then_some(HostCondition::LockedUnviewable)
            .into_iter()
            .collect(),
        missing_permissions: Vec::new(),
        secure_desktop,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Observation {
    pub(crate) report: Option<SystemState>,
    pub(crate) desktop_switched: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
enum LastDesktop {
    #[default]
    Unseen,
    Seen(Option<String>),
}

#[derive(Debug, Default)]
pub(crate) struct Tracker {
    reported: Option<SystemState>,
    desktop: LastDesktop,
}

impl Tracker {
    pub(crate) fn observe(&mut self, desktop: Option<String>, secure: bool, blind: bool) -> Observation {
        let state = system_state(secure, blind);
        let report = (self.reported.as_ref() != Some(&state)).then(|| state.clone());
        self.reported = Some(state);
        let current = LastDesktop::Seen(desktop);
        let desktop_switched = self.desktop != LastDesktop::Unseen && self.desktop != current;
        self.desktop = current;
        Observation {
            report,
            desktop_switched,
        }
    }

    pub(crate) fn forget_report(&mut self) {
        self.reported = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str) -> String {
        name.to_owned()
    }

    #[test]
    fn the_secure_desktop_is_unviewable_only_when_the_capture_is_blind_to_it() {
        let cases = [
            (false, false, false),
            (false, true, false),
            (true, false, false),
            (true, true, true),
        ];
        for (secure, blind, unviewable) in cases {
            let state = system_state(secure, blind);
            assert_eq!(state.secure_desktop, secure);
            assert_eq!(
                state.conditions.contains(&HostCondition::LockedUnviewable),
                unviewable,
                "{secure} {blind}"
            );
            assert_eq!(state.missing_permissions, []);
        }
    }

    #[test]
    fn the_first_observation_is_reported_and_repeats_are_not() {
        let mut tracker = Tracker::default();
        assert_eq!(
            tracker.observe(Some(named("Default")), false, false).report,
            Some(system_state(false, false))
        );
        assert_eq!(tracker.observe(Some(named("Default")), false, false).report, None);
        assert_eq!(tracker.observe(Some(named("Default")), false, true).report, None);
    }

    #[test]
    fn locking_and_unlocking_are_each_reported_once() {
        let mut tracker = Tracker::default();
        tracker.observe(Some(named("Default")), false, false);
        assert_eq!(
            tracker.observe(Some(named("Winlogon")), true, false).report,
            Some(system_state(true, false))
        );
        assert_eq!(tracker.observe(Some(named("Winlogon")), true, false).report, None);
        assert_eq!(
            tracker.observe(Some(named("Default")), false, false).report,
            Some(system_state(false, false))
        );
    }

    #[test]
    fn falling_back_to_a_capture_blind_to_the_lock_screen_is_reported() {
        let mut tracker = Tracker::default();
        tracker.observe(Some(named("Winlogon")), true, false);
        let report = tracker.observe(Some(named("Winlogon")), true, true).report;
        assert_eq!(
            report.map(|state| state.conditions),
            Some(vec![HostCondition::LockedUnviewable])
        );
    }

    #[test]
    fn a_new_watcher_hears_the_current_state_again() {
        let mut tracker = Tracker::default();
        tracker.observe(Some(named("Default")), false, false);
        tracker.forget_report();
        assert_eq!(
            tracker.observe(Some(named("Default")), false, false).report,
            Some(system_state(false, false))
        );
    }

    #[test]
    fn a_change_of_input_desktop_is_a_switch_but_the_first_look_is_not() {
        let mut tracker = Tracker::default();
        let switches: Vec<bool> = [
            Some(named("Default")),
            Some(named("Default")),
            Some(named("Winlogon")),
            None,
            None,
            Some(named("Default")),
        ]
        .into_iter()
        .map(|desktop| tracker.observe(desktop, false, false).desktop_switched)
        .collect();
        assert_eq!(switches, [false, false, true, true, false, true]);
    }
}
