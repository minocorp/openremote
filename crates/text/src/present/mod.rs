mod card;
mod home;
mod host;
mod inputs;
mod problem;
mod session;

use openremote_proto::{ipc, ui};

use crate::Language;
use crate::guide;
use crate::person::Visitor;
use crate::since::Clock;
use crate::words::Words;

pub fn present(state: &mut ui::AppState, language: Language, now_unix_s: i64) -> Option<i64> {
    let words = Words(language);
    let mut clock = Clock::new(now_unix_s);
    language.code().clone_into(&mut state.language);
    if let Some(problem) = &mut state.problem {
        problem::fill(words, problem, "");
    }
    for machine in &mut state.machines {
        card::fill(words, &mut clock, machine);
    }
    for hidden in &mut state.hidden_machines {
        problem::hidden(words, hidden);
    }
    for session in &mut state.sessions {
        let machine = state
            .machines
            .iter()
            .find(|machine| machine.id == session.machine);
        session::fill(words, session, machine);
    }
    if let Some(setup) = &mut state.setup {
        for item in &mut setup.steps {
            host::setup_item(words, item);
        }
    }
    if let Some(pairing) = &mut state.pairing {
        host::pairing(words, pairing);
    }
    if let Some(guide) = &mut state.guide {
        guide::fill(words, guide);
    }
    state.hosting = state.host.as_ref().map(|host| host::hosting(words, host));
    state.set_home(home::layout(state));
    inputs::clear(state);
    clock.next()
}

pub fn present_notice(notice: &mut ui::Notice, language: Language) {
    let words = Words(language);
    notice.title = notice
        .notice
        .as_ref()
        .map_or_default(|kind| notice_title(words, kind));
    for action in &mut notice.actions {
        action.text = words.get(&action.label);
    }
    inputs::clear_notice(notice);
}

fn notice_title(words: Words, notice: &ui::notice::Notice) -> String {
    match notice {
        ui::notice::Notice::MachineOnline(online) => {
            words.fill("notice.machine_online.title", &[("name", &online.name)])
        }
        ui::notice::Notice::ApprovalRequested(request) => Visitor {
            person: &request.user_name,
            device: &request.device_name,
        }
        .say(
            words,
            [
                "notice.approval_requested.title",
                "notice.approval_requested.device_title",
            ],
            &[("code", &session::grouped(&request.code))],
        ),
        ui::notice::Notice::TransferDone(done) => words.fill(
            "notice.transfer_done.title",
            &[("count", &done.files.to_string())],
        ),
    }
}

pub fn session_activity(language: Language, session: &ipc::CurrentSession) -> String {
    card::busy_text(Words(language), &host::busy_of(session))
}

#[cfg(test)]
mod tests;
