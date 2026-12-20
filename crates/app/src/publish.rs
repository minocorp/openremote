use openremote_proto::ui;

use crate::Language;

const MICROS_PER_SECOND: i64 = 1_000_000;
const WALL_RECHECK_US: u64 = 60_000_000;

#[derive(Debug)]
pub(crate) struct Publisher {
    language: Language,
    latest: Option<ui::AppState>,
    shown: Option<ui::AppState>,
    stale: bool,
    reword_us: Option<u64>,
}

impl Publisher {
    pub(crate) fn new(language: Language) -> Self {
        Self {
            language,
            latest: None,
            shown: None,
            stale: false,
            reword_us: None,
        }
    }

    pub(crate) fn show(&mut self, state: ui::AppState) {
        self.latest = Some(state);
        self.stale = true;
    }

    pub(crate) fn reword(&mut self) {
        self.stale = true;
    }

    pub(crate) fn next_deadline(&self) -> Option<u64> {
        self.reword_us
    }

    pub(crate) fn publish(&mut self, now_us: u64, now_unix_us: i64) -> Option<ui::AppState> {
        if !self.stale && self.reword_us.is_none_or(|at| now_us < at) {
            return None;
        }
        self.stale = false;
        let mut state = self.latest.clone()?;
        let next_change_unix_s = openremote_text::present(
            &mut state,
            self.language,
            now_unix_us.div_euclid(MICROS_PER_SECOND),
        );
        self.reword_us = next_change_unix_s.map(|at| now_us.saturating_add(wait_us(now_unix_us, at)));
        if self.shown.as_ref() == Some(&state) {
            return None;
        }
        self.shown = Some(state.clone());
        Some(state)
    }
}

fn wait_us(now_unix_us: i64, change_unix_s: i64) -> u64 {
    let until_change_us = change_unix_s
        .saturating_mul(MICROS_PER_SECOND)
        .saturating_sub(now_unix_us);
    u64::try_from(until_change_us)
        .unwrap_or_default()
        .min(WALL_RECHECK_US)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WALL_US: i64 = 1_797_612_000 * MICROS_PER_SECOND;
    const SECOND_US: u64 = 1_000_000;
    const MINUTE_US: u64 = 60 * SECOND_US;
    const HOUR_US: i64 = 3_600 * MICROS_PER_SECOND;

    fn offline_for(seconds: i64) -> ui::AppState {
        ui::AppState {
            machines: vec![ui::Machine {
                id: "node-mini".to_owned(),
                name: "Mac mini".to_owned(),
                status: Some(ui::MachineStatus {
                    status: Some(ui::machine_status::Status::Offline(ui::machine_status::Offline {
                        last_seen_unix_s: WALL_US / MICROS_PER_SECOND - seconds,
                    })),
                }),
                ..ui::Machine::default()
            }],
            ..ui::AppState::default()
        }
    }

    fn card_status(state: Option<ui::AppState>) -> Option<String> {
        state?.machines.into_iter().next()?.card.map(|card| card.status)
    }

    fn shown(state: ui::AppState) -> Publisher {
        let mut publisher = Publisher::new(Language::En);
        publisher.show(state);
        publisher
    }

    #[test]
    fn a_state_is_worded_with_the_wall_clock_at_the_moment_it_is_published() {
        let mut publisher = shown(offline_for(12_000));

        let worded = publisher.publish(5 * SECOND_US, WALL_US);

        assert_eq!(card_status(worded).as_deref(), Some("Turned off 3 hours ago"));
    }

    #[test]
    fn a_state_that_words_the_same_as_the_last_one_is_not_published_again() {
        let mut publisher = shown(offline_for(12_000));
        assert!(publisher.publish(0, WALL_US).is_some());

        publisher.show(offline_for(12_000));

        assert_eq!(publisher.publish(SECOND_US, WALL_US + 1), None);
    }

    #[test]
    fn nothing_is_published_until_the_words_are_due_or_a_new_state_arrives() {
        let mut publisher = shown(offline_for(0));
        assert!(publisher.publish(0, WALL_US).is_some());

        assert_eq!(publisher.publish(SECOND_US, WALL_US + HOUR_US), None);
    }

    #[test]
    fn the_words_are_redone_exactly_when_they_change() {
        let mut publisher = shown(offline_for(0));
        let first = publisher.publish(0, WALL_US);
        assert_eq!(card_status(first).as_deref(), Some("Turned off just now"));
        assert_eq!(publisher.next_deadline(), Some(MINUTE_US));

        let next = publisher.publish(MINUTE_US, WALL_US + 60 * MICROS_PER_SECOND);

        assert_eq!(card_status(next).as_deref(), Some("Turned off a minute ago"));
        assert_eq!(publisher.next_deadline(), Some(2 * MINUTE_US));
    }

    #[test]
    fn a_change_partway_through_a_second_is_waited_for_to_the_microsecond() {
        let mut publisher = shown(offline_for(0));

        publisher.publish(0, WALL_US + 250_000);

        assert_eq!(publisher.next_deadline(), Some(MINUTE_US - 250_000));
    }

    #[test]
    fn far_away_changes_are_checked_against_the_wall_clock_every_minute() {
        let mut publisher = shown(offline_for(3_600));
        let first = publisher.publish(0, WALL_US);
        assert_eq!(card_status(first).as_deref(), Some("Turned off an hour ago"));
        assert_eq!(publisher.next_deadline(), Some(MINUTE_US));

        assert_eq!(
            publisher.publish(MINUTE_US, WALL_US + 60 * MICROS_PER_SECOND),
            None
        );
        assert_eq!(publisher.next_deadline(), Some(2 * MINUTE_US));
    }

    #[test]
    fn a_sleep_that_stopped_the_monotonic_clock_is_caught_up_with_at_the_next_check() {
        let mut publisher = shown(offline_for(3_600));
        publisher.publish(0, WALL_US);

        let woken = publisher.publish(MINUTE_US, WALL_US + 8 * HOUR_US + 60 * MICROS_PER_SECOND);

        assert_eq!(card_status(woken).as_deref(), Some("Turned off 9 hours ago"));
    }

    #[test]
    fn rewording_reads_the_wall_clock_again_before_the_words_are_due() {
        let mut publisher = shown(offline_for(3_600));
        publisher.publish(0, WALL_US);

        publisher.reword();
        let reworded = publisher.publish(SECOND_US, WALL_US + 2 * HOUR_US);

        assert_eq!(card_status(reworded).as_deref(), Some("Turned off 3 hours ago"));
    }

    #[test]
    fn a_wall_clock_set_back_still_rechecks_within_a_minute() {
        let mut publisher = shown(offline_for(0));

        publisher.publish(0, WALL_US - 24 * HOUR_US);

        assert_eq!(publisher.next_deadline(), Some(MINUTE_US));
    }

    #[test]
    fn words_that_do_not_depend_on_the_time_need_no_deadline() {
        let mut publisher = shown(ui::AppState::default());

        assert!(publisher.publish(0, WALL_US).is_some());
        assert_eq!(publisher.next_deadline(), None);
    }

    #[test]
    fn rewording_before_any_state_publishes_nothing() {
        let mut publisher = Publisher::new(Language::En);

        publisher.reword();

        assert_eq!(publisher.publish(0, WALL_US), None);
        assert_eq!(publisher.next_deadline(), None);
    }

    #[test]
    fn a_published_state_carries_the_words_but_not_what_they_were_made_from() {
        let mut publisher = shown(offline_for(0));

        let first = publisher.publish(0, WALL_US).unwrap_or_default();
        let next = publisher
            .publish(MINUTE_US, WALL_US + 60 * MICROS_PER_SECOND)
            .unwrap_or_default();

        let statuses = [&first, &next].map(|state| state.machines[0].status);
        assert_eq!(statuses, [None, None]);
        assert_eq!(
            card_status(Some(next)).as_deref(),
            Some("Turned off a minute ago")
        );
    }

    #[test]
    fn the_words_are_in_the_language_of_the_publisher() {
        let mut publisher = Publisher::new(Language::Ko);
        publisher.show(offline_for(12_000));

        let worded = publisher.publish(0, WALL_US);

        assert_eq!(card_status(worded).as_deref(), Some("3시간 전 꺼짐"));
    }
}
