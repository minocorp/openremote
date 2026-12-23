mod cards;
mod discovery;
mod host;
mod intents;
mod pairing;
mod sessions;

use std::path::Path;
use std::sync::Arc;

use openremote_media::CodecCaps;
use openremote_proto::{ui, wire};
use openremote_store::testing::DirPaths;
use openremote_tailnet::PeerStatus;
use openremote_testkit::{FakeClock, Harness};
use openremote_viewer::{Command, HostRecord, KnownHosts, ProbeOutcome, Update, WatchUpdate};

use super::{Action, App, Env, Event, Stored};
use crate::Language;
use crate::fixtures::{status, welcome};
use crate::platform::Device;
use crate::remedy::intent;

type Run = Harness<App>;

const MINI: &str = "node-mini";

fn env(local_api: bool, host: bool) -> Env {
    Env {
        device: Device {
            name: "MacBook Air".to_owned(),
            os: wire::Os::Macos,
            app_version: "1.0.0".to_owned(),
            decode_caps: CodecCaps::default(),
            screen: wire::Screen::default(),
        },
        language: Language::En,
        paths: Arc::new(DirPaths::new(Path::new("/data"))),
        local_api,
        host,
        surveys: false,
    }
}

fn started(env: Env, stored: Stored) -> (Run, Vec<Action>) {
    let mut run = Harness::new(App::new(env, stored), FakeClock::default(), |_| Event::Timer);
    let actions = run.feed(Event::Start { failure: None });
    (run, actions)
}

fn viewer(stored: Stored) -> Run {
    started(env(true, false), stored).0
}

fn send(run: &mut Run, value: ui::intent::Intent) -> Vec<Action> {
    run.feed(Event::Intent(intent(value)))
}

fn show_home(run: &mut Run, home_visible: bool, app_active: bool) -> Vec<Action> {
    send(
        run,
        ui::intent::Intent::Visibility(ui::Visibility {
            home_visible,
            app_active,
        }),
    )
}

fn tailnet(run: &mut Run, peers: Vec<PeerStatus>) -> Vec<Action> {
    run.feed(Event::Tailnet(Box::new(Ok(status(peers)))))
}

fn settle(mut run: Run, peers: Vec<PeerStatus>, app_active: bool) -> (Run, Vec<Action>) {
    let mut actions = show_home(&mut run, true, app_active);
    actions.extend(tailnet(&mut run, peers.clone()));
    actions.extend(tailnet(&mut run, peers));
    (run, actions)
}

fn home(peers: Vec<PeerStatus>, stored: Stored) -> (Run, Vec<Action>) {
    settle(viewer(stored), peers, false)
}

fn known(records: &[(&str, &str)]) -> Stored {
    let mut hosts = KnownHosts::default();
    for (id, name) in records {
        let mut record = HostRecord::new(id);
        record.name = (*name).to_owned();
        record.os = wire::Os::Macos.into();
        hosts.remember(record);
    }
    Stored {
        hosts,
        ..Stored::default()
    }
}

fn found(run: &mut Run, node: &str, name: &str) -> Vec<Action> {
    run.feed(Event::Probed {
        node: node.to_owned(),
        outcome: ProbeOutcome::Found {
            welcome: Box::new(welcome(name)),
            directory: None,
            fingerprint: None,
        },
    })
}

fn probed(run: &mut Run, node: &str, outcome: ProbeOutcome) -> Vec<Action> {
    run.feed(Event::Probed {
        node: node.to_owned(),
        outcome,
    })
}

fn watch(run: &mut Run, node: &str, watch: u64, update: WatchUpdate) -> Vec<Action> {
    run.feed(Event::Watch {
        node: node.to_owned(),
        watch,
        update,
    })
}

fn greet(run: &mut Run, actions: &[Action]) {
    for (node, id) in watches(actions) {
        let name = run.machine().name_of(&node, None);
        watch(run, &node, id, WatchUpdate::Welcome(Box::new(welcome(&name))));
    }
}

fn session(run: &mut Run, id: u64, update: Update) -> Vec<Action> {
    run.feed(Event::Session { id, update })
}

fn connect(run: &mut Run, node: &str) -> u64 {
    started_session(&send(run, ui::intent::Intent::Connect(node.to_owned()))).unwrap()
}

fn started_session(actions: &[Action]) -> Option<u64> {
    actions.iter().find_map(|action| match action {
        Action::Command {
            id,
            command: Command::Start { .. },
        } => Some(*id),
        _ => None,
    })
}

fn state(run: &Run) -> ui::AppState {
    run.machine().snapshot()
}

fn shown(run: &Run) -> ui::AppState {
    let mut state = state(run);
    openremote_text::present(&mut state, Language::En, 0);
    state
}

fn card(run: &Run, id: &str) -> ui::Machine {
    state(run)
        .machines
        .into_iter()
        .find(|machine| machine.id == id)
        .unwrap()
}

fn card_status(run: &Run, id: &str) -> ui::machine_status::Status {
    card(run, id).status.and_then(|status| status.status).unwrap()
}

fn problem_of(problem: Option<&ui::Problem>) -> Option<ui::problem::Problem> {
    problem.and_then(|problem| problem.problem.clone())
}

fn remedy_of(problem: Option<&ui::Problem>) -> Option<ui::remedy::Action> {
    problem
        .and_then(|problem| problem.remedy.as_ref())
        .and_then(|remedy| remedy.action.clone())
}

fn sends(value: ui::intent::Intent) -> ui::remedy::Action {
    ui::remedy::Action::Send(intent(value))
}

fn view(run: &Run, id: u64) -> Option<ui::SessionView> {
    state(run).sessions.into_iter().find(|session| session.id == id)
}

fn phase(run: &Run, id: u64) -> Option<ui::session_phase::Phase> {
    view(run, id)
        .and_then(|session| session.phase)
        .and_then(|phase| phase.phase)
}

fn probes(actions: &[Action]) -> Vec<String> {
    actions
        .iter()
        .filter_map(|action| match action {
            Action::Probe { node, .. } => Some(node.clone()),
            _ => None,
        })
        .collect()
}

fn watches(actions: &[Action]) -> Vec<(String, u64)> {
    actions
        .iter()
        .filter_map(|action| match action {
            Action::Watch { node, watch, .. } => Some((node.clone(), *watch)),
            _ => None,
        })
        .collect()
}

fn opened(actions: &[Action]) -> Vec<u64> {
    actions
        .iter()
        .filter_map(|action| match action {
            Action::OpenSession { id, .. } => Some(*id),
            _ => None,
        })
        .collect()
}

fn commands(actions: &[Action]) -> Vec<(u64, Command)> {
    actions
        .iter()
        .filter_map(|action| match action {
            Action::Command { id, command } => Some((*id, command.clone())),
            _ => None,
        })
        .collect()
}

fn emitted(actions: &[Action]) -> Vec<ui::AppState> {
    actions
        .iter()
        .filter_map(|action| match action {
            Action::Emit(state) => Some((**state).clone()),
            _ => None,
        })
        .collect()
}

fn notices(actions: &[Action]) -> Vec<ui::Notice> {
    actions
        .iter()
        .filter_map(|action| match action {
            Action::Notify(notice) => Some((**notice).clone()),
            _ => None,
        })
        .collect()
}

fn announced(kind: ui::notice::Notice) -> ui::Notice {
    let mut notice = crate::notice::notice(kind);
    openremote_text::present_notice(&mut notice, Language::En);
    notice
}

fn timed(actions: Vec<(u64, Action)>) -> Vec<Action> {
    actions.into_iter().map(|(_, action)| action).collect()
}
