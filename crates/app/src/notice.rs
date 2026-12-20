use std::fmt::Write;

use openremote_proto::ui;

use crate::remedy::intent;

const ID_LIMIT: usize = 64;
const KEY_BYTES_IN_ID: usize = 16;

pub(crate) fn notice(kind: ui::notice::Notice) -> ui::Notice {
    let (id, urgent, actions) = match &kind {
        ui::notice::Notice::MachineOnline(online) => {
            (format!("online-{}", online.machine), false, Vec::new())
        }
        ui::notice::Notice::ApprovalRequested(request) => (
            format!("approval-{}", hex(&request.key_sha256)),
            true,
            [("approval.approve", true), ("approval.deny", false)]
                .map(|(label, approve)| decide(label, &request.key_sha256, approve))
                .into(),
        ),
        ui::notice::Notice::TransferDone(done) => (format!("transfer-{}", done.session), false, Vec::new()),
    };
    ui::Notice {
        notice: Some(kind),
        id: id.chars().take(ID_LIMIT).collect(),
        urgent,
        actions,
        ..ui::Notice::default()
    }
}

fn decide(label: &str, key: &[u8], approve: bool) -> ui::NoticeAction {
    ui::NoticeAction {
        label: label.to_owned(),
        send: Some(intent(ui::intent::Intent::DecideApproval(ui::DecideApproval {
            key_sha256: key.to_vec().into(),
            approve,
        }))),
        ..ui::NoticeAction::default()
    }
}

fn hex(key: &[u8]) -> String {
    key.iter()
        .take(KEY_BYTES_IN_ID)
        .fold(String::new(), |mut text, byte| {
            let _ = write!(text, "{byte:02x}");
            text
        })
}

#[cfg(test)]
mod tests {
    use openremote_proto::ipc;

    use super::*;

    fn approval(key: Vec<u8>) -> ui::notice::Notice {
        ui::notice::Notice::ApprovalRequested(ipc::ApprovalRequest {
            key_sha256: key.into(),
            device_name: "iPad".to_owned(),
            user_name: "alice".to_owned(),
            code: "482913".to_owned(),
            ..ipc::ApprovalRequest::default()
        })
    }

    fn online(machine: &str) -> ui::notice::Notice {
        ui::notice::Notice::MachineOnline(ui::notice::MachineOnline {
            machine: machine.to_owned(),
            name: "Mac mini".to_owned(),
        })
    }

    #[test]
    fn each_notice_names_what_it_is_about_so_a_newer_one_replaces_it() {
        let table = [
            (online("nMacMiniCNTRL"), "online-nMacMiniCNTRL"),
            (
                ui::notice::Notice::TransferDone(ui::notice::TransferDone { session: 7, files: 3 }),
                "transfer-7",
            ),
            (
                approval(vec![0xab; 32]),
                "approval-abababababababababababababababab",
            ),
        ];
        for (kind, id) in table {
            assert_eq!(notice(kind).id, id);
        }
    }

    #[test]
    fn a_notice_id_never_grows_past_what_every_notification_center_accepts() {
        let long = "n".repeat(200);
        for kind in [online(&long), approval(vec![0xff; 64])] {
            assert!(notice(kind).id.chars().count() <= ID_LIMIT);
        }
    }

    #[test]
    fn only_an_approval_request_is_urgent_and_carries_buttons_that_decide_it() {
        let key = vec![7; 32];
        let asked = notice(approval(key.clone()));
        assert!(asked.urgent);
        let buttons: Vec<(&str, Option<&ui::Intent>)> = asked
            .actions
            .iter()
            .map(|action| (action.label.as_str(), action.send.as_ref()))
            .collect();
        let decision = |approve| {
            intent(ui::intent::Intent::DecideApproval(ui::DecideApproval {
                key_sha256: key.clone().into(),
                approve,
            }))
        };
        assert_eq!(
            buttons,
            [
                ("approval.approve", Some(&decision(true))),
                ("approval.deny", Some(&decision(false))),
            ]
        );
        for quiet in [
            online("nMacMiniCNTRL"),
            ui::notice::Notice::TransferDone(ui::notice::TransferDone { session: 7, files: 3 }),
        ] {
            let shown = notice(quiet);
            assert!(!shown.urgent && shown.actions.is_empty());
        }
    }
}
