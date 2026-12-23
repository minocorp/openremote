use openremote_proto::{ipc, ui, wire};

use super::{card, problem, session};
use crate::keys;
use crate::person::Visitor;
use crate::words::Words;

pub(super) fn hosting(words: Words, host: &ipc::HostStatus) -> ui::HostingView {
    ui::HostingView {
        readiness: keys::readiness_key(host).map_or_default(|key| words.get(key)),
        activity: host.current.as_ref().map_or_else(
            || words.get("host.idle"),
            |current| card::busy_text(words, &busy_of(current)),
        ),
        approvals: host
            .approval_requests
            .iter()
            .map(|request| ui::HostApproval {
                title: Visitor {
                    person: &request.user_name,
                    device: &request.device_name,
                }
                .say(words, ["approval.request", "approval.request_from_device"], &[]),
                code: Some(session::code(words, &request.code)),
            })
            .collect(),
        indicator: indicator(host).into(),
    }
}

fn indicator(host: &ipc::HostStatus) -> ui::HostIndicator {
    if host.current.is_some() {
        ui::HostIndicator::Connected
    } else {
        ui::HostIndicator::Idle
    }
}

pub(super) fn busy_of(current: &ipc::CurrentSession) -> wire::Busy {
    wire::Busy {
        device_name: current.device_name.clone(),
        user_name: current.user_name.clone(),
        role: current.role,
        device_os: current.device_os,
        ..wire::Busy::default()
    }
}

pub(super) fn setup_item(words: Words, item: &mut ui::SetupItem) {
    let key = keys::setup_step_key(item.step());
    let (title, sentence) = keys::setup_step_fields(item.input_access());
    item.title = words.get(&format!("{key}.{title}"));
    item.sentence = words.get(&format!("{key}.{sentence}"));
    item.button = if item.action.is_some() {
        words.get(&format!("{key}.action"))
    } else {
        String::new()
    };
}

pub(super) fn pairing(words: Words, pairing: &mut ui::Pairing) {
    if let Some(problem) = &mut pairing.problem {
        problem::fill(words, problem, &pairing.name);
    }
    pairing.status = if pairing.checking {
        words.fill("pairing.checking", &[("name", &pairing.name)])
    } else {
        String::new()
    };
}
