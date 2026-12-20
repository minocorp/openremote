use openremote_proto::{ui, wire};

use super::problem;
use crate::keys;
use crate::person::Visitor;
use crate::since::Clock;
use crate::words::Words;

type Kind = ui::problem::Problem;
type Mark = ui::card_face::Mark;
type Face = ui::card_presence::Face;

const BY_PERSON: [&str; 2] = ["card.busy.view", "card.busy.control"];
const BY_MINE: [&str; 2] = ["card.busy.mine_view", "card.busy.mine_control"];
const BY_DEVICE: [&str; 2] = ["card.busy.device_view", "card.busy.device_control"];

pub(super) fn fill(words: Words, clock: &mut Clock, machine: &mut ui::Machine) {
    let name = machine.name.clone();
    if let Some(problem) = &mut machine.problem {
        problem::fill(words, problem, &name);
    }
    if let Some(cause) = machine.ending.as_mut().and_then(|ending| ending.cause.as_mut()) {
        problem::ending(words, cause, &name);
    }
    let mark = mark(machine);
    let status = status(words, clock, machine, mark.as_ref());
    let os = keys::os_key(machine.os()).map_or_default(|key| words.get(key));
    machine.card = Some(ui::CardFace {
        label: words.fill("home.card", &[("name", &name), ("os", &os), ("status", &status)]),
        tooltip: words.fill("home.tooltip", &[("name", &name), ("status", &status)]),
        status,
        mark,
    });
}

pub(super) fn busy_text(words: Words, busy: &wire::Busy) -> String {
    let visitor = Visitor {
        person: &busy.user_name,
        device: &busy.device_name,
    };
    let [view, control] = if visitor.device_names_person() {
        BY_DEVICE
    } else if busy.can_take_over {
        BY_MINE
    } else if visitor.worth_naming() {
        BY_PERSON
    } else {
        BY_DEVICE
    };
    let key = if busy.role() == wire::Role::Control {
        control
    } else {
        view
    };
    words.fill(key, &[("user", visitor.person), ("device", visitor.device)])
}

fn mark(machine: &ui::Machine) -> Option<Mark> {
    let offline = matches!(
        machine.status.and_then(|status| status.status),
        Some(ui::machine_status::Status::Offline(_))
    );
    match machine
        .problem
        .as_ref()
        .and_then(|problem| problem.problem.as_ref())
    {
        _ if offline => Some(Mark::Dimmed(())),
        Some(Kind::HostOffline(_) | Kind::UnattendedRequired(())) => Some(Mark::Dimmed(())),
        Some(Kind::LockedUnviewable(())) => Some(Mark::Locked(())),
        Some(Kind::HostBusy(_)) | None => machine.busy.as_ref().map(|busy| Mark::Presence(presence(busy))),
        Some(_) => Some(Mark::Attention(())),
    }
}

fn presence(busy: &wire::Busy) -> ui::CardPresence {
    let initial = if busy.can_take_over {
        None
    } else {
        initial(person(busy))
    };
    ui::CardPresence {
        face: Some(initial.map_or(Face::Device(busy.device_os), Face::Initial)),
        ring: busy.role() == wire::Role::Control,
    }
}

fn person(busy: &wire::Busy) -> &str {
    if busy.user_name.is_empty() {
        &busy.device_name
    } else {
        &busy.user_name
    }
}

fn initial(person: &str) -> Option<String> {
    person.chars().next().map(|first| first.to_uppercase().collect())
}

fn status(words: Words, clock: &mut Clock, machine: &ui::Machine, mark: Option<&Mark>) -> String {
    match (mark, &machine.busy, &machine.problem) {
        (Some(Mark::Dimmed(())), _, _) => match last_seen(machine) {
            0 => words.get("card.offline_unknown"),
            seen => words.fill("card.offline", &[("ago", &clock.since(words, seen))]),
        },
        (Some(Mark::Locked(())), _, _) => words.get("card.locked"),
        (Some(Mark::Attention(())), _, Some(problem)) => problem.title.clone(),
        (Some(Mark::Presence(_)), Some(busy), _) => busy_text(words, busy),
        _ => online(words, machine),
    }
}

fn last_seen(machine: &ui::Machine) -> i64 {
    if let Some(ui::machine_status::Status::Offline(offline)) =
        machine.status.and_then(|status| status.status)
    {
        return offline.last_seen_unix_s;
    }
    match machine
        .problem
        .as_ref()
        .and_then(|problem| problem.problem.as_ref())
    {
        Some(Kind::HostOffline(offline)) => offline.last_seen_unix_s,
        _ => 0,
    }
}

fn online(words: Words, machine: &ui::Machine) -> String {
    let rtt = match machine.status.and_then(|status| status.status) {
        Some(ui::machine_status::Status::Online(online)) => {
            keys::online_key(online.path()).map(|key| (key, online.rtt_ms))
        }
        _ => None,
    };
    rtt.map_or_else(
        || words.get("machine.status.checking"),
        |(key, rtt_ms)| words.fill(key, &[("rtt", &rtt_ms.to_string())]),
    )
}
