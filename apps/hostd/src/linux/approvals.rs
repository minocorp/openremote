use std::collections::BTreeMap;

use openremote_proto::{StateMachine, ipc::ApprovalRequest};

type Key = (Vec<u8>, String);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ApprovalEvent {
    Requests(Vec<ApprovalRequest>),
    AppOpen(bool),
    Posted { request: ApprovalRequest, id: u32 },
    Closed(u32),
    Invoked(u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ApprovalAction {
    Post(ApprovalRequest),
    Withdraw(u32),
    OpenApp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown {
    Posting,
    Posted(u32),
    Dismissed,
}

#[derive(Debug, Default)]
pub(super) struct Approvals {
    app_open: bool,
    requests: Vec<ApprovalRequest>,
    shown: BTreeMap<Key, Shown>,
}

impl StateMachine for Approvals {
    type Event = ApprovalEvent;
    type Action = ApprovalAction;

    fn handle(&mut self, _now_us: u64, event: ApprovalEvent, out: &mut Vec<ApprovalAction>) {
        match event {
            ApprovalEvent::Requests(requests) => {
                self.requests = requests;
                self.withdraw_answered(out);
                self.post_new(out);
            }
            ApprovalEvent::AppOpen(open) => {
                self.app_open = open;
                if open {
                    out.extend(
                        self.shown
                            .values()
                            .filter_map(|shown| posted(*shown))
                            .map(ApprovalAction::Withdraw),
                    );
                    self.shown.clear();
                } else {
                    self.post_new(out);
                }
            }
            ApprovalEvent::Posted { request, id } => match self.shown.get_mut(&key(&request)) {
                Some(shown @ Shown::Posting) => *shown = Shown::Posted(id),
                _ => out.push(ApprovalAction::Withdraw(id)),
            },
            ApprovalEvent::Closed(id) => {
                if let Some(shown) = self.shown.values_mut().find(|shown| posted(**shown) == Some(id)) {
                    *shown = Shown::Dismissed;
                }
            }
            ApprovalEvent::Invoked(id) => {
                if self.shown.values().any(|shown| posted(*shown) == Some(id)) {
                    out.push(ApprovalAction::OpenApp);
                }
            }
        }
    }

    fn next_deadline(&self) -> Option<u64> {
        None
    }
}

impl Approvals {
    fn withdraw_answered(&mut self, out: &mut Vec<ApprovalAction>) {
        let waiting: Vec<Key> = self.requests.iter().map(key).collect();
        self.shown.retain(|key, shown| {
            let keep = waiting.contains(key);
            if !keep && let Some(id) = posted(*shown) {
                out.push(ApprovalAction::Withdraw(id));
            }
            keep
        });
    }

    fn post_new(&mut self, out: &mut Vec<ApprovalAction>) {
        if self.app_open {
            return;
        }
        for request in &self.requests {
            if let std::collections::btree_map::Entry::Vacant(entry) = self.shown.entry(key(request)) {
                entry.insert(Shown::Posting);
                out.push(ApprovalAction::Post(request.clone()));
            }
        }
    }
}

fn key(request: &ApprovalRequest) -> Key {
    (request.key_sha256.to_vec(), request.code.clone())
}

fn posted(shown: Shown) -> Option<u32> {
    match shown {
        Shown::Posted(id) => Some(id),
        Shown::Posting | Shown::Dismissed => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(device: &str, code: &str) -> ApprovalRequest {
        ApprovalRequest {
            key_sha256: device.as_bytes().to_vec().into(),
            device_name: device.to_owned(),
            user_name: "alice@example.com".to_owned(),
            code: code.to_owned(),
            ..ApprovalRequest::default()
        }
    }

    fn feed(machine: &mut Approvals, event: ApprovalEvent) -> Vec<ApprovalAction> {
        let mut out = Vec::new();
        machine.handle(0, event, &mut out);
        out
    }

    fn posted_as(machine: &mut Approvals, request: &ApprovalRequest, id: u32) {
        let out = feed(
            machine,
            ApprovalEvent::Posted {
                request: request.clone(),
                id,
            },
        );
        assert!(out.is_empty(), "{out:?}");
    }

    #[test]
    fn a_new_request_is_posted_once_while_the_app_is_closed() {
        let mut machine = Approvals::default();
        let ipad = request("iPad", "482913");
        assert_eq!(
            feed(&mut machine, ApprovalEvent::Requests(vec![ipad.clone()])),
            vec![ApprovalAction::Post(ipad.clone())]
        );
        assert_eq!(
            feed(&mut machine, ApprovalEvent::Requests(vec![ipad.clone()])),
            vec![]
        );
        posted_as(&mut machine, &ipad, 7);
        assert_eq!(feed(&mut machine, ApprovalEvent::Requests(vec![ipad])), vec![]);
    }

    #[test]
    fn nothing_is_posted_while_the_app_is_open_because_the_app_shows_its_own() {
        let mut machine = Approvals::default();
        assert_eq!(feed(&mut machine, ApprovalEvent::AppOpen(true)), vec![]);
        assert_eq!(
            feed(
                &mut machine,
                ApprovalEvent::Requests(vec![request("iPad", "482913")])
            ),
            vec![]
        );
    }

    #[test]
    fn an_answered_or_expired_request_is_withdrawn() {
        let mut machine = Approvals::default();
        let ipad = request("iPad", "482913");
        feed(&mut machine, ApprovalEvent::Requests(vec![ipad.clone()]));
        posted_as(&mut machine, &ipad, 7);
        assert_eq!(
            feed(&mut machine, ApprovalEvent::Requests(vec![])),
            vec![ApprovalAction::Withdraw(7)]
        );
    }

    #[test]
    fn a_request_answered_before_its_notification_appeared_is_withdrawn_when_it_does() {
        let mut machine = Approvals::default();
        let ipad = request("iPad", "482913");
        feed(&mut machine, ApprovalEvent::Requests(vec![ipad.clone()]));
        assert_eq!(feed(&mut machine, ApprovalEvent::Requests(vec![])), vec![]);
        assert_eq!(
            feed(&mut machine, ApprovalEvent::Posted { request: ipad, id: 9 }),
            vec![ApprovalAction::Withdraw(9)]
        );
    }

    #[test]
    fn opening_the_app_withdraws_every_notification() {
        let mut machine = Approvals::default();
        let ipad = request("iPad", "482913");
        let phone = request("iPhone", "105377");
        feed(
            &mut machine,
            ApprovalEvent::Requests(vec![ipad.clone(), phone.clone()]),
        );
        posted_as(&mut machine, &ipad, 3);
        posted_as(&mut machine, &phone, 4);
        let mut withdrawn = feed(&mut machine, ApprovalEvent::AppOpen(true));
        withdrawn.sort_by_key(|action| match action {
            ApprovalAction::Withdraw(id) => *id,
            ApprovalAction::Post(_) | ApprovalAction::OpenApp => 0,
        });
        assert_eq!(
            withdrawn,
            vec![ApprovalAction::Withdraw(3), ApprovalAction::Withdraw(4)]
        );
    }

    #[test]
    fn requests_still_waiting_when_the_app_closes_are_posted_again() {
        let mut machine = Approvals::default();
        let ipad = request("iPad", "482913");
        feed(&mut machine, ApprovalEvent::AppOpen(true));
        feed(&mut machine, ApprovalEvent::Requests(vec![ipad.clone()]));
        assert_eq!(
            feed(&mut machine, ApprovalEvent::AppOpen(false)),
            vec![ApprovalAction::Post(ipad)]
        );
    }

    #[test]
    fn a_dismissed_notification_stays_dismissed_until_the_device_asks_again() {
        let mut machine = Approvals::default();
        let ipad = request("iPad", "482913");
        feed(&mut machine, ApprovalEvent::Requests(vec![ipad.clone()]));
        posted_as(&mut machine, &ipad, 5);
        assert_eq!(feed(&mut machine, ApprovalEvent::Closed(5)), vec![]);
        assert_eq!(feed(&mut machine, ApprovalEvent::Requests(vec![ipad])), vec![]);
        let again = request("iPad", "771204");
        assert_eq!(
            feed(&mut machine, ApprovalEvent::Requests(vec![again.clone()])),
            vec![ApprovalAction::Post(again)]
        );
    }

    #[test]
    fn clicking_one_of_ours_opens_the_app_and_other_clicks_are_ignored() {
        let mut machine = Approvals::default();
        let ipad = request("iPad", "482913");
        feed(&mut machine, ApprovalEvent::Requests(vec![ipad.clone()]));
        posted_as(&mut machine, &ipad, 5);
        assert_eq!(
            feed(&mut machine, ApprovalEvent::Invoked(5)),
            vec![ApprovalAction::OpenApp]
        );
        assert_eq!(feed(&mut machine, ApprovalEvent::Invoked(6)), vec![]);
    }

    #[test]
    fn approvals_never_need_a_timer() {
        assert_eq!(Approvals::default().next_deadline(), None);
    }
}
