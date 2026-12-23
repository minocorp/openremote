use std::collections::BTreeSet;

use openremote_auth::deny_hint;
use openremote_media::HostCondition;
use openremote_proto::{known, ui, wire};
use openremote_tailnet::Route;
use openremote_viewer::{
    EndCause, HostRecord, KeyboardPrefs, KnownHosts, Phase, StatsSample, TransferProgress,
};

use super::App;
use super::node::Reach;
use super::slot::Slot;
use crate::problem::{self, Kind};
use crate::remedy::{self, Subject, intent};
use crate::setup::setup;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    Online,
    Checking,
    Offline,
}

impl App {
    pub(super) fn snapshot(&self) -> ui::AppState {
        ui::AppState {
            tailnet: self.tailnet_status.into(),
            machines: self.cards(),
            hidden_machines: self.hidden(),
            sessions: self.sessions(),
            host: self.host.clone(),
            settings: Some(self.settings.view()),
            problem: self
                .screen_problem()
                .map(|kind| remedy::problem(kind, &Subject::SCREEN)),
            setup: self.host.as_ref().map(|host| {
                setup(
                    host,
                    self.settings.host_question_answered,
                    self.surroundings.input_access(),
                    |step| self.settings.marked(step),
                )
            }),
            pairing: (!self.env.local_api).then(|| self.pairing_view()),
            language: self.env.language.code().to_owned(),
            guide: self.guide.clone().map(|key| ui::Guide {
                key,
                ..ui::Guide::default()
            }),
            ..ui::AppState::default()
        }
    }

    pub(super) fn card_ids(&self) -> Vec<String> {
        let mut ids: BTreeSet<&String> = self.hosts.hosts.keys().collect();
        ids.extend(
            self.nodes
                .iter()
                .filter(|(_, live)| live.welcome.is_some())
                .map(|(id, _)| id),
        );
        ids.into_iter()
            .filter(|id| !self.nodes.get(*id).is_some_and(|live| live.reach.hidden()))
            .cloned()
            .collect()
    }

    pub(super) fn cards(&self) -> Vec<ui::Machine> {
        let mut cards: Vec<(bool, usize, ui::Machine)> = self
            .card_ids()
            .iter()
            .map(|id| {
                let (status, machine) = self.machine(id);
                (status != Status::Online, self.settings.recency(id), machine)
            })
            .collect();
        cards.sort_by(|a, b| (a.0, a.1, &a.2.name, &a.2.id).cmp(&(b.0, b.1, &b.2.name, &b.2.id)));
        cards.into_iter().map(|(_, _, machine)| machine).collect()
    }

    pub(super) fn pressable(&self, id: &str) -> bool {
        self.machine(id).1.primary_action.is_some()
    }

    fn machine(&self, id: &str) -> (Status, ui::Machine) {
        let live = self.nodes.get(id);
        let record = self.hosts.hosts.get(id);
        let presence = live.and_then(|live| live.presence.as_ref());
        let status = self.status(id);
        let conditions: Vec<HostCondition> = presence.map_or_else(
            || record.map_or_default(HostRecord::conditions),
            |presence| known(&presence.conditions),
        );
        let busy = presence.and_then(|presence| presence.busy.clone());
        let kind = self.card_problem(id, status, &conditions, busy.as_ref());
        let connectable = kind.is_none() && status != Status::Offline;
        let os = self.os_of(id);
        let subject = Subject {
            machine: id,
            os,
            ended: None,
            pinned: record.and_then(|record| record.pin.as_ref()),
            retry: None,
        };
        let thumbnail = if self.settings.save_last_screen {
            live.map_or(0, |live| live.thumbnail)
        } else {
            0
        };
        let machine = ui::Machine {
            id: id.to_owned(),
            name: self.name_of(id, None),
            os: os.into(),
            status: Some(ui::MachineStatus {
                status: Some(self.status_view(id, status)),
            }),
            thumbnail_path: if thumbnail > 0 {
                KnownHosts::thumbnail_path(&*self.env.paths, id)
                    .to_string_lossy()
                    .into_owned()
            } else {
                String::new()
            },
            thumbnail_version: thumbnail,
            busy,
            input_pulse: presence.map_or(0, |presence| presence.input_seq),
            primary_action: connectable.then(|| intent(ui::intent::Intent::Connect(id.to_owned()))),
            problem: kind.map(|kind| remedy::problem(kind, &subject)),
            menu: Some(self.card_menu(id, record, connectable)),
            ending: self.card_ending(id, &subject),
            ..ui::Machine::default()
        };
        (status, machine)
    }

    fn card_ending(&self, node: &str, subject: &Subject<'_>) -> Option<ui::CardEnding> {
        self.slots
            .iter()
            .filter(|(_, slot)| slot.node == node)
            .find_map(|(&id, slot)| {
                Some(ui::CardEnding {
                    cause: Some(self.end_view(id, slot, slot.ending()?, subject)),
                    dismiss: Some(intent(ui::intent::Intent::DismissSession(id))),
                })
            })
    }

    fn card_menu(&self, id: &str, record: Option<&HostRecord>, connectable: bool) -> ui::CardMenu {
        let node = || id.to_owned();
        ui::CardMenu {
            view_only: connectable.then(|| intent(ui::intent::Intent::ConnectViewOnly(node()))),
            forget_host_key: record
                .and_then(|record| record.pin.as_ref())
                .map(|_| intent(ui::intent::Intent::ForgetHostKey(node()))),
            forget_machine: (!self.env.local_api && record.is_some())
                .then(|| intent(ui::intent::Intent::ForgetMachine(node()))),
        }
    }

    fn status(&self, id: &str) -> Status {
        if !self.tailnet.online(id) {
            return Status::Offline;
        }
        match self.nodes.get(id).map(|live| &live.reach) {
            Some(Reach::Reachable | Reach::Rejected(_)) => Status::Online,
            Some(Reach::Unreachable) => Status::Offline,
            Some(Reach::Unknown) | None => Status::Checking,
        }
    }

    fn status_view(&self, id: &str, status: Status) -> ui::machine_status::Status {
        match status {
            Status::Online => ui::machine_status::Status::Online(ui::machine_status::Online {
                path: path_view(self.tailnet.peers.get(id).and_then(|peer| peer.route)).into(),
                rtt_ms: self
                    .slots
                    .values()
                    .filter(|slot| slot.alive && slot.node == id)
                    .find_map(|slot| slot.stats)
                    .map_or(0, |stats| millis(stats.rtt_us)),
            }),
            Status::Checking => ui::machine_status::Status::Checking(()),
            Status::Offline => ui::machine_status::Status::Offline(ui::machine_status::Offline {
                last_seen_unix_s: self.last_seen(id),
            }),
        }
    }

    fn card_problem(
        &self,
        id: &str,
        status: Status,
        conditions: &[HostCondition],
        busy: Option<&wire::Busy>,
    ) -> Option<Kind> {
        if status == Status::Offline {
            return Some(problem::offline(conditions, self.last_seen(id)));
        }
        if let Some(Reach::Rejected(rejected)) = self.nodes.get(id).map(|live| &live.reach) {
            return Some(problem::classify(rejected.clone(), || self.hint(id)));
        }
        if let Some(busy) = busy.filter(|busy| !busy.can_take_over) {
            return Some(Kind::HostBusy(busy.clone()));
        }
        problem::card(conditions)
    }

    pub(super) fn os_of(&self, id: &str) -> wire::Os {
        let welcome = self
            .nodes
            .get(id)
            .and_then(|live| live.welcome.as_ref())
            .map(|welcome| welcome.host_os);
        let record = self.hosts.hosts.get(id).map(|record| record.os);
        [welcome, record]
            .into_iter()
            .flatten()
            .filter_map(|os| wire::Os::try_from(os).ok())
            .find(|&os| os != wire::Os::Unspecified)
            .or_else(|| self.tailnet.peers.get(id).map(|peer| peer.os))
            .unwrap_or(wire::Os::Unspecified)
    }

    pub(super) fn hint(&self, id: &str) -> ui::DenyHint {
        problem::hint(deny_hint(
            self.tailnet.me.as_ref(),
            self.tailnet.peers.get(id).map(|peer| &peer.owner),
        ))
    }

    pub(super) fn hidden(&self) -> Vec<ui::HiddenMachine> {
        self.nodes
            .iter()
            .filter(|(_, live)| live.reach.hidden())
            .map(|(id, _)| self.hidden_machine(id))
            .collect()
    }

    fn hidden_machine(&self, id: &str) -> ui::HiddenMachine {
        let os = self.os_of(id);
        let hint = self.hint(id);
        let subject = Subject {
            machine: id,
            os,
            ..Subject::SCREEN
        };
        ui::HiddenMachine {
            id: id.to_owned(),
            name: self.name_of(id, None),
            os: os.into(),
            remedy: Some(remedy::for_problem(&Kind::NotAllowed(hint.clone()), &subject)),
            hint: Some(hint),
            ..ui::HiddenMachine::default()
        }
    }

    fn sessions(&self) -> Vec<ui::SessionView> {
        self.slots
            .iter()
            .filter(|(_, slot)| slot.windowed())
            .map(|(&id, slot)| self.session_view(id, slot))
            .collect()
    }

    fn session_view(&self, id: u64, slot: &Slot) -> ui::SessionView {
        let record = self.hosts.record(&slot.node);
        let os = self.os_of(&slot.node);
        let path = slot.path();
        let subject = Subject {
            machine: &slot.node,
            os,
            ended: None,
            pinned: record.pin.as_ref(),
            retry: None,
        };
        let notice = slot
            .notice
            .clone()
            .map(|notice| problem::classify(notice, problem::unknown_hint))
            .or_else(|| (path == Some(Route::Derp)).then_some(Kind::Relayed(())));
        ui::SessionView {
            id,
            machine: slot.node.clone(),
            phase: phase_view(&slot.phase).map(|phase| ui::SessionPhase { phase: Some(phase) }),
            role: slot.role.into(),
            displays: slot.displays.clone(),
            active_display: slot
                .stream
                .as_ref()
                .map_or(record.last_display, |stream| stream.display_id),
            path: path_view(path).into(),
            notice: notice.map(|kind| remedy::problem(kind, &subject)),
            incoming_files: slot.incoming.clone(),
            transfers: slot.transfers.iter().map(transfer_view).collect(),
            keyboard: Some(keyboard_view(record.keyboard_for(self.env.device.os))),
            full_keyboard: slot.full_keyboard,
            stats: slot.stats.map(|stats| stats_view(stats, slot.stream.as_ref())),
            ctrl_alt_del: offers_ctrl_alt_del(os, slot.role),
            close: Some(close_intent(id, &slot.phase)),
            capture: capture(slot).into(),
            ..ui::SessionView::default()
        }
    }

    fn end_view(&self, id: u64, slot: &Slot, cause: &EndCause, subject: &Subject<'_>) -> ui::EndCause {
        let ended = Subject {
            ended: Some(id),
            ..*subject
        };
        match cause {
            EndCause::Problem(ended_by) => {
                let problem = remedy::problem(
                    problem::classify(ended_by.clone(), || self.hint(&slot.node)),
                    &ended,
                );
                ui::EndCause {
                    remedy: problem.remedy.clone(),
                    cause: Some(ui::end_cause::Cause::Problem(problem)),
                    by_device: String::new(),
                    ..ui::EndCause::default()
                }
            }
            EndCause::Reason { reason, by_device } => ui::EndCause {
                cause: Some(ui::end_cause::Cause::Reason((*reason).into())),
                by_device: by_device.clone(),
                remedy: remedy::for_reason(*reason, &ended),
                ..ui::EndCause::default()
            },
        }
    }
}

fn phase_view(phase: &Phase) -> Option<ui::session_phase::Phase> {
    use ui::session_phase::Phase as View;
    Some(match phase {
        Phase::Starting => View::Starting(()),
        Phase::Authenticating => View::Authenticating(()),
        Phase::AwaitingApproval { code } => {
            View::AwaitingApproval(ui::session_phase::AwaitingApproval { code: code.clone() })
        }
        Phase::AwaitingTakeOver { busy } => View::AwaitingTakeOver(busy.clone()),
        Phase::Streaming => View::Streaming(()),
        Phase::Reconnecting => View::Reconnecting(()),
        Phase::Idle { .. } | Phase::Preconnecting | Phase::Ready | Phase::Ended(_) => return None,
    })
}

fn close_intent(id: u64, phase: &Phase) -> ui::Intent {
    intent(if matches!(phase, Phase::Streaming | Phase::Reconnecting) {
        ui::intent::Intent::Disconnect(id)
    } else {
        ui::intent::Intent::CancelConnect(id)
    })
}

fn capture(slot: &Slot) -> ui::InputCapture {
    match (&slot.phase, slot.role, slot.full_keyboard) {
        (Phase::Streaming, wire::Role::Control, true) => ui::InputCapture::FullKeyboard,
        (Phase::Streaming, wire::Role::Control, false) => ui::InputCapture::Window,
        _ => ui::InputCapture::Unspecified,
    }
}

fn millis(us: u64) -> u32 {
    u32::try_from(us / 1_000).unwrap_or(u32::MAX)
}

pub(super) fn path_view(route: Option<Route>) -> ui::Path {
    match route {
        Some(Route::Direct) => ui::Path::Direct,
        Some(Route::PeerRelay) => ui::Path::PeerRelay,
        Some(Route::Derp) => ui::Path::Derp,
        None => ui::Path::Unspecified,
    }
}

fn transfer_view(transfer: &TransferProgress) -> ui::Transfer {
    ui::Transfer {
        id: transfer.id,
        incoming: transfer.incoming,
        name: transfer.name.clone(),
        done_bytes: transfer.done_bytes,
        total_bytes: transfer.total_bytes,
        refusal: transfer.refusal.map_or(0, i32::from),
        ..ui::Transfer::default()
    }
}

fn offers_ctrl_alt_del(host_os: wire::Os, role: wire::Role) -> bool {
    host_os == wire::Os::Windows && role != wire::Role::View
}

fn keyboard_view(prefs: KeyboardPrefs) -> ui::KeyboardPrefs {
    ui::KeyboardPrefs {
        swap_command_control: prefs.swap_command_control,
        caps_lock_switches_input: prefs.caps_lock_switches_input,
    }
}

fn stats_view(sample: StatsSample, stream: Option<&wire::StreamStarted>) -> ui::SessionStats {
    ui::SessionStats {
        rtt_ms: millis(sample.rtt_us),
        path: path_view(sample.path).into(),
        bitrate_bps: sample.bitrate_bps,
        fps: sample.fps,
        loss_permille: sample.loss_permille,
        codec: stream.map_or(0, |stream| stream.codec),
        pixel_size: stream.and_then(|stream| stream.pixel_size),
        latency: sample.latency.map(|latency| ui::LatencySplit {
            host_us: latency.host_us,
            network_us: latency.network_us,
            decode_us: latency.decode_us,
            present_us: latency.present_us,
        }),
    }
}
