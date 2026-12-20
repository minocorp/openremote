use openremote_proto::{ui, wire};

use crate::keys;
use crate::person::Visitor;
use crate::words::Words;

type Kind = ui::problem::Problem;

pub(super) fn fill(words: Words, problem: &mut ui::Problem, name: &str) {
    problem.title = problem
        .problem
        .as_ref()
        .map_or_default(|kind| title(words, kind, name));
    if let Some(remedy) = &mut problem.remedy {
        button(words, remedy);
    }
}

pub(super) fn ending(words: Words, cause: &mut ui::EndCause, name: &str) {
    if let Some(remedy) = &mut cause.remedy {
        button(words, remedy);
    }
    cause.title = match &mut cause.cause {
        Some(ui::end_cause::Cause::Problem(problem)) => {
            fill(words, problem, name);
            problem.title.clone()
        }
        Some(ui::end_cause::Cause::Reason(reason)) => wire::EndReason::try_from(*reason)
            .ok()
            .and_then(keys::end_key)
            .map_or_default(|key| {
                words.fill(
                    &format!("{key}.title"),
                    &[("name", name), ("device", &cause.by_device)],
                )
            }),
        None => String::new(),
    };
}

pub(super) fn hidden(words: Words, hidden: &mut ui::HiddenMachine) {
    let kind = Kind::NotAllowed(hidden.hint.clone().unwrap_or_default());
    hidden.title = title(words, &kind, &hidden.name);
    hidden.reason = reason(words, hidden.hint.as_ref());
    if let Some(remedy) = &mut hidden.remedy {
        button(words, remedy);
    }
}

fn button(words: Words, remedy: &mut ui::Remedy) {
    remedy.text = if remedy.label.is_empty() {
        String::new()
    } else {
        words.get(&remedy.label)
    };
}

fn title(words: Words, kind: &Kind, name: &str) -> String {
    let key = format!("{}.title", keys::problem_key(kind));
    match kind {
        Kind::HostBusy(busy) => Visitor {
            person: &busy.user_name,
            device: &busy.device_name,
        }
        .say(words, [&key, "problem.host_busy.device_title"], &[]),
        Kind::NotAllowed(ui::DenyHint {
            hint: Some(ui::deny_hint::Hint::OtherOwner(owner)),
        }) => words.fill(&key, &[("owner", owner)]),
        _ => words.fill(&key, &[("name", name)]),
    }
}

fn reason(words: Words, hint: Option<&ui::DenyHint>) -> String {
    let owner = match hint.and_then(|hint| hint.hint.as_ref()) {
        Some(ui::deny_hint::Hint::OtherOwner(owner)) => owner.as_str(),
        _ => "",
    };
    words.fill(keys::deny_hint_key(hint), &[("owner", owner)])
}
