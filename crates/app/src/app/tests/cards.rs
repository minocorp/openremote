use std::collections::BTreeSet;
use std::time::Duration;

use openremote_auth::Fingerprint;
use openremote_tailnet::Route;
use openremote_viewer::{ProbeOutcome, Problem, Side, StatsSample, WatchUpdate};

use super::*;
use crate::app::EMIT_INTERVAL_US;
use crate::fixtures::{SOMEONE_ELSE, peer};

fn mini() -> PeerStatus {
    peer(MINI, "Mac mini", 2)
}

fn presence(busy: Option<wire::Busy>, conditions: &[wire::HostCondition]) -> WatchUpdate {
    WatchUpdate::Presence(wire::Presence {
        busy,
        conditions: conditions.iter().map(|&condition| condition.into()).collect(),
        input_seq: 4,
    })
}

#[test]
fn cards_put_online_computers_first_then_the_most_recent_then_names() {
    let mut stored = known(&[("node-a", "Zeta"), ("node-b", "Alpha"), ("node-c", "Beta")]);
    let mut off = peer("node-c", "Beta", 4);
    off.online = false;
    let peers = vec![peer("node-a", "Zeta", 2), peer("node-b", "Alpha", 3), off];
    let (mut run, actions) = home(peers.clone(), stored.clone());
    greet(&mut run, &actions);
    let order = |run: &Run| -> Vec<String> {
        state(run)
            .machines
            .into_iter()
            .map(|machine| machine.id)
            .collect()
    };
    assert_eq!(order(&run), ["node-b", "node-a", "node-c"]);
    stored.settings.recent = vec!["node-c".to_owned(), "node-a".to_owned()];
    let (mut run, actions) = home(peers, stored);
    greet(&mut run, &actions);
    assert_eq!(order(&run), ["node-a", "node-b", "node-c"]);
}

#[test]
fn a_known_computer_off_the_tailnet_is_offline_and_offers_to_tell_me_when_it_is_on() {
    let (run, _) = home(Vec::new(), known(&[(MINI, "Mac mini")]));
    let shown = card(&run, MINI);
    assert!(matches!(
        card_status(&run, MINI),
        ui::machine_status::Status::Offline(_)
    ));
    assert_eq!(shown.primary_action, None);
    assert_eq!(
        remedy_of(shown.problem.as_ref()),
        Some(sends(ui::intent::Intent::NotifyWhenOnline(MINI.to_owned())))
    );
}

#[test]
fn an_offline_computer_without_unattended_mode_asks_for_it_instead() {
    let mut stored = known(&[(MINI, "Mac mini")]);
    if let Some(record) = stored.hosts.hosts.get_mut(MINI) {
        record.conditions = vec![wire::HostCondition::UnattendedOff.into()];
    }
    let (run, _) = home(Vec::new(), stored);
    assert_eq!(
        problem_of(card(&run, MINI).problem.as_ref()),
        Some(ui::problem::Problem::UnattendedRequired(()))
    );
}

#[test]
fn a_computer_still_being_checked_can_already_be_pressed() {
    let (run, _) = home(vec![mini()], known(&[(MINI, "Mac mini")]));
    let shown = card(&run, MINI);
    assert_eq!(card_status(&run, MINI), ui::machine_status::Status::Checking(()));
    assert_eq!(
        shown.primary_action,
        Some(intent(ui::intent::Intent::Connect(MINI.to_owned())))
    );
    assert_eq!(shown.problem, None);
}

#[test]
fn a_computer_that_refused_shows_why_on_its_card_and_cannot_be_pressed() {
    let table = [
        (
            Problem::HostDisabled,
            ui::problem::Problem::HostDisabled(()),
            Some(sends(ui::intent::Intent::OpenHelp(
                "problem.host_disabled".to_owned(),
            ))),
        ),
        (
            Problem::UpdateRequired(Side::Host),
            ui::problem::Problem::UpdateRequired(ui::Side::Host.into()),
            Some(sends(ui::intent::Intent::OpenHelp(
                "problem.update_required.host".to_owned(),
            ))),
        ),
        (
            Problem::BiometricUnsupported,
            ui::problem::Problem::BiometricUnsupported(()),
            Some(ui::remedy::Action::Close(())),
        ),
    ];
    for (refusal, expected, remedy) in table {
        let (mut run, _) = home(vec![mini()], Stored::default());
        probed(
            &mut run,
            MINI,
            ProbeOutcome::Found {
                welcome: Box::new(welcome("Mac mini")),
                directory: None,
                fingerprint: None,
            },
        );
        let actions = state(&run);
        assert_eq!(actions.machines.len(), 1);
        let watch_id = 1;
        watch(&mut run, MINI, watch_id, WatchUpdate::Rejected(refusal.clone()));
        let shown = card(&run, MINI);
        assert_eq!(problem_of(shown.problem.as_ref()), Some(expected), "{refusal:?}");
        assert_eq!(remedy_of(shown.problem.as_ref()), remedy, "{refusal:?}");
        assert_eq!(shown.primary_action, None);
    }
}

#[test]
fn a_changed_host_key_shows_the_pinned_fingerprint_and_a_way_to_forget_it() {
    let pinned = Fingerprint([9; 32]);
    let mut stored = known(&[(MINI, "Mac mini")]);
    if let Some(record) = stored.hosts.hosts.get_mut(MINI) {
        record.pin = Some(pinned);
    }
    let (mut run, actions) = home(vec![mini()], stored);
    assert!(
        actions
            .iter()
            .any(|action| matches!(action, Action::Watch { pin: Some(pin), .. } if *pin == pinned))
    );
    watch(
        &mut run,
        MINI,
        watches(&actions)[0].1,
        WatchUpdate::Rejected(Problem::HostKeyChanged),
    );
    assert_eq!(
        remedy_of(card(&run, MINI).problem.as_ref()),
        Some(ui::remedy::Action::HostKey(ui::HostKeyDetails {
            pinned: pinned.to_string(),
            forget: Some(intent(ui::intent::Intent::ForgetHostKey(MINI.to_owned()))),
        }))
    );
}

#[test]
fn computers_that_do_not_let_me_in_move_to_the_hidden_list_with_a_hint() {
    let mut tagged = peer("node-nas", "NAS", 3);
    tagged.tags = vec!["tag:server".to_owned()];
    let mut theirs = peer("node-pc", "Desk PC", 4);
    theirs.user = openremote_tailnet::UserId(SOMEONE_ELSE);
    let (mut run, _) = home(vec![mini(), tagged, theirs], known(&[(MINI, "Mac mini")]));
    for node in ["node-nas", "node-pc", MINI] {
        probed(&mut run, node, ProbeOutcome::Rejected(Problem::NotAllowed));
    }
    let shown = state(&run);
    assert_eq!(shown.machines, []);
    let hints: Vec<(String, Option<ui::deny_hint::Hint>)> = shown
        .hidden_machines
        .into_iter()
        .map(|hidden| (hidden.id, hidden.hint.and_then(|hint| hint.hint)))
        .collect();
    assert_eq!(hints.len(), 3);
    assert!(matches!(&hints[0], (id, Some(ui::deny_hint::Hint::Unknown(()))) if id == MINI));
    assert!(matches!(
        &hints[1],
        (id, Some(ui::deny_hint::Hint::HostTagged(tagged)))
            if id == "node-nas" && tagged.tags == ["tag:server"] && tagged.grant.contains("alice@example.com")
    ));
    assert_eq!(
        hints[2],
        (
            "node-pc".to_owned(),
            Some(ui::deny_hint::Hint::OtherOwner("Bob".to_owned()))
        )
    );
}

#[test]
fn a_hidden_computer_carries_the_button_of_its_reason() {
    let mut tagged = peer("node-nas", "NAS", 3);
    tagged.tags = vec!["tag:server".to_owned()];
    let mut theirs = peer("node-pc", "Desk PC", 4);
    theirs.user = openremote_tailnet::UserId(SOMEONE_ELSE);
    let (mut run, _) = home(vec![mini(), tagged, theirs], known(&[(MINI, "Mac mini")]));
    for node in ["node-nas", "node-pc", MINI] {
        probed(&mut run, node, ProbeOutcome::Rejected(Problem::NotAllowed));
    }
    let buttons: Vec<(String, String, Option<ui::remedy::Action>)> = state(&run)
        .hidden_machines
        .into_iter()
        .filter_map(|hidden| {
            hidden
                .remedy
                .map(|remedy| (hidden.id, remedy.label, remedy.action))
        })
        .collect();
    assert_eq!(
        buttons,
        [
            (
                MINI.to_owned(),
                "problem.not_allowed.unknown.action".to_owned(),
                Some(sends(ui::intent::Intent::OpenHelp(
                    "problem.not_allowed.unknown".to_owned()
                )))
            ),
            (
                "node-nas".to_owned(),
                "problem.not_allowed.host_tagged.action".to_owned(),
                Some(sends(ui::intent::Intent::CopyGrant("node-nas".to_owned())))
            ),
            (
                "node-pc".to_owned(),
                "problem.not_allowed.other_owner.action".to_owned(),
                Some(sends(ui::intent::Intent::OpenHelp(
                    "problem.not_allowed.other_owner".to_owned()
                )))
            ),
        ]
    );
}

#[test]
fn a_busy_computer_shows_who_is_there_and_blocks_only_when_it_cannot_be_taken_over() {
    let busy = |can_take_over| wire::Busy {
        device_name: "iPad".to_owned(),
        user_name: "Alice".to_owned(),
        can_take_over,
        role: wire::Role::Control.into(),
        device_os: wire::Os::Ipados.into(),
        ..wire::Busy::default()
    };
    let (mut run, actions) = home(vec![mini()], known(&[(MINI, "Mac mini")]));
    greet(&mut run, &actions);
    let id = watches(&actions)[0].1;
    watch(&mut run, MINI, id, presence(Some(busy(true)), &[]));
    let mine = card(&run, MINI);
    assert_eq!(mine.busy, Some(busy(true)));
    assert_eq!(mine.input_pulse, 4);
    assert_eq!(mine.problem, None);
    assert!(mine.primary_action.is_some());
    watch(&mut run, MINI, id, presence(Some(busy(false)), &[]));
    let theirs = card(&run, MINI);
    assert_eq!(
        problem_of(theirs.problem.as_ref()),
        Some(ui::problem::Problem::HostBusy(busy(false)))
    );
    assert_eq!(theirs.primary_action, None);
    assert_eq!(
        remedy_of(theirs.problem.as_ref()),
        Some(ui::remedy::Action::Close(()))
    );
}

#[test]
fn host_conditions_show_on_the_card_before_connecting_and_are_remembered() {
    let (mut run, actions) = home(vec![mini()], known(&[(MINI, "Mac mini")]));
    greet(&mut run, &actions);
    let id = watches(&actions)[0].1;
    let saved = watch(
        &mut run,
        MINI,
        id,
        presence(None, &[wire::HostCondition::ScreenPermissionMissing]),
    );
    assert!(saved.iter().any(|action| matches!(action, Action::SaveHosts(hosts) if hosts.hosts[MINI].conditions == [i32::from(wire::HostCondition::ScreenPermissionMissing)])));
    assert_eq!(
        problem_of(card(&run, MINI).problem.as_ref()),
        Some(ui::problem::Problem::PermissionMissing(
            wire::PermissionKind::Screen.into()
        ))
    );
    watch(
        &mut run,
        MINI,
        id,
        presence(None, &[wire::HostCondition::InputPermissionMissing]),
    );
    assert_eq!(card(&run, MINI).problem, None);
}

#[test]
fn thumbnails_show_only_when_saved_and_allowed() {
    let mut stored = known(&[(MINI, "Mac mini")]);
    stored.thumbnails = BTreeSet::from([MINI.to_owned()]);
    let (mut run, _) = home(vec![mini()], stored);
    let path = KnownHosts::thumbnail_path(&DirPaths::new(Path::new("/data")), MINI)
        .to_string_lossy()
        .into_owned();
    let shown = card(&run, MINI);
    assert_eq!(
        (shown.thumbnail_path.as_str(), shown.thumbnail_version),
        (path.as_str(), 1)
    );
    assert!(Path::new(&path).ends_with("cache/thumbnails/node-mini.png"));
    run.feed(Event::ThumbnailSaved {
        node: MINI.to_owned(),
    });
    assert_eq!(card(&run, MINI).thumbnail_version, 2);
    let off = send(
        &mut run,
        ui::intent::Intent::SetSettings(ui::Settings {
            save_last_screen: false,
            data_saver: false,
            check_for_updates: true,
        }),
    );
    assert!(off.contains(&Action::DeleteThumbnails(vec![MINI.to_owned()])));
    let hidden = card(&run, MINI);
    assert_eq!(
        (hidden.thumbnail_path.as_str(), hidden.thumbnail_version),
        ("", 0)
    );
}

#[test]
fn an_online_card_shows_its_path_and_the_rtt_of_its_live_session() {
    let mut relayed = mini();
    relayed.route = Some(Route::Derp);
    let (mut run, actions) = home(vec![relayed], known(&[(MINI, "Mac mini")]));
    greet(&mut run, &actions);
    let online = |run: &Run| match card_status(run, MINI) {
        ui::machine_status::Status::Online(online) => online,
        other => panic!("{other:?}"),
    };
    assert_eq!(
        online(&run),
        ui::machine_status::Online {
            path: ui::Path::Derp.into(),
            rtt_ms: 0,
        }
    );
    let id = connect(&mut run, MINI);
    session(
        &mut run,
        id,
        Update::Stats(StatsSample {
            at_us: 1_000_000,
            rtt_us: 23_400,
            path: Some(Route::Derp),
            bitrate_bps: 8_000_000,
            fps: 60,
            loss_permille: 0,
            latency: None,
        }),
    );
    assert_eq!(online(&run).rtt_ms, 23);
}

#[test]
fn names_and_systems_prefer_what_the_host_said_then_the_record_then_tailscale() {
    let mut stored = known(&[(MINI, "Old name")]);
    if let Some(record) = stored.hosts.hosts.get_mut(MINI) {
        record.os = wire::Os::Unspecified.into();
    }
    let mut pc = mini();
    pc.host_name = "mini-ts".to_owned();
    pc.os = openremote_tailnet::Os::Linux;
    let (mut run, actions) = home(vec![pc], stored);
    assert_eq!(card(&run, MINI).name, "Old name");
    assert_eq!(card(&run, MINI).os, i32::from(wire::Os::Linux));
    let mut said = welcome("Mac mini");
    said.host_os = wire::Os::Macos.into();
    watch(
        &mut run,
        MINI,
        watches(&actions)[0].1,
        WatchUpdate::Welcome(Box::new(said)),
    );
    assert_eq!(card(&run, MINI).name, "Mac mini");
    assert_eq!(card(&run, MINI).os, i32::from(wire::Os::Macos));
}

fn offline(last_seen_unix_s: i64) -> ui::machine_status::Status {
    ui::machine_status::Status::Offline(ui::machine_status::Offline { last_seen_unix_s })
}

#[test]
fn an_offline_card_says_when_tailscale_last_saw_the_computer() {
    let (mut run, _) = home(vec![mini()], known(&[(MINI, "Mac mini")]));
    let mut off = mini();
    off.online = false;
    off.last_seen_unix_s = Some(1_797_600_000);
    tailnet(&mut run, vec![off]);
    assert_eq!(card_status(&run, MINI), offline(1_797_600_000));
    assert_eq!(
        problem_of(card(&run, MINI).problem.as_ref()),
        Some(ui::problem::Problem::HostOffline(ui::problem::HostOffline {
            last_seen_unix_s: 1_797_600_000
        }))
    );
}

#[test]
fn an_offline_computer_tailscale_has_no_time_for_was_last_seen_at_an_unknown_time() {
    let mut off = mini();
    off.online = false;
    let (run, _) = home(vec![off], known(&[(MINI, "Mac mini")]));
    assert_eq!(card_status(&run, MINI), offline(0));
}

#[test]
fn a_computer_on_the_tailnet_that_cannot_be_reached_is_off_at_an_unknown_time() {
    let (mut run, actions) = home(vec![mini()], known(&[(MINI, "Mac mini")]));
    watch(&mut run, MINI, watches(&actions)[0].1, WatchUpdate::Closed);
    assert_eq!(card_status(&run, MINI), offline(0));
}

#[test]
fn the_app_hands_over_cards_unworded_for_the_publisher_to_word() {
    let mut off = mini();
    off.online = false;
    off.last_seen_unix_s = Some(1_797_600_000);
    let (mut run, mut actions) = home(vec![off], known(&[(MINI, "Mac mini")]));
    actions.extend(timed(run.advance(Duration::from_micros(EMIT_INTERVAL_US))));
    let shown = emitted(&actions);
    assert_eq!(
        shown.last().map(|state| state.machines[0].id.as_str()),
        Some(MINI)
    );
    assert!(
        shown
            .iter()
            .flat_map(|state| &state.machines)
            .all(|machine| machine.card.is_none())
    );
}

#[test]
fn the_announcement_of_a_computer_coming_online_carries_its_title() {
    let mut off = mini();
    off.online = false;
    let (mut run, _) = home(vec![off], known(&[(MINI, "Mac mini")]));
    send(&mut run, ui::intent::Intent::NotifyWhenOnline(MINI.to_owned()));
    let on = tailnet(&mut run, vec![mini()]);
    let titles: Vec<String> = on
        .iter()
        .filter_map(|action| match action {
            Action::Notify(notice) => Some(notice.title.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(titles, ["Mac mini is on"]);
}

#[test]
fn the_card_menu_offers_view_only_while_connectable() {
    let (run, _) = home(vec![mini()], known(&[(MINI, "Mac mini")]));
    let menu = card(&run, MINI).menu.unwrap_or_default();
    assert_eq!(
        menu.view_only.is_some(),
        card(&run, MINI).primary_action.is_some()
    );
    assert_eq!(menu.forget_host_key, None);
    assert_eq!(menu.forget_machine, None);
    let (off, _) = home(Vec::new(), known(&[(MINI, "Mac mini")]));
    assert_eq!(card(&off, MINI).menu.unwrap_or_default().view_only, None);
}

#[test]
fn the_card_menu_offers_to_forget_a_pinned_key_and_without_local_api_the_machine() {
    let mut stored = known(&[(MINI, "Mac mini")]);
    if let Some(record) = stored.hosts.hosts.get_mut(MINI) {
        record.pin = Some(Fingerprint([7; 32]));
    }
    let (run, _) = home(vec![mini()], stored.clone());
    assert_eq!(
        card(&run, MINI).menu.unwrap_or_default().forget_host_key,
        Some(intent(ui::intent::Intent::ForgetHostKey(MINI.to_owned())))
    );
    let (paired, _) = started(env(false, false), stored);
    assert_eq!(
        card(&paired, MINI).menu.unwrap_or_default().forget_machine,
        Some(intent(ui::intent::Intent::ForgetMachine(MINI.to_owned())))
    );
}
