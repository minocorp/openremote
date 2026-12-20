use std::net::SocketAddr;
use std::time::Duration;

use openremote_auth::Fingerprint;
use openremote_viewer::{Phase, ProbeOutcome, Problem, WatchUpdate};

use super::*;
use crate::app::{DISCOVERY_CACHE_US, MAX_PROBES};

const KEY: &str = "47DEQpj8HBSa-_TImW-5JCeuQeRkm5NMpJWZG3hSuFU";
const STUDIO: &str = "node-studio";
const PC: &str = "node-pc";

fn key() -> Fingerprint {
    KEY.parse().unwrap()
}

fn other_key() -> Fingerprint {
    Fingerprint([9; 32])
}

fn code() -> String {
    format!("openremote://pair?n=Mac%20mini&id={MINI}&a=100.64.0.2&k={KEY}")
}

fn at(address: &str) -> SocketAddr {
    SocketAddr::new(address.parse().unwrap(), 41_900)
}

fn phone() -> Env {
    let mut env = env(false, false);
    env.device.os = wire::Os::Ios;
    env
}

fn ios(stored: Stored) -> (Run, Vec<Action>) {
    let (mut run, mut actions) = started(phone(), stored);
    actions.extend(show_home(&mut run, true, true));
    (run, actions)
}

fn remembered(records: &[(&str, &str, &str)]) -> Stored {
    let mut stored = known(
        &records
            .iter()
            .map(|&(id, name, _)| (id, name))
            .collect::<Vec<_>>(),
    );
    for &(id, _, address) in records {
        let record = stored.hosts.hosts.get_mut(id).unwrap();
        record.address = Some(address.parse().unwrap());
        record.pin = Some(other_key());
    }
    stored
}

fn hello(node: &str, name: &str) -> Box<wire::Welcome> {
    Box::new(wire::Welcome {
        stable_node_id: node.to_owned(),
        ..welcome(name)
    })
}

fn answer(
    node: &str,
    name: &str,
    fingerprint: Fingerprint,
    directory: impl Into<Option<wire::Directory>>,
) -> ProbeOutcome {
    ProbeOutcome::Found {
        welcome: hello(node, name),
        directory: directory.into(),
        fingerprint: Some(fingerprint),
    }
}

fn entry(node: &str, os: wire::Os, address: &str, online: bool) -> wire::DirectoryEntry {
    wire::DirectoryEntry {
        stable_node_id: node.to_owned(),
        name: format!("{node} name"),
        os: os.into(),
        addresses: vec![address.to_owned()],
        online,
    }
}

fn listing(entries: Vec<wire::DirectoryEntry>) -> wire::Directory {
    wire::Directory { entries }
}

fn pair_probes(actions: &[Action]) -> Vec<(u64, SocketAddr, Option<Fingerprint>)> {
    actions
        .iter()
        .filter_map(|action| match action {
            Action::PairProbe {
                attempt,
                address,
                pin,
            } => Some((*attempt, *address, *pin)),
            _ => None,
        })
        .collect()
}

fn resolves(actions: &[Action]) -> Vec<(u64, String)> {
    actions
        .iter()
        .filter_map(|action| match action {
            Action::Resolve { attempt, name } => Some((*attempt, name.clone())),
            _ => None,
        })
        .collect()
}

fn directory_asks(actions: &[Action]) -> Vec<(String, SocketAddr)> {
    actions
        .iter()
        .filter_map(|action| match action {
            Action::Probe {
                node,
                address,
                directory: true,
                ..
            } => Some((node.clone(), *address)),
            _ => None,
        })
        .collect()
}

fn directory_requests(actions: &[Action]) -> Vec<String> {
    actions
        .iter()
        .filter_map(|action| match action {
            Action::RequestDirectory { node } => Some(node.clone()),
            _ => None,
        })
        .collect()
}

fn saved(actions: &[Action]) -> Option<KnownHosts> {
    actions.iter().rev().find_map(|action| match action {
        Action::SaveHosts(hosts) => Some((**hosts).clone()),
        _ => None,
    })
}

fn pairing(run: &Run) -> ui::Pairing {
    state(run).pairing.unwrap()
}

fn pairing_problem(run: &Run) -> Option<ui::problem::Problem> {
    problem_of(pairing(run).problem.as_ref())
}

fn pairing_remedy(run: &Run) -> Option<ui::remedy::Action> {
    remedy_of(pairing(run).problem.as_ref())
}

fn pair(run: &mut Run, text: &str) -> (u64, Vec<Action>) {
    let actions = send(run, ui::intent::Intent::Pair(text.to_owned()));
    let attempt = pair_probes(&actions).first().map_or(0, |probe| probe.0);
    (attempt, actions)
}

fn pair_probed(run: &mut Run, attempt: u64, outcome: ProbeOutcome) -> Vec<Action> {
    run.feed(Event::PairProbed { attempt, outcome })
}

fn add_by_name(run: &mut Run, name: &str) -> Option<u64> {
    let actions = send(run, ui::intent::Intent::AddMachineByName(name.to_owned()));
    resolves(&actions).first().map(|resolve| resolve.0)
}

fn resolved(run: &mut Run, attempt: u64, addresses: &[&str]) -> Vec<Action> {
    run.feed(Event::Resolved {
        attempt,
        addresses: addresses.iter().map(|address| address.parse().unwrap()).collect(),
    })
}

fn paired(stored: Stored) -> (Run, Vec<Action>) {
    let (mut run, _) = ios(stored);
    let (attempt, _) = pair(&mut run, &code());
    let actions = pair_probed(&mut run, attempt, answer(MINI, "Mac mini", key(), None));
    (run, actions)
}

#[test]
fn a_phone_without_a_local_api_shows_an_empty_pairing_screen_and_a_computer_never_does() {
    let (run, _) = ios(Stored::default());
    assert_eq!(state(&run).pairing, Some(ui::Pairing::default()));
    assert_eq!(state(&viewer(Stored::default())).pairing, None);
}

#[test]
fn a_phone_shows_the_pairing_home_until_it_remembers_a_computer() {
    let (run, _) = ios(Stored::default());
    assert_eq!(shown(&run).home(), ui::HomeLayout::Pairing);
    let (run, _) = paired(Stored::default());
    assert_eq!(shown(&run).home(), ui::HomeLayout::Grid);
}

#[test]
fn a_computer_with_a_local_api_ignores_pairing_intents() {
    let mut run = viewer(Stored::default());
    assert_eq!(pair_probes(&pair(&mut run, &code()).1), Vec::new());
    assert_eq!(add_by_name(&mut run, "mac-mini"), None);
    assert_eq!(state(&run).pairing, None);
}

#[test]
fn a_scanned_code_probes_its_address_with_its_key_and_shows_that_it_is_checking() {
    let (mut run, _) = ios(Stored::default());
    let (attempt, actions) = pair(&mut run, &code());
    assert_eq!(pair_probes(&actions), [(attempt, at("100.64.0.2"), Some(key()))]);
    assert_eq!(
        pairing(&run),
        ui::Pairing {
            name: "Mac mini".to_owned(),
            checking: true,
            problem: None,
            ..ui::Pairing::default()
        }
    );
}

#[test]
fn a_code_that_does_not_parse_is_refused_without_touching_the_network() {
    let (mut run, _) = ios(Stored::default());
    let (_, actions) = pair(&mut run, "https://example.com/pair?n=Mac");
    assert_eq!(pair_probes(&actions), Vec::new());
    assert_eq!(
        pairing_problem(&run),
        Some(ui::problem::Problem::PairingCodeInvalid(()))
    );
    assert_eq!(pairing_remedy(&run), Some(ui::remedy::Action::Close(())));
    assert!(!pairing(&run).checking);
}

#[test]
fn a_computer_that_answers_its_code_is_remembered_with_its_address_and_the_code_key_and_watched() {
    let (run, actions) = paired(Stored::default());
    let hosts = saved(&actions).unwrap();
    let record = &hosts.hosts[MINI];
    assert_eq!(record.name, "Mac mini");
    assert_eq!(record.pin, Some(key()));
    assert_eq!(record.address, Some("100.64.0.2".parse().unwrap()));
    assert_eq!(pairing(&run), ui::Pairing::default());
    assert!(actions.contains(&Action::Watch {
        node: MINI.to_owned(),
        watch: 2,
        address: at("100.64.0.2"),
        pin: Some(key()),
    }));
    assert!(matches!(
        card_status(&run, MINI),
        ui::machine_status::Status::Online(_)
    ));
}

#[test]
fn a_scanned_code_replaces_a_key_pinned_before() {
    let (_, actions) = paired(remembered(&[(MINI, "Mac mini", "100.64.0.9")]));
    let record = saved(&actions).unwrap().hosts[MINI].clone();
    assert_eq!(record.pin, Some(key()));
    assert_eq!(record.address, Some("100.64.0.2".parse().unwrap()));
}

#[test]
fn a_code_whose_computer_does_not_answer_offers_to_try_the_same_code_again() {
    let (mut run, _) = ios(Stored::default());
    let (attempt, _) = pair(&mut run, &code());
    pair_probed(&mut run, attempt, ProbeOutcome::Unreachable);
    assert_eq!(
        pairing_problem(&run),
        Some(ui::problem::Problem::HostUnreachable(()))
    );
    assert_eq!(pairing(&run).name, "Mac mini");
    assert_eq!(
        pairing_remedy(&run),
        Some(sends(ui::intent::Intent::Pair(code())))
    );
    let (again, actions) = pair(&mut run, &code());
    assert_eq!(pair_probes(&actions), [(again, at("100.64.0.2"), Some(key()))]);
    assert!(again > attempt);
}

#[test]
fn a_computer_whose_key_or_node_id_differs_from_the_code_is_not_added() {
    let outcomes = [
        ProbeOutcome::Rejected(Problem::HostKeyChanged),
        answer("node-impostor", "Mac mini", key(), None),
    ];
    for outcome in outcomes {
        let (mut run, _) = ios(Stored::default());
        let (attempt, _) = pair(&mut run, &code());
        let actions = pair_probed(&mut run, attempt, outcome);
        assert_eq!(saved(&actions), None);
        assert_eq!(
            pairing_problem(&run),
            Some(ui::problem::Problem::PairingKeyMismatch(()))
        );
        assert_eq!(pairing_remedy(&run), Some(ui::remedy::Action::Close(())));
        assert_eq!(state(&run).machines, Vec::new());
    }
}

#[test]
fn a_computer_that_refuses_the_phone_shows_why() {
    let (mut run, _) = ios(Stored::default());
    let (attempt, _) = pair(&mut run, &code());
    pair_probed(&mut run, attempt, ProbeOutcome::Rejected(Problem::HostDisabled));
    assert_eq!(
        pairing_problem(&run),
        Some(ui::problem::Problem::HostDisabled(()))
    );
}

#[test]
fn a_late_answer_to_an_older_attempt_is_ignored() {
    let (mut run, _) = ios(Stored::default());
    let (first, _) = pair(&mut run, &code());
    let (second, _) = pair(&mut run, &code());
    let actions = pair_probed(&mut run, first, answer(MINI, "Mac mini", key(), None));
    assert_eq!(saved(&actions), None);
    assert!(pairing(&run).checking);
    pair_probed(&mut run, second, ProbeOutcome::Unreachable);
    assert_eq!(
        pairing_problem(&run),
        Some(ui::problem::Problem::HostUnreachable(()))
    );
}

#[test]
fn a_typed_name_is_resolved_then_probed_without_a_key_and_pinned_on_first_contact() {
    let (mut run, _) = ios(Stored::default());
    let attempt = add_by_name(&mut run, " Mac-Mini ").unwrap();
    assert_eq!(pairing(&run).name, "mac-mini");
    assert!(pairing(&run).checking);
    let probing = resolved(&mut run, attempt, &["fd7a:115c:a1e0::2", "100.64.0.2"]);
    assert_eq!(pair_probes(&probing), [(attempt, at("100.64.0.2"), None)]);
    let actions = pair_probed(&mut run, attempt, answer(MINI, "Mac mini", key(), None));
    let record = saved(&actions).unwrap().hosts[MINI].clone();
    assert_eq!(record.pin, Some(key()));
    assert_eq!(record.address, Some("100.64.0.2".parse().unwrap()));
    assert_eq!(card(&run, MINI).name, "Mac mini");
}

#[test]
fn a_typed_name_that_is_not_a_dns_name_or_has_no_tailscale_address_is_not_found() {
    let (mut run, _) = ios(Stored::default());
    assert_eq!(add_by_name(&mut run, "mac mini"), None);
    assert_eq!(
        pairing_problem(&run),
        Some(ui::problem::Problem::NameNotFound(()))
    );
    assert_eq!(pairing(&run).name, "mac mini");
    for addresses in [&["192.168.1.2"][..], &[]] {
        let attempt = add_by_name(&mut run, "mac-mini").unwrap();
        let actions = resolved(&mut run, attempt, addresses);
        assert_eq!(pair_probes(&actions), Vec::new());
        assert_eq!(
            pairing_problem(&run),
            Some(ui::problem::Problem::NameNotFound(()))
        );
        assert_eq!(pairing_remedy(&run), Some(ui::remedy::Action::Close(())));
    }
}

#[test]
fn a_typed_name_that_does_not_answer_offers_to_look_it_up_again() {
    let (mut run, _) = ios(Stored::default());
    let attempt = add_by_name(&mut run, "mac-mini").unwrap();
    resolved(&mut run, attempt, &["100.64.0.2"]);
    pair_probed(&mut run, attempt, ProbeOutcome::Unreachable);
    assert_eq!(
        pairing_remedy(&run),
        Some(sends(ui::intent::Intent::AddMachineByName("mac-mini".to_owned())))
    );
}

#[test]
fn a_typed_name_that_reaches_a_computer_with_another_pinned_key_is_a_changed_key() {
    let (mut run, _) = ios(remembered(&[(MINI, "Mac mini", "100.64.0.2")]));
    let attempt = add_by_name(&mut run, "mac-mini").unwrap();
    resolved(&mut run, attempt, &["100.64.0.2"]);
    let actions = pair_probed(&mut run, attempt, answer(MINI, "Mac mini", key(), None));
    assert_eq!(saved(&actions), None);
    assert_eq!(
        pairing_problem(&run),
        Some(ui::problem::Problem::HostKeyChanged(()))
    );
    let Some(ui::remedy::Action::HostKey(details)) = pairing_remedy(&run) else {
        panic!("a changed key offers the key details");
    };
    assert_eq!(details.pinned, other_key().to_string());
    assert_eq!(
        problem_of(card(&run, MINI).problem.as_ref()),
        Some(ui::problem::Problem::HostKeyChanged(()))
    );
}

#[test]
fn a_typed_name_whose_computer_gives_no_node_id_is_an_unexpected_answer() {
    let (mut run, _) = ios(Stored::default());
    let attempt = add_by_name(&mut run, "mac-mini").unwrap();
    resolved(&mut run, attempt, &["100.64.0.2"]);
    let actions = pair_probed(&mut run, attempt, answer("", "Mac mini", key(), None));
    assert_eq!(saved(&actions), None);
    assert!(matches!(
        pairing_problem(&run),
        Some(ui::problem::Problem::Unexpected(_))
    ));
}

#[test]
fn a_lookup_answer_for_another_attempt_is_ignored() {
    let (mut run, _) = ios(Stored::default());
    let attempt = add_by_name(&mut run, "mac-mini").unwrap();
    assert_eq!(
        pair_probes(&resolved(&mut run, attempt + 1, &["100.64.0.2"])),
        Vec::new()
    );
    assert!(pairing(&run).checking);
}

#[test]
fn on_a_phone_a_remembered_computer_is_asked_for_the_directory_before_it_is_watched() {
    let (mut run, actions) = ios(remembered(&[(MINI, "Mac mini", "100.64.0.2")]));
    assert_eq!(directory_asks(&actions), [(MINI.to_owned(), at("100.64.0.2"))]);
    assert_eq!(watches(&actions), Vec::new());
    assert!(actions.iter().any(|action| matches!(
        action,
        Action::Probe { pin, directory: true, .. } if *pin == Some(other_key())
    )));
    let listed = listing(vec![entry(PC, wire::Os::Windows, "100.64.0.3", true)]);
    let next = probed(&mut run, MINI, answer(MINI, "Mac mini", other_key(), listed));
    assert_eq!(watches(&next).len(), 1);
    assert!(next.iter().any(|action| matches!(
        action,
        Action::Probe { node, address, pin: None, directory: false } if node == PC && *address == at("100.64.0.3")
    )));
}

#[test]
fn the_directory_from_a_paired_computer_brings_its_other_computers_as_cards() {
    let (mut run, _) = ios(Stored::default());
    let (attempt, _) = pair(&mut run, &code());
    let listed = listing(vec![
        entry(PC, wire::Os::Windows, "100.64.0.3", true),
        entry("node-phone", wire::Os::Ios, "100.64.0.4", true),
    ]);
    let actions = pair_probed(&mut run, attempt, answer(MINI, "Mac mini", key(), listed));
    assert_eq!(probes(&actions), [PC]);
    let found = probed(&mut run, PC, answer(PC, "Gaming PC", other_key(), None));
    let record = saved(&found).unwrap().hosts[PC].clone();
    assert_eq!(record.pin, Some(other_key()));
    assert_eq!(record.address, Some("100.64.0.3".parse().unwrap()));
    assert_eq!(card(&run, PC).name, "Gaming PC");
    assert!(
        state(&run)
            .machines
            .iter()
            .all(|machine| machine.id != "node-phone")
    );
}

#[test]
fn a_listed_computer_that_is_offline_is_not_probed() {
    let (mut run, _) = ios(Stored::default());
    let (attempt, _) = pair(&mut run, &code());
    let listed = listing(vec![entry(PC, wire::Os::Windows, "100.64.0.3", false)]);
    let actions = pair_probed(&mut run, attempt, answer(MINI, "Mac mini", key(), listed));
    assert_eq!(probes(&actions), Vec::<String>::new());
}

#[test]
fn when_a_computer_gives_no_directory_the_next_one_is_asked_and_the_round_then_rests() {
    let mut stored = remembered(&[
        (MINI, "Mac mini", "100.64.0.2"),
        (STUDIO, "Mac Studio", "100.64.0.5"),
    ]);
    stored.settings.connected(STUDIO);
    let (mut run, actions) = ios(stored);
    assert_eq!(directory_asks(&actions), [(STUDIO.to_owned(), at("100.64.0.5"))]);
    let next = probed(&mut run, STUDIO, ProbeOutcome::Unreachable);
    assert_eq!(directory_asks(&next), [(MINI.to_owned(), at("100.64.0.2"))]);
    let rest = probed(
        &mut run,
        MINI,
        answer(MINI, "Mac mini", other_key(), listing(Vec::new())),
    );
    assert_eq!(directory_asks(&rest), Vec::new());
    let early = timed(run.advance(Duration::from_micros(DISCOVERY_CACHE_US - 1)));
    assert_eq!(directory_asks(&early), Vec::new());
}

#[test]
fn a_directory_is_kept_for_ten_minutes_and_asked_for_again_after() {
    let (mut run, _) = ios(remembered(&[(MINI, "Mac mini", "100.64.0.2")]));
    let listed = listing(vec![entry(PC, wire::Os::Windows, "100.64.0.3", true)]);
    probed(&mut run, MINI, answer(MINI, "Mac mini", other_key(), listed));
    let early = timed(run.advance(Duration::from_micros(DISCOVERY_CACHE_US - 1)));
    assert_eq!(directory_asks(&early), Vec::new());
    let due = timed(run.advance(Duration::from_micros(1)));
    assert_eq!(directory_asks(&due), [(MINI.to_owned(), at("100.64.0.2"))]);
}

#[test]
fn on_a_phone_a_due_directory_is_asked_over_an_open_watch_instead_of_a_new_probe() {
    let (mut run, _) = ios(remembered(&[(MINI, "Mac mini", "100.64.0.2")]));
    let listed = listing(vec![entry(PC, wire::Os::Windows, "100.64.0.3", true)]);
    let next = probed(&mut run, MINI, answer(MINI, "Mac mini", other_key(), listed));
    let id = watches(&next)[0].1;
    watch(&mut run, MINI, id, WatchUpdate::Welcome(hello(MINI, "Mac mini")));
    let due = timed(run.advance(Duration::from_micros(DISCOVERY_CACHE_US)));
    assert_eq!(directory_asks(&due), Vec::new());
    assert_eq!(directory_requests(&due), [MINI]);
    let more = listing(vec![
        entry(PC, wire::Os::Windows, "100.64.0.3", true),
        entry("node-laptop", wire::Os::Linux, "100.64.0.6", true),
    ]);
    let answered = watch(&mut run, MINI, id, WatchUpdate::Directory(Some(more)));
    assert_eq!(probes(&answered), ["node-laptop"]);
    let early = timed(run.advance(Duration::from_micros(DISCOVERY_CACHE_US - 1)));
    assert_eq!(directory_requests(&early), Vec::<String>::new());
}

#[test]
fn on_a_phone_a_due_directory_is_asked_over_an_open_session_when_no_watch_is_welcomed() {
    let (mut run, _) = ios(remembered(&[(MINI, "Mac mini", "100.64.0.2")]));
    let listed = listing(vec![entry(PC, wire::Os::Windows, "100.64.0.3", true)]);
    probed(&mut run, MINI, answer(MINI, "Mac mini", other_key(), listed));
    let id = connect(&mut run, MINI);
    session(&mut run, id, Update::Phase(Phase::Streaming));
    let due = timed(run.advance(Duration::from_micros(DISCOVERY_CACHE_US)));
    assert_eq!(directory_asks(&due), Vec::new());
    assert_eq!(commands(&due), [(id, Command::RequestDirectory)]);
    let more = listing(vec![entry("node-laptop", wire::Os::Linux, "100.64.0.6", true)]);
    let answered = session(&mut run, id, Update::Directory(Some(more)));
    assert!(probes(&answered).contains(&"node-laptop".to_owned()));
}

#[test]
fn a_directory_ask_over_a_watch_that_stays_silent_or_closes_moves_on_and_the_round_then_rests() {
    let mut stored = remembered(&[
        (MINI, "Mac mini", "100.64.0.2"),
        (STUDIO, "Mac Studio", "100.64.0.5"),
    ]);
    stored.settings.connected(STUDIO);
    let (mut run, actions) = ios(stored);
    assert_eq!(directory_asks(&actions), [(STUDIO.to_owned(), at("100.64.0.5"))]);
    let listed = listing(vec![entry(PC, wire::Os::Windows, "100.64.0.3", true)]);
    let next = probed(
        &mut run,
        STUDIO,
        answer(STUDIO, "Mac Studio", other_key(), listed),
    );
    let opened: Vec<(String, u64)> = watches(&actions).into_iter().chain(watches(&next)).collect();
    for (node, id) in &opened {
        let name = run.machine().name_of(node, None);
        watch(&mut run, node, *id, WatchUpdate::Welcome(hello(node, &name)));
    }
    let id_of = |wanted: &str| opened.iter().find(|(node, _)| node == wanted).unwrap().1;
    let due = timed(run.advance(Duration::from_micros(DISCOVERY_CACHE_US)));
    assert_eq!(directory_requests(&due), [STUDIO]);
    let silent = watch(&mut run, STUDIO, id_of(STUDIO), WatchUpdate::Directory(None));
    assert_eq!(directory_requests(&silent), [MINI]);
    let closed = watch(&mut run, MINI, id_of(MINI), WatchUpdate::Closed);
    assert_eq!(directory_requests(&closed), Vec::<String>::new());
    assert_eq!(directory_asks(&closed), Vec::new());
}

#[test]
fn a_directory_is_not_asked_for_while_home_is_hidden() {
    let (mut run, _) = started(phone(), remembered(&[(MINI, "Mac mini", "100.64.0.2")]));
    assert_eq!(directory_asks(&show_home(&mut run, false, true)), Vec::new());
    assert_eq!(directory_asks(&show_home(&mut run, true, true)).len(), 1);
}

#[test]
fn retrying_discovery_asks_for_the_directory_again_at_once() {
    let (mut run, _) = ios(remembered(&[(MINI, "Mac mini", "100.64.0.2")]));
    probed(
        &mut run,
        MINI,
        answer(MINI, "Mac mini", other_key(), listing(Vec::new())),
    );
    let actions = send(&mut run, ui::intent::Intent::RetryDiscovery(()));
    assert_eq!(directory_asks(&actions), [(MINI.to_owned(), at("100.64.0.2"))]);
    assert!(!actions.contains(&Action::RefreshTailnet));
}

#[test]
fn listed_computers_are_probed_eight_at_a_time() {
    let (mut run, _) = ios(Stored::default());
    let (attempt, _) = pair(&mut run, &code());
    let entries = (0..10u8)
        .map(|n| {
            entry(
                &format!("node-{n}"),
                wire::Os::Linux,
                &format!("100.64.1.{n}"),
                true,
            )
        })
        .collect();
    let actions = pair_probed(
        &mut run,
        attempt,
        answer(MINI, "Mac mini", key(), listing(entries)),
    );
    assert_eq!(probes(&actions).len(), MAX_PROBES);
    let next = probed(&mut run, "node-0", ProbeOutcome::Unreachable);
    assert_eq!(probes(&next), ["node-8"]);
}

#[test]
fn on_a_phone_a_watched_computer_that_greets_with_another_node_id_is_a_changed_key() {
    let (mut run, _) = ios(remembered(&[(MINI, "Mac mini", "100.64.0.2")]));
    let actions = probed(&mut run, MINI, answer(MINI, "Mac mini", other_key(), None));
    let [(_, id)] = watches(&actions)[..] else {
        panic!("the computer is watched");
    };
    let stopped = watch(
        &mut run,
        MINI,
        id,
        WatchUpdate::Welcome(hello("node-impostor", "Mac mini")),
    );
    assert!(stopped.contains(&Action::StopWatch {
        node: MINI.to_owned()
    }));
    assert_eq!(
        problem_of(card(&run, MINI).problem.as_ref()),
        Some(ui::problem::Problem::HostKeyChanged(()))
    );
}

#[test]
fn on_a_phone_a_probed_computer_that_greets_with_another_node_id_is_not_remembered() {
    let (mut run, _) = ios(Stored::default());
    let (attempt, _) = pair(&mut run, &code());
    let listed = listing(vec![entry(PC, wire::Os::Windows, "100.64.0.3", true)]);
    pair_probed(&mut run, attempt, answer(MINI, "Mac mini", key(), listed));
    let actions = probed(
        &mut run,
        PC,
        answer("node-impostor", "Gaming PC", other_key(), None),
    );
    assert_eq!(saved(&actions), None);
    assert!(state(&run).machines.iter().all(|machine| machine.id != PC));
}

#[test]
fn with_a_local_api_the_first_probe_pins_the_key_it_saw_and_keeps_the_address() {
    let (mut run, _) = home(
        vec![crate::fixtures::peer(MINI, "Mac mini", 2)],
        Stored::default(),
    );
    let actions = probed(
        &mut run,
        MINI,
        ProbeOutcome::Found {
            welcome: Box::new(welcome("Mac mini")),
            directory: None,
            fingerprint: Some(key()),
        },
    );
    let record = saved(&actions).unwrap().hosts[MINI].clone();
    assert_eq!(record.pin, Some(key()));
    assert_eq!(record.address, Some("100.64.0.2".parse().unwrap()));
}

#[test]
fn forgetting_a_computer_drops_its_record_recent_place_thumbnail_and_watch() {
    let mut stored = remembered(&[(MINI, "Mac mini", "100.64.0.2")]);
    stored.settings.connected(MINI);
    stored.thumbnails.insert(MINI.to_owned());
    let (mut run, _) = ios(stored);
    let watched = probed(&mut run, MINI, answer(MINI, "Mac mini", other_key(), None));
    assert_eq!(watches(&watched).len(), 1);
    let actions = send(&mut run, ui::intent::Intent::ForgetMachine(MINI.to_owned()));
    assert_eq!(saved(&actions).map(|hosts| hosts.hosts.len()), Some(0));
    assert!(actions.iter().any(|action| matches!(
        action,
        Action::SaveSettings(settings) if settings.recent.is_empty()
    )));
    assert!(actions.contains(&Action::StopWatch {
        node: MINI.to_owned()
    }));
    assert!(actions.contains(&Action::DeleteThumbnails(vec![MINI.to_owned()])));
    assert_eq!(state(&run).machines, Vec::new());
    let later = timed(run.advance(Duration::from_micros(DISCOVERY_CACHE_US)));
    assert_eq!(probes(&later), Vec::<String>::new());
}

#[test]
fn a_forgotten_computer_on_the_tailnet_is_not_probed_again_for_ten_minutes() {
    let (mut run, _) = home(
        vec![crate::fixtures::peer(MINI, "Mac mini", 2)],
        Stored::default(),
    );
    found(&mut run, MINI, "Mac mini");
    send(&mut run, ui::intent::Intent::ForgetMachine(MINI.to_owned()));
    assert_eq!(state(&run).machines, Vec::new());
    let early = timed(run.advance(Duration::from_micros(DISCOVERY_CACHE_US - 1)));
    assert_eq!(probes(&early), Vec::<String>::new());
    assert_eq!(probes(&timed(run.advance(Duration::from_micros(1)))), [MINI]);
}

#[test]
fn forgetting_a_computer_that_was_never_remembered_changes_nothing() {
    let (mut run, _) = ios(Stored::default());
    assert!(
        send(&mut run, ui::intent::Intent::ForgetMachine(MINI.to_owned()))
            .iter()
            .all(|action| matches!(action, Action::Emit(_)))
    );
}

#[test]
fn a_phone_tells_the_user_when_a_computer_they_waited_for_answers_again() {
    let (mut run, _) = ios(remembered(&[(MINI, "Mac mini", "100.64.0.2")]));
    probed(&mut run, MINI, ProbeOutcome::Unreachable);
    assert_eq!(
        remedy_of(card(&run, MINI).problem.as_ref()),
        Some(sends(ui::intent::Intent::NotifyWhenOnline(MINI.to_owned())))
    );
    send(&mut run, ui::intent::Intent::NotifyWhenOnline(MINI.to_owned()));
    let due = timed(run.advance(Duration::from_micros(DISCOVERY_CACHE_US)));
    assert_eq!(directory_asks(&due).len(), 1);
    let actions = probed(&mut run, MINI, answer(MINI, "Mac mini", other_key(), None));
    assert_eq!(
        notices(&actions),
        [announced(ui::notice::Notice::MachineOnline(
            ui::notice::MachineOnline {
                machine: MINI.to_owned(),
                name: "Mac mini".to_owned(),
            }
        ))]
    );
}
