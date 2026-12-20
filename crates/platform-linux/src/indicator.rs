use openremote_media::IndicatorInfo;
use openremote_proto::StateMachine;

pub(crate) const REAPPEAR_AFTER_US: u64 = 1_000_000;
pub(crate) const END_ACTION: &str = "end";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum IndicatorEvent {
    Set(Option<IndicatorInfo>),
    Posted(u32),
    Closed(u32),
    Invoked { id: u32, action: String },
    Timer,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum IndicatorAction {
    Post { replaces: u32, info: IndicatorInfo },
    Withdraw(u32),
    EndRequested,
}

#[derive(Debug, Default)]
pub(crate) struct Indicator {
    info: Option<IndicatorInfo>,
    posted: Option<u32>,
    reappear_at: Option<u64>,
}

impl StateMachine for Indicator {
    type Event = IndicatorEvent;
    type Action = IndicatorAction;

    fn handle(&mut self, now_us: u64, event: IndicatorEvent, out: &mut Vec<IndicatorAction>) {
        match event {
            IndicatorEvent::Set(Some(info)) => self.show(info, out),
            IndicatorEvent::Set(None) => self.hide(out),
            IndicatorEvent::Posted(id) => self.posted(id, out),
            IndicatorEvent::Closed(id) => self.closed(now_us, id),
            IndicatorEvent::Invoked { id, action } => {
                if self.posted == Some(id) && action == END_ACTION {
                    out.push(IndicatorAction::EndRequested);
                }
            }
            IndicatorEvent::Timer => self.reappear(now_us, out),
        }
    }

    fn next_deadline(&self) -> Option<u64> {
        self.reappear_at
    }
}

impl Indicator {
    fn show(&mut self, info: IndicatorInfo, out: &mut Vec<IndicatorAction>) {
        if self.info.as_ref() == Some(&info) {
            return;
        }
        self.info = Some(info.clone());
        self.reappear_at = None;
        out.push(IndicatorAction::Post {
            replaces: self.posted.unwrap_or(0),
            info,
        });
    }

    fn hide(&mut self, out: &mut Vec<IndicatorAction>) {
        self.info = None;
        self.reappear_at = None;
        if let Some(id) = self.posted.take() {
            out.push(IndicatorAction::Withdraw(id));
        }
    }

    fn posted(&mut self, id: u32, out: &mut Vec<IndicatorAction>) {
        if self.info.is_some() {
            self.posted = Some(id);
        } else {
            out.push(IndicatorAction::Withdraw(id));
        }
    }

    fn closed(&mut self, now_us: u64, id: u32) {
        if self.posted != Some(id) {
            return;
        }
        self.posted = None;
        if self.info.is_some() {
            self.reappear_at = Some(now_us + REAPPEAR_AFTER_US);
        }
    }

    fn reappear(&mut self, now_us: u64, out: &mut Vec<IndicatorAction>) {
        if self.reappear_at.is_none_or(|at| at > now_us) {
            return;
        }
        self.reappear_at = None;
        if let Some(info) = self.info.clone() {
            out.push(IndicatorAction::Post { replaces: 0, info });
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use openremote_media::Role;
    use openremote_testkit::{FakeClock, Harness};

    use super::*;

    fn alice() -> IndicatorInfo {
        IndicatorInfo {
            device_name: "Mac mini".to_owned(),
            user_name: "alice@example.com".to_owned(),
            role: Role::Control,
        }
    }

    const NOTHING: Vec<IndicatorAction> = Vec::new();
    const NOTHING_LATER: Vec<(u64, IndicatorAction)> = Vec::new();

    fn harness() -> Harness<Indicator> {
        Harness::new(Indicator::default(), FakeClock::starting_at(0), |_| {
            IndicatorEvent::Timer
        })
    }

    fn shown(harness: &mut Harness<Indicator>, id: u32) {
        harness.feed(IndicatorEvent::Set(Some(alice())));
        harness.feed(IndicatorEvent::Posted(id));
    }

    #[test]
    fn showing_posts_a_new_notification() {
        let mut harness = harness();
        assert_eq!(
            harness.feed(IndicatorEvent::Set(Some(alice()))),
            vec![IndicatorAction::Post {
                replaces: 0,
                info: alice()
            }]
        );
    }

    #[test]
    fn showing_the_same_session_again_posts_nothing() {
        let mut harness = harness();
        shown(&mut harness, 7);
        assert_eq!(harness.feed(IndicatorEvent::Set(Some(alice()))), NOTHING);
    }

    #[test]
    fn a_changed_session_replaces_the_posted_notification() {
        let mut harness = harness();
        shown(&mut harness, 7);
        let viewing = IndicatorInfo {
            role: Role::View,
            ..alice()
        };
        assert_eq!(
            harness.feed(IndicatorEvent::Set(Some(viewing.clone()))),
            vec![IndicatorAction::Post {
                replaces: 7,
                info: viewing
            }]
        );
    }

    #[test]
    fn a_dismissed_notification_reappears_while_the_session_lasts() {
        let mut harness = harness();
        shown(&mut harness, 7);
        assert_eq!(harness.feed(IndicatorEvent::Closed(7)), NOTHING);
        assert_eq!(harness.machine().next_deadline(), Some(REAPPEAR_AFTER_US));
        assert_eq!(
            harness.advance(Duration::from_secs(1)),
            vec![(
                REAPPEAR_AFTER_US,
                IndicatorAction::Post {
                    replaces: 0,
                    info: alice()
                }
            )]
        );
        assert_eq!(harness.machine().next_deadline(), None);
    }

    #[test]
    fn hiding_withdraws_the_notification_and_cancels_a_pending_reappearance() {
        let mut harness = harness();
        shown(&mut harness, 7);
        assert_eq!(
            harness.feed(IndicatorEvent::Set(None)),
            vec![IndicatorAction::Withdraw(7)]
        );
        assert_eq!(harness.feed(IndicatorEvent::Closed(7)), NOTHING);
        assert_eq!(harness.advance(Duration::from_secs(5)), NOTHING_LATER);

        shown(&mut harness, 8);
        harness.feed(IndicatorEvent::Closed(8));
        assert_eq!(harness.feed(IndicatorEvent::Set(None)), NOTHING);
        assert_eq!(harness.advance(Duration::from_secs(5)), NOTHING_LATER);
    }

    #[test]
    fn a_notification_posted_after_hiding_is_withdrawn_at_once() {
        let mut harness = harness();
        harness.feed(IndicatorEvent::Set(Some(alice())));
        harness.feed(IndicatorEvent::Set(None));
        assert_eq!(
            harness.feed(IndicatorEvent::Posted(9)),
            vec![IndicatorAction::Withdraw(9)]
        );
    }

    #[test]
    fn closing_someone_elses_notification_changes_nothing() {
        let mut harness = harness();
        shown(&mut harness, 7);
        assert_eq!(harness.feed(IndicatorEvent::Closed(3)), NOTHING);
        assert_eq!(harness.machine().next_deadline(), None);
    }

    #[test]
    fn only_the_end_action_on_our_notification_asks_to_end() {
        let mut harness = harness();
        shown(&mut harness, 7);
        let invoked = |id, action: &str| IndicatorEvent::Invoked {
            id,
            action: action.to_owned(),
        };
        assert_eq!(harness.feed(invoked(7, "default")), NOTHING);
        assert_eq!(harness.feed(invoked(3, END_ACTION)), NOTHING);
        assert_eq!(
            harness.feed(invoked(7, END_ACTION)),
            vec![IndicatorAction::EndRequested]
        );
    }
}
