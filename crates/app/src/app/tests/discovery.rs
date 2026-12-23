use std::{io, time::Duration};

use crate::surroundings::Surroundings;
use openremote_tailnet::{Route, TailnetError};
use openremote_viewer::{ProbeOutcome, Problem, WatchUpdate};

use super::*;
use crate::app::{DISCOVERY_CACHE_US, EMIT_INTERVAL_US, MAX_PROBES, RETRY_US};
use crate::fixtures::peer;

fn mini() -> PeerStatus {
    peer(MINI, "Mac mini", 2)
}

#[test]
fn starting_reads_the_tailnet_watches_its_bus_and_emits_the_first_state_at_once() {
    let (_, actions) = started(env(true, false), Stored::default());
    assert_eq!(actions[..2], [Action::RefreshTailnet, Action::WatchTailnet]);
    assert_eq!(emitted(&actions).len(), 1);
}

#[test]
fn the_state_names_the_language_its_words_are_in() {
    for (language, code) in [(Language::En, "en"), (Language::Ko, "ko")] {
        let env = Env {
            language,
            ..env(true, false)
        };
        let (_, actions) = started(env, Stored::default());
        assert_eq!(emitted(&actions)[0].language, code);
    }
}

#[test]
fn without_a_local_api_the_tailnet_is_unavailable_and_never_asked() {
    let (_, actions) = started(env(false, false), Stored::default());
    assert!(!actions.contains(&Action::RefreshTailnet));
    assert!(!actions.contains(&Action::WatchTailnet));
    assert_eq!(
        emitted(&actions)[0].tailnet,
        i32::from(ui::TailnetStatus::Unavailable)
    );
}

#[test]
fn new_computers_are_probed_only_while_home_is_visible() {
    let mut run = viewer(Stored::default());
    assert_eq!(probes(&tailnet(&mut run, vec![mini()])), Vec::<String>::new());
    assert_eq!(probes(&show_home(&mut run, true, false)), [MINI]);
}

#[test]
fn a_found_computer_becomes_a_remembered_card_that_is_watched_instead_of_probed() {
    let (mut run, _) = home(vec![mini()], Stored::default());
    let actions = found(&mut run, MINI, "Mac mini");
    assert!(actions.iter().any(|action| matches!(
        action,
        Action::SaveHosts(hosts) if hosts.hosts[MINI].name == "Mac mini"
    )));
    assert_eq!(watches(&actions), [(MINI.to_owned(), 1)]);
    assert!(actions.contains(&Action::Watch {
        node: MINI.to_owned(),
        watch: 1,
        address: "100.64.0.2:41900".parse().unwrap(),
        pin: None,
    }));
    assert_eq!(card(&run, MINI).name, "Mac mini");
}

#[test]
fn a_known_computer_is_watched_without_probing() {
    let (_, actions) = home(vec![mini()], known(&[(MINI, "Mac mini")]));
    assert_eq!(probes(&actions), Vec::<String>::new());
    assert_eq!(watches(&actions).len(), 1);
}

#[test]
fn an_unreachable_computer_is_probed_again_only_after_the_ten_minute_cache() {
    let (mut run, _) = home(vec![mini()], Stored::default());
    probed(&mut run, MINI, ProbeOutcome::Unreachable);
    let early = timed(run.advance(Duration::from_micros(DISCOVERY_CACHE_US - 1)));
    assert_eq!(probes(&early), Vec::<String>::new());
    let due = run.advance(Duration::from_micros(1));
    assert!(due.iter().any(|(at, action)| *at == DISCOVERY_CACHE_US
        && matches!(action, Action::Probe { node, .. } if node == MINI)));
}

#[test]
fn a_computer_that_refused_is_hidden_until_the_cache_runs_out_and_is_probed_again() {
    let (mut run, _) = home(vec![mini()], Stored::default());
    probed(&mut run, MINI, ProbeOutcome::Rejected(Problem::NotAllowed));
    assert_eq!(state(&run).hidden_machines.len(), 1);
    let due = timed(run.advance(Duration::from_micros(DISCOVERY_CACHE_US)));
    assert_eq!(probes(&due), [MINI]);
}

#[test]
fn no_more_than_eight_probes_run_at_once() {
    let peers: Vec<PeerStatus> = (0..10u8)
        .map(|n| peer(&format!("node-{n}"), &format!("PC {n}"), 10 + n))
        .collect();
    let (mut run, actions) = home(peers, Stored::default());
    assert_eq!(probes(&actions).len(), MAX_PROBES);
    let next = probed(&mut run, "node-0", ProbeOutcome::Unreachable);
    assert_eq!(probes(&next), ["node-8"]);
}

#[test]
fn hiding_home_lets_watches_close_and_showing_it_again_watches_anew() {
    let (mut run, actions) = home(vec![mini()], known(&[(MINI, "Mac mini")]));
    greet(&mut run, &actions);
    let hidden = show_home(&mut run, false, false);
    assert!(hidden.contains(&Action::HomeHidden));
    let [(_, first)] = watches(&actions)[..] else {
        panic!("one watch");
    };
    watch(&mut run, MINI, first, WatchUpdate::Closed);
    assert!(matches!(
        card_status(&run, MINI),
        ui::machine_status::Status::Online(_)
    ));
    let shown = show_home(&mut run, true, false);
    assert!(shown.contains(&Action::HomeShown));
    let again = watches(&shown);
    assert_eq!(again.len(), 1);
    assert_ne!(again[0].1, first);
}

#[test]
fn a_watch_that_closes_while_home_is_visible_shows_the_computer_offline() {
    let (mut run, actions) = home(vec![mini()], known(&[(MINI, "Mac mini")]));
    greet(&mut run, &actions);
    watch(&mut run, MINI, watches(&actions)[0].1, WatchUpdate::Closed);
    assert!(matches!(
        card_status(&run, MINI),
        ui::machine_status::Status::Offline(_)
    ));
    assert!(matches!(
        problem_of(card(&run, MINI).problem.as_ref()),
        Some(ui::problem::Problem::HostOffline(_))
    ));
}

#[test]
fn a_watch_that_is_refused_stops_and_the_card_shows_why() {
    let (mut run, actions) = home(vec![mini()], known(&[(MINI, "Mac mini")]));
    let closing = watch(
        &mut run,
        MINI,
        watches(&actions)[0].1,
        WatchUpdate::Rejected(Problem::HostDisabled),
    );
    assert!(closing.contains(&Action::StopWatch {
        node: MINI.to_owned()
    }));
    assert_eq!(
        problem_of(card(&run, MINI).problem.as_ref()),
        Some(ui::problem::Problem::HostDisabled(()))
    );
}

#[test]
fn updates_from_a_replaced_watch_are_ignored() {
    let (mut run, _) = home(vec![mini()], known(&[(MINI, "Mac mini")]));
    watch(
        &mut run,
        MINI,
        99,
        WatchUpdate::Welcome(Box::new(welcome("Mac mini"))),
    );
    assert_eq!(card_status(&run, MINI), ui::machine_status::Status::Checking(()));
}

#[test]
fn bus_events_refresh_the_tailnet_once_more_however_many_arrive() {
    let mut run = viewer(Stored::default());
    let during: Vec<Action> = (0..3).flat_map(|_| run.feed(Event::TailnetChanged)).collect();
    assert!(!during.contains(&Action::RefreshTailnet));
    let after = tailnet(&mut run, Vec::new());
    assert_eq!(
        after
            .iter()
            .filter(|action| **action == Action::RefreshTailnet)
            .count(),
        1
    );
}

#[test]
fn the_home_is_empty_until_a_card_arrives_and_a_tailnet_error_covers_the_cards() {
    let (mut run, _) = home(vec![mini()], Stored::default());
    assert_eq!(shown(&run).home(), ui::HomeLayout::Empty);
    found(&mut run, MINI, "Mac mini");
    assert_eq!(shown(&run).home(), ui::HomeLayout::Grid);
    run.feed(Event::Tailnet(Box::new(Err(TailnetError::NeedsLogin))));
    assert_eq!(shown(&run).home(), ui::HomeLayout::Problem);
}

#[test]
fn a_tailnet_error_covers_the_screen_and_is_retried_after_five_seconds() {
    let mut run = viewer(Stored::default());
    run.feed(Event::Tailnet(Box::new(Err(TailnetError::NeedsLogin))));
    let shown = state(&run);
    assert_eq!(shown.tailnet, i32::from(ui::TailnetStatus::NeedsLogin));
    assert_eq!(
        problem_of(shown.problem.as_ref()),
        Some(ui::problem::Problem::TailscaleNeedsLogin(()))
    );
    assert_eq!(
        remedy_of(shown.problem.as_ref()),
        Some(sends(ui::intent::Intent::OpenHelp(
            "problem.tailscale_needs_login".to_owned()
        )))
    );
    let early = timed(run.advance(Duration::from_micros(RETRY_US - 1)));
    assert!(!early.contains(&Action::RefreshTailnet));
    let due = run.advance(Duration::from_micros(1));
    assert!(due.contains(&(RETRY_US, Action::RefreshTailnet)));
    tailnet(&mut run, Vec::new());
    assert_eq!(state(&run).problem, None);
    assert_eq!(state(&run).tailnet, i32::from(ui::TailnetStatus::Ready));
}

#[test]
fn a_tailscale_that_cannot_be_found_is_off_when_its_app_is_installed_and_missing_otherwise() {
    let unreachable = || {
        let error = io::Error::from(io::ErrorKind::NotFound);
        Event::Tailnet(Box::new(Err(TailnetError::Unreachable(error))))
    };
    let installed = || {
        Event::Surveyed(Surroundings {
            tailscale_app_url: Some("file:///Applications/Tailscale.app/".to_owned()),
            ..Surroundings::default()
        })
    };
    let off = (
        i32::from(ui::TailnetStatus::Stopped),
        Some(ui::problem::Problem::TailscaleStopped(())),
    );
    let missing = (
        i32::from(ui::TailnetStatus::NotInstalled),
        Some(ui::problem::Problem::TailscaleNotInstalled(())),
    );
    let cases = [
        (vec![unreachable()], missing),
        (vec![unreachable(), installed()], off.clone()),
        (vec![installed(), unreachable()], off),
    ];
    for (events, expected) in cases {
        let mut run = viewer(Stored::default());
        for event in events {
            run.feed(event);
        }
        let shown = state(&run);
        assert_eq!((shown.tailnet, problem_of(shown.problem.as_ref())), expected);
    }
}

#[test]
fn a_closed_bus_watch_is_reopened_after_five_seconds() {
    let mut run = viewer(Stored::default());
    run.feed(Event::TailnetWatchEnded);
    let early = timed(run.advance(Duration::from_micros(RETRY_US - 1)));
    assert!(!early.contains(&Action::WatchTailnet));
    assert!(timed(run.advance(Duration::from_micros(1))).contains(&Action::WatchTailnet));
}

#[test]
fn a_computer_coming_online_is_announced_once_when_asked() {
    let mut off = mini();
    off.online = false;
    let (mut run, _) = home(vec![off.clone()], known(&[(MINI, "Mac mini")]));
    send(&mut run, ui::intent::Intent::NotifyWhenOnline(MINI.to_owned()));
    let on = tailnet(&mut run, vec![mini()]);
    assert_eq!(
        notices(&on),
        [announced(ui::notice::Notice::MachineOnline(
            ui::notice::MachineOnline {
                machine: MINI.to_owned(),
                name: "Mac mini".to_owned(),
            }
        ))]
    );
    tailnet(&mut run, vec![off]);
    assert_eq!(notices(&tailnet(&mut run, vec![mini()])), []);
}

#[test]
fn a_watched_computer_that_leaves_the_tailnet_stops_its_watch() {
    let (mut run, _) = home(vec![mini()], known(&[(MINI, "Mac mini")]));
    let mut off = mini();
    off.online = false;
    let gone = tailnet(&mut run, vec![off]);
    assert!(gone.contains(&Action::StopWatch {
        node: MINI.to_owned()
    }));
    assert!(matches!(
        card_status(&run, MINI),
        ui::machine_status::Status::Offline(_)
    ));
}

#[test]
fn app_state_is_emitted_at_most_once_per_frame_and_only_when_it_changed() {
    let (mut run, first) = started(env(true, false), Stored::default());
    assert_eq!(emitted(&first).len(), 1);
    let soon = run.feed(Event::Failed("store-write".to_owned()));
    assert_eq!(emitted(&soon), []);
    let frame = run.advance(Duration::from_micros(EMIT_INTERVAL_US));
    let shown = emitted(&timed(frame));
    assert_eq!(shown.len(), 1);
    assert!(matches!(
        problem_of(shown[0].problem.as_ref()),
        Some(ui::problem::Problem::Unexpected(id)) if id == "store-write"
    ));
    run.advance(Duration::from_secs(1));
    let same = run.feed(Event::TailnetChanged);
    assert_eq!(emitted(&same), []);
}

#[test]
fn a_route_change_reaches_open_sessions() {
    let (mut run, _) = home(vec![mini()], known(&[(MINI, "Mac mini")]));
    let id = connect(&mut run, MINI);
    let mut relayed = mini();
    relayed.route = Some(Route::Derp);
    let changed = tailnet(&mut run, vec![relayed]);
    assert_eq!(commands(&changed), [(id, Command::Path(Route::Derp))]);
}
