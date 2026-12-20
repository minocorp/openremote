use crate::fingerprint::sha256;
use crate::{ApprovedDevice, ApprovedDevices, Fingerprint};

const CODE_PREFIX: &[u8] = b"openremote-approval";
const CODE_MODULUS: u32 = 1_000_000;
const LIFETIME_US: u64 = 5 * 60 * 1_000_000;

pub fn approval_code(host_node_id: &str, public_key: &[u8]) -> String {
    let [a, b, c, d, ..] = sha256(&[CODE_PREFIX, host_node_id.as_bytes(), public_key]);
    format!("{:06}", u32::from_be_bytes([a, b, c, d]) % CODE_MODULUS)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceRequest {
    pub host_node_id: String,
    pub public_key: Vec<u8>,
    pub device_name: String,
    pub user_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingApproval {
    pub key: Fingerprint,
    pub public_key: Vec<u8>,
    pub device_name: String,
    pub user_name: String,
    pub code: String,
    pub expires_us: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApprovalEvent {
    Requested(DeviceRequest),
    Approve { key: Fingerprint, approved_unix_s: u64 },
    Deny(Fingerprint),
    Remove(Fingerprint),
    Tick,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalOutcome {
    Approved,
    Denied,
    Expired,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApprovalAction {
    Opened(PendingApproval),
    SaveApproved,
    Closed {
        key: Fingerprint,
        outcome: ApprovalOutcome,
    },
    NotFound(Fingerprint),
}

#[derive(Debug, Clone, Default)]
pub struct Approvals {
    approved: ApprovedDevices,
    pending: Vec<PendingApproval>,
}

impl Approvals {
    pub fn new(approved: ApprovedDevices) -> Self {
        Self {
            approved,
            pending: Vec::new(),
        }
    }

    pub fn approved(&self) -> &ApprovedDevices {
        &self.approved
    }

    pub fn pending(&self) -> &[PendingApproval] {
        &self.pending
    }

    pub fn is_approved(&self, public_key: &[u8]) -> bool {
        self.approved.contains(public_key)
    }

    pub fn handle(&mut self, now_us: u64, event: ApprovalEvent, out: &mut Vec<ApprovalAction>) {
        self.expire(now_us, out);
        match event {
            ApprovalEvent::Requested(request) => self.request(now_us, request, out),
            ApprovalEvent::Approve { key, approved_unix_s } => self.approve(key, approved_unix_s, out),
            ApprovalEvent::Deny(key) => self.deny(key, out),
            ApprovalEvent::Remove(key) => self.remove(key, out),
            ApprovalEvent::Tick => {}
        }
    }

    pub fn next_deadline(&self) -> Option<u64> {
        self.pending.iter().map(|pending| pending.expires_us).min()
    }

    fn expire(&mut self, now_us: u64, out: &mut Vec<ApprovalAction>) {
        let (expired, live) = self
            .pending
            .drain(..)
            .partition(|pending| pending.expires_us <= now_us);
        self.pending = live;
        out.extend(
            expired
                .into_iter()
                .map(|pending: PendingApproval| ApprovalAction::Closed {
                    key: pending.key,
                    outcome: ApprovalOutcome::Expired,
                }),
        );
    }

    fn request(&mut self, now_us: u64, request: DeviceRequest, out: &mut Vec<ApprovalAction>) {
        let key = Fingerprint::of(&request.public_key);
        if self.is_approved(&request.public_key) || self.pending.iter().any(|pending| pending.key == key) {
            return;
        }
        let pending = PendingApproval {
            key,
            code: approval_code(&request.host_node_id, &request.public_key),
            public_key: request.public_key,
            device_name: request.device_name,
            user_name: request.user_name,
            expires_us: now_us.saturating_add(LIFETIME_US),
        };
        out.push(ApprovalAction::Opened(pending.clone()));
        self.pending.push(pending);
    }

    fn approve(&mut self, key: Fingerprint, approved_unix_s: u64, out: &mut Vec<ApprovalAction>) {
        let Some(pending) = self.take_pending(key, out) else {
            return;
        };
        self.approved.add(ApprovedDevice {
            public_key: pending.public_key,
            device_name: pending.device_name,
            user_name: pending.user_name,
            approved_unix_s,
        });
        out.push(ApprovalAction::SaveApproved);
        out.push(ApprovalAction::Closed {
            key,
            outcome: ApprovalOutcome::Approved,
        });
    }

    fn deny(&mut self, key: Fingerprint, out: &mut Vec<ApprovalAction>) {
        if self.take_pending(key, out).is_some() {
            out.push(ApprovalAction::Closed {
                key,
                outcome: ApprovalOutcome::Denied,
            });
        }
    }

    fn remove(&mut self, key: Fingerprint, out: &mut Vec<ApprovalAction>) {
        out.push(if self.approved.remove(key) {
            ApprovalAction::SaveApproved
        } else {
            ApprovalAction::NotFound(key)
        });
    }

    fn take_pending(&mut self, key: Fingerprint, out: &mut Vec<ApprovalAction>) -> Option<PendingApproval> {
        let Some(index) = self.pending.iter().position(|pending| pending.key == key) else {
            out.push(ApprovalAction::NotFound(key));
            return None;
        };
        Some(self.pending.remove(index))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOST: &str = "nHOST1CNTRL";
    const START: u64 = 10_000_000;

    fn request(public_key: &[u8]) -> DeviceRequest {
        DeviceRequest {
            host_node_id: HOST.to_owned(),
            public_key: public_key.to_vec(),
            device_name: "iPad".to_owned(),
            user_name: "Alice Example".to_owned(),
        }
    }

    fn run(approvals: &mut Approvals, now_us: u64, event: ApprovalEvent) -> Vec<ApprovalAction> {
        let mut out = Vec::new();
        approvals.handle(now_us, event, &mut out);
        out
    }

    fn requested(public_key: &[u8]) -> Approvals {
        let mut approvals = Approvals::default();
        run(
            &mut approvals,
            START,
            ApprovalEvent::Requested(request(public_key)),
        );
        approvals
    }

    #[test]
    fn the_code_is_the_first_four_hash_bytes_modulo_a_million_as_six_digits() {
        assert_eq!(approval_code("nHOST1CNTRL", b"fake-spki-der"), "587691");
        assert_eq!(approval_code("nPAD17CNTRL", b"fake-spki-der"), "021289");
    }

    #[test]
    fn the_code_depends_on_both_the_host_and_the_key() {
        let code = approval_code(HOST, b"key-a");

        assert_ne!(approval_code("nOTHERCNTRL", b"key-a"), code);
        assert_ne!(approval_code(HOST, b"key-b"), code);
    }

    #[test]
    fn a_request_opens_one_pending_approval_with_its_code_for_five_minutes() {
        let mut approvals = Approvals::default();

        let out = run(
            &mut approvals,
            START,
            ApprovalEvent::Requested(request(b"ipad-key")),
        );

        let expected = PendingApproval {
            key: Fingerprint::of(b"ipad-key"),
            public_key: b"ipad-key".to_vec(),
            device_name: "iPad".to_owned(),
            user_name: "Alice Example".to_owned(),
            code: approval_code(HOST, b"ipad-key"),
            expires_us: START + 300_000_000,
        };
        assert_eq!(out, vec![ApprovalAction::Opened(expected.clone())]);
        assert_eq!(approvals.pending(), &[expected]);
        assert_eq!(approvals.next_deadline(), Some(START + 300_000_000));
    }

    #[test]
    fn a_key_has_at_most_one_pending_request_and_repeating_does_not_extend_it() {
        let mut approvals = requested(b"ipad-key");

        let out = run(
            &mut approvals,
            START + 60_000_000,
            ApprovalEvent::Requested(request(b"ipad-key")),
        );

        assert_eq!(out, []);
        assert_eq!(approvals.pending().len(), 1);
        assert_eq!(approvals.next_deadline(), Some(START + 300_000_000));
    }

    #[test]
    fn different_keys_wait_side_by_side() {
        let mut approvals = requested(b"ipad-key");

        run(
            &mut approvals,
            START + 1,
            ApprovalEvent::Requested(request(b"laptop-key")),
        );

        assert_eq!(approvals.pending().len(), 2);
        assert_eq!(approvals.next_deadline(), Some(START + 300_000_000));
    }

    #[test]
    fn an_already_approved_key_opens_no_request() {
        let mut approvals = requested(b"ipad-key");
        run(
            &mut approvals,
            START,
            ApprovalEvent::Approve {
                key: Fingerprint::of(b"ipad-key"),
                approved_unix_s: 1,
            },
        );

        let out = run(
            &mut approvals,
            START,
            ApprovalEvent::Requested(request(b"ipad-key")),
        );

        assert_eq!(out, []);
        assert_eq!(approvals.pending(), []);
    }

    #[test]
    fn approving_saves_the_device_before_telling_the_viewer() {
        let mut approvals = requested(b"ipad-key");
        let key = Fingerprint::of(b"ipad-key");

        let out = run(
            &mut approvals,
            START + 5,
            ApprovalEvent::Approve {
                key,
                approved_unix_s: 1_797_638_400,
            },
        );

        assert_eq!(
            out,
            vec![
                ApprovalAction::SaveApproved,
                ApprovalAction::Closed {
                    key,
                    outcome: ApprovalOutcome::Approved
                }
            ]
        );
        assert!(approvals.is_approved(b"ipad-key"));
        assert_eq!(approvals.pending(), []);
        assert_eq!(approvals.next_deadline(), None);
        assert_eq!(
            approvals.approved().devices(),
            &[ApprovedDevice {
                public_key: b"ipad-key".to_vec(),
                device_name: "iPad".to_owned(),
                user_name: "Alice Example".to_owned(),
                approved_unix_s: 1_797_638_400,
            }]
        );
    }

    #[test]
    fn denying_closes_the_request_without_approving() {
        let mut approvals = requested(b"ipad-key");
        let key = Fingerprint::of(b"ipad-key");

        let out = run(&mut approvals, START + 5, ApprovalEvent::Deny(key));

        assert_eq!(
            out,
            vec![ApprovalAction::Closed {
                key,
                outcome: ApprovalOutcome::Denied
            }]
        );
        assert!(!approvals.is_approved(b"ipad-key"));
        assert_eq!(approvals.pending(), []);
    }

    #[test]
    fn deciding_an_unknown_request_reports_not_found() {
        let mut approvals = Approvals::default();
        let key = Fingerprint::of(b"ipad-key");

        assert_eq!(
            run(
                &mut approvals,
                START,
                ApprovalEvent::Approve {
                    key,
                    approved_unix_s: 1
                }
            ),
            vec![ApprovalAction::NotFound(key)]
        );
        assert_eq!(
            run(&mut approvals, START, ApprovalEvent::Deny(key)),
            vec![ApprovalAction::NotFound(key)]
        );
    }

    #[test]
    fn a_request_expires_exactly_five_minutes_after_it_opened() {
        let mut approvals = requested(b"ipad-key");
        let key = Fingerprint::of(b"ipad-key");

        assert_eq!(run(&mut approvals, START + 299_999_999, ApprovalEvent::Tick), []);
        assert_eq!(
            run(&mut approvals, START + 300_000_000, ApprovalEvent::Tick),
            vec![ApprovalAction::Closed {
                key,
                outcome: ApprovalOutcome::Expired
            }]
        );
        assert_eq!(approvals.pending(), []);
        assert_eq!(approvals.next_deadline(), None);
    }

    #[test]
    fn expiry_is_applied_before_a_late_decision() {
        let mut approvals = requested(b"ipad-key");
        let key = Fingerprint::of(b"ipad-key");

        let out = run(
            &mut approvals,
            START + 400_000_000,
            ApprovalEvent::Approve {
                key,
                approved_unix_s: 1,
            },
        );

        assert_eq!(
            out,
            vec![
                ApprovalAction::Closed {
                    key,
                    outcome: ApprovalOutcome::Expired
                },
                ApprovalAction::NotFound(key)
            ]
        );
        assert!(!approvals.is_approved(b"ipad-key"));
    }

    #[test]
    fn an_expired_key_may_ask_again_with_a_fresh_deadline() {
        let mut approvals = requested(b"ipad-key");
        let later = START + 300_000_000;

        let out = run(
            &mut approvals,
            later,
            ApprovalEvent::Requested(request(b"ipad-key")),
        );

        assert_eq!(out.len(), 2);
        assert!(matches!(out[1], ApprovalAction::Opened(_)));
        assert_eq!(approvals.next_deadline(), Some(later + 300_000_000));
    }

    #[test]
    fn removing_an_approved_device_saves_the_list() {
        let mut approvals = requested(b"ipad-key");
        let key = Fingerprint::of(b"ipad-key");
        run(
            &mut approvals,
            START,
            ApprovalEvent::Approve {
                key,
                approved_unix_s: 1,
            },
        );

        assert_eq!(
            run(&mut approvals, START, ApprovalEvent::Remove(key)),
            vec![ApprovalAction::SaveApproved]
        );
        assert!(!approvals.is_approved(b"ipad-key"));
        assert_eq!(
            run(&mut approvals, START, ApprovalEvent::Remove(key)),
            vec![ApprovalAction::NotFound(key)]
        );
    }

    #[test]
    fn approvals_start_from_the_stored_list() {
        let mut stored = Approvals::default();
        let key = Fingerprint::of(b"ipad-key");
        run(&mut stored, START, ApprovalEvent::Requested(request(b"ipad-key")));
        run(
            &mut stored,
            START,
            ApprovalEvent::Approve {
                key,
                approved_unix_s: 1,
            },
        );

        let approvals = Approvals::new(stored.approved().clone());

        assert!(approvals.is_approved(b"ipad-key"));
    }
}
