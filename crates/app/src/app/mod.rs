mod compose;
mod directory;
mod intents;
mod node;
mod pairing;
mod slot;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use bytes::Bytes;
use openremote_auth::Fingerprint;
use openremote_proto::ipc::{HostStatus, app_message, hostd_message};
use openremote_proto::{StateMachine, ui, wire};
use openremote_store::Paths;
use openremote_tailnet::{Status, TailnetError};
use openremote_viewer::{Command, HostRecord, KnownHosts, ProbeOutcome, Problem, Update, WatchUpdate};

use self::directory::{Directory, Via};
use self::node::{Node, Reach};
use self::pairing::Attempt;
use self::slot::Slot;
use crate::Language;
use crate::diagnostics::Report;
use crate::discovery::Tailnet;
use crate::error::HostControlError;
use crate::platform::Device;
use crate::problem::{self, Kind};
use crate::settings::ViewerSettings;
use crate::surroundings::Surroundings;

pub(crate) const PRECONNECT_DWELL_US: u64 = 150_000;
pub(crate) const DISCOVERY_CACHE_US: u64 = 600_000_000;
pub(crate) const EMIT_INTERVAL_US: u64 = 16_667;
pub(crate) const RETRY_US: u64 = 5_000_000;
pub(crate) const MAX_PROBES: usize = 8;

pub(crate) struct Env {
    pub(crate) device: Device,
    pub(crate) language: Language,
    pub(crate) paths: Arc<dyn Paths>,
    pub(crate) local_api: bool,
    pub(crate) host: bool,
    pub(crate) surveys: bool,
}

impl fmt::Debug for Env {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Env")
            .field("device", &self.device)
            .field("language", &self.language)
            .field("local_api", &self.local_api)
            .field("host", &self.host)
            .field("surveys", &self.surveys)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Stored {
    pub(crate) settings: ViewerSettings,
    pub(crate) hosts: KnownHosts,
    pub(crate) thumbnails: BTreeSet<String>,
}

#[derive(Debug)]
pub(crate) enum Event {
    Start {
        failure: Option<String>,
    },
    Intent(ui::Intent),
    Tailnet(Box<Result<Status, TailnetError>>),
    TailnetChanged,
    TailnetWatchEnded,
    Probed {
        node: String,
        outcome: ProbeOutcome,
    },
    PairProbed {
        attempt: u64,
        outcome: ProbeOutcome,
    },
    Resolved {
        attempt: u64,
        addresses: Vec<IpAddr>,
    },
    Watch {
        node: String,
        watch: u64,
        update: WatchUpdate,
    },
    Session {
        id: u64,
        update: Update,
    },
    SessionStopped {
        id: u64,
        reason: &'static str,
    },
    HostConnected,
    HostGone(Option<HostControlError>),
    HostStatus(Box<HostStatus>),
    HostReply(Box<Result<hostd_message::Msg, HostControlError>>),
    Surveyed(Surroundings),
    ThumbnailSaved {
        node: String,
    },
    Failed(String),
    Timer,
}

impl Event {
    pub(crate) fn label(&self) -> &'static str {
        match self {
            Self::Start { .. } => "start",
            Self::Intent(intent) => intent.intent.as_ref().map_or("intent.empty", intent_label),
            Self::Tailnet(result) => {
                if result.is_ok() {
                    "tailnet.status"
                } else {
                    "tailnet.error"
                }
            }
            Self::TailnetChanged => "tailnet.changed",
            Self::TailnetWatchEnded => "tailnet.watch_ended",
            Self::Probed { .. } => "probe.done",
            Self::PairProbed { .. } => "pairing.probe_done",
            Self::Resolved { .. } => "pairing.resolved",
            Self::Watch { .. } => "watch.update",
            Self::Session { update, .. } => update_label(update),
            Self::SessionStopped { .. } => "session.stopped",
            Self::HostConnected => "host.connected",
            Self::HostGone(_) => "host.gone",
            Self::HostStatus(_) => "host.status",
            Self::HostReply(_) => "host.reply",
            Self::Surveyed(_) => "surveyed",
            Self::ThumbnailSaved { .. } => "thumbnail.saved",
            Self::Failed(_) => "failed",
            Self::Timer => "timer",
        }
    }
}

fn update_label(update: &Update) -> &'static str {
    match update {
        Update::Phase(_) => "session.phase",
        Update::Welcome(_) => "session.welcome",
        Update::Started { .. } => "session.started",
        Update::Stream(_) => "session.stream",
        Update::Displays(_) => "session.displays",
        Update::Notice(_) => "session.notice",
        Update::Cursor(_) => "session.cursor",
        Update::Stats(_) => "session.stats",
        Update::IncomingFiles(_) => "session.incoming_files",
        Update::Transfer(_) => "session.transfer",
        Update::Thumbnail(_) => "session.thumbnail",
        Update::Remember(_) => "session.remember",
        Update::Escape => "session.escape",
        Update::Directory(_) => "session.directory",
    }
}

fn intent_label(intent: &ui::intent::Intent) -> &'static str {
    use ui::intent::Intent;
    match intent {
        Intent::Visibility(_) => "intent.visibility",
        Intent::FocusMachine(_) => "intent.focus_machine",
        Intent::Connect(_) => "intent.connect",
        Intent::ConnectViewOnly(_) => "intent.connect_view_only",
        Intent::CancelConnect(_) => "intent.cancel_connect",
        Intent::TakeOver(_) => "intent.take_over",
        Intent::Disconnect(_) => "intent.disconnect",
        Intent::SwitchDisplay(_) => "intent.switch_display",
        Intent::SetFollowWindow(_) => "intent.set_follow_window",
        Intent::SetSeparateDisplay(_) => "intent.set_separate_display",
        Intent::SetFullKeyboard(_) => "intent.set_full_keyboard",
        Intent::SetKeyboardPrefs(_) => "intent.set_keyboard_prefs",
        Intent::SendCtrlAltDel(_) => "intent.send_ctrl_alt_del",
        Intent::SendFiles(_) => "intent.send_files",
        Intent::ReceiveFiles(_) => "intent.receive_files",
        Intent::PasteToRemote(_) => "intent.paste_to_remote",
        Intent::CopyGrant(_) => "intent.copy_grant",
        Intent::ForgetHostKey(_) => "intent.forget_host_key",
        Intent::NotifyWhenOnline(_) => "intent.notify_when_online",
        Intent::SetHostEnabled(_) => "intent.set_host_enabled",
        Intent::RunSetupStep(_) => "intent.run_setup_step",
        Intent::MarkSetupStepDone(_) => "intent.mark_setup_step_done",
        Intent::DecideApproval(_) => "intent.decide_approval",
        Intent::RemoveApprovedDevice(_) => "intent.remove_approved_device",
        Intent::EndRemoteSession(()) => "intent.end_remote_session",
        Intent::SetSettings(_) => "intent.set_settings",
        Intent::SetHostSettings(_) => "intent.set_host_settings",
        Intent::RetryDiscovery(()) => "intent.retry_discovery",
        Intent::CopyDiagnostics(()) => "intent.copy_diagnostics",
        Intent::OpenHelp(_) => "intent.open_help",
        Intent::CloseGuide(()) => "intent.close_guide",
        Intent::DismissSession(_) => "intent.dismiss_session",
        Intent::AnswerHostQuestion(_) => "intent.answer_host_question",
        Intent::Pair(_) => "intent.pair",
        Intent::AddMachineByName(_) => "intent.add_machine_by_name",
        Intent::ForgetMachine(_) => "intent.forget_machine",
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Action {
    Emit(Box<ui::AppState>),
    Reword,
    Survey,
    Notify(Box<ui::Notice>),
    OpenUrl(String),
    Cursor(Box<ui::CursorUpdate>),
    RefreshTailnet,
    WatchTailnet,
    Probe {
        node: String,
        address: SocketAddr,
        pin: Option<Fingerprint>,
        directory: bool,
    },
    PairProbe {
        attempt: u64,
        address: SocketAddr,
        pin: Option<Fingerprint>,
    },
    Resolve {
        attempt: u64,
        name: String,
    },
    Watch {
        node: String,
        watch: u64,
        address: SocketAddr,
        pin: Option<Fingerprint>,
    },
    StopWatch {
        node: String,
    },
    RequestDirectory {
        node: String,
    },
    HomeShown,
    HomeHidden,
    OpenSession {
        id: u64,
        record: Box<HostRecord>,
        address: SocketAddr,
    },
    Command {
        id: u64,
        command: Command,
    },
    CloseSession {
        id: u64,
    },
    ConnectHost,
    HostRequest(app_message::Msg),
    WriteClipboard(String),
    SaveSettings(Box<ViewerSettings>),
    SaveHosts(Box<KnownHosts>),
    SaveThumbnail {
        node: String,
        png: Bytes,
    },
    DeleteThumbnails(Vec<String>),
    CopyDiagnostics(Box<Report>),
}

#[derive(Debug)]
struct Focus {
    node: String,
    since_us: u64,
    preconnected: bool,
}

#[derive(Debug, Default)]
struct Retry {
    in_flight: bool,
    again: bool,
    at_us: Option<u64>,
}

#[derive(Debug)]
pub(crate) struct App {
    env: Env,
    settings: ViewerSettings,
    hosts: KnownHosts,
    tailnet_status: ui::TailnetStatus,
    tailnet_problem: Option<Kind>,
    tailnet: Tailnet,
    directory: Directory,
    pairing: Option<Attempt>,
    nodes: BTreeMap<String, Node>,
    slots: BTreeMap<u64, Slot>,
    visibility: ui::Visibility,
    focus: Option<Focus>,
    auto_preconnect: bool,
    host: Option<HostStatus>,
    host_problem: Option<Kind>,
    surroundings: Surroundings,
    guide: Option<String>,
    host_retry_us: Option<u64>,
    approvals: BTreeSet<Bytes>,
    screen_problem: Option<Kind>,
    notify: BTreeSet<String>,
    refresh: Retry,
    bus_retry_us: Option<u64>,
    next_id: u64,
    emitted: Option<ui::AppState>,
    emitted_us: Option<u64>,
    dirty: bool,
}

impl App {
    pub(crate) fn new(env: Env, stored: Stored) -> Self {
        let nodes = stored
            .thumbnails
            .into_iter()
            .map(|node| (node, Node::with_thumbnail()))
            .collect();
        Self {
            env,
            settings: stored.settings,
            hosts: stored.hosts,
            tailnet_status: ui::TailnetStatus::Unspecified,
            tailnet_problem: None,
            tailnet: Tailnet::default(),
            directory: Directory::default(),
            pairing: None,
            nodes,
            slots: BTreeMap::new(),
            visibility: ui::Visibility::default(),
            focus: None,
            auto_preconnect: false,
            host: None,
            host_problem: None,
            surroundings: Surroundings::default(),
            guide: None,
            host_retry_us: None,
            approvals: BTreeSet::new(),
            screen_problem: None,
            notify: BTreeSet::new(),
            refresh: Retry::default(),
            bus_retry_us: None,
            next_id: 1,
            emitted: None,
            emitted_us: None,
            dirty: true,
        }
    }

    pub(crate) fn language(&self) -> Language {
        self.env.language
    }

    fn last_seen(&self, id: &str) -> i64 {
        self.tailnet
            .peers
            .get(id)
            .and_then(|peer| peer.last_seen_unix_s)
            .unwrap_or_default()
    }

    fn take_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn start(&mut self, failure: Option<String>, out: &mut Vec<Action>) {
        if let Some(id) = failure {
            self.screen_problem = Some(Kind::Unexpected(id));
        }
        self.survey(out);
        if self.env.local_api {
            self.refresh_tailnet(out);
            out.push(Action::WatchTailnet);
        } else {
            self.tailnet_status = ui::TailnetStatus::Unavailable;
        }
        if self.env.host {
            out.push(Action::ConnectHost);
        }
    }

    fn survey(&self, out: &mut Vec<Action>) {
        if self.env.surveys {
            out.push(Action::Survey);
        }
    }

    fn refresh_tailnet(&mut self, out: &mut Vec<Action>) {
        if !self.env.local_api {
            return;
        }
        if self.refresh.in_flight {
            self.refresh.again = true;
        } else {
            self.refresh.in_flight = true;
            self.refresh.at_us = None;
            out.push(Action::RefreshTailnet);
        }
    }

    fn tailnet_result(&mut self, now_us: u64, result: Result<Status, TailnetError>, out: &mut Vec<Action>) {
        self.refresh.in_flight = false;
        match result {
            Ok(status) => {
                self.tailnet_status = ui::TailnetStatus::Ready;
                self.tailnet_problem = None;
                self.tailnet_changed(Tailnet::from_status(&status), out);
            }
            Err(error) => {
                let (status, kind) = problem::tailnet(&error);
                self.tailnet_status = status;
                self.tailnet_problem = Some(kind);
                self.tailnet_changed(Tailnet::default(), out);
                self.refresh.at_us = Some(now_us + RETRY_US);
            }
        }
        if std::mem::take(&mut self.refresh.again) {
            self.refresh_tailnet(out);
        }
    }

    fn tailnet_changed(&mut self, next: Tailnet, out: &mut Vec<Action>) {
        for (id, peer) in &next.peers {
            if peer.online && !self.tailnet.online(id) {
                self.nodes.entry(id.clone()).or_default().came_online();
                self.announce(id, Some(&peer.name), out);
            }
        }
        let gone: Vec<String> = self
            .nodes
            .iter()
            .filter(|(id, node)| node.watch.is_some() && !next.online(id))
            .map(|(id, _)| id.clone())
            .collect();
        for id in gone {
            if let Some(node) = self.nodes.get_mut(&id) {
                node.went_offline();
            }
            out.push(Action::StopWatch { node: id });
        }
        for (id, slot) in &mut self.slots {
            let route = next.peers.get(&slot.node).and_then(|peer| peer.route);
            if let Some(route) = route
                && slot.route != Some(route)
            {
                slot.route = Some(route);
                out.push(Action::Command {
                    id: *id,
                    command: Command::Path(route),
                });
            }
        }
        self.tailnet = next;
    }

    fn announce(&mut self, node: &str, fallback: Option<&str>, out: &mut Vec<Action>) {
        if self.notify.remove(node) {
            out.push(notify(
                self.env.language,
                ui::notice::Notice::MachineOnline(ui::notice::MachineOnline {
                    machine: node.to_owned(),
                    name: self.name_of(node, fallback),
                }),
            ));
        }
    }

    fn name_of(&self, node: &str, fallback: Option<&str>) -> String {
        let welcome = self
            .nodes
            .get(node)
            .and_then(|live| live.welcome.as_ref())
            .map(|welcome| welcome.host_name.as_str());
        let record = self.hosts.hosts.get(node).map(|record| record.name.as_str());
        let peer = self.tailnet.peers.get(node).map(|peer| peer.name.as_str());
        [welcome, record, peer, fallback]
            .into_iter()
            .flatten()
            .find(|name| !name.is_empty())
            .unwrap_or(node)
            .to_owned()
    }

    fn remember(&mut self, record: HostRecord, out: &mut Vec<Action>) {
        if self.hosts.hosts.get(&record.node_id) != Some(&record) {
            self.hosts.remember(record);
            out.push(Action::SaveHosts(Box::new(self.hosts.clone())));
        }
    }

    fn welcomed(
        &mut self,
        node: &str,
        welcome: wire::Welcome,
        mut record: HostRecord,
        out: &mut Vec<Action>,
    ) {
        record.name.clone_from(&welcome.host_name);
        record.os = welcome.host_os;
        record.conditions.clone_from(&welcome.conditions);
        record.biometric_required = welcome.biometric_required;
        self.remember(record, out);
        self.sync_roster(out);
        let live = self.nodes.entry(node.to_owned()).or_default();
        live.reach = Reach::Reachable;
        live.welcome = Some(Box::new(welcome));
        self.announce(node, None, out);
    }

    fn identified(&self, node: &str, welcome: &wire::Welcome) -> bool {
        self.env.local_api || welcome.stable_node_id == node
    }

    fn remember_conditions(&mut self, node: &str, conditions: &[i32], out: &mut Vec<Action>) {
        if let Some(record) = self.hosts.hosts.get(node)
            && record.conditions != conditions
        {
            let mut record = record.clone();
            record.conditions = conditions.to_vec();
            self.remember(record, out);
        }
    }

    fn save_settings(&self, out: &mut Vec<Action>) {
        out.push(Action::SaveSettings(Box::new(self.settings.clone())));
    }

    fn probed(&mut self, now_us: u64, node: &str, outcome: ProbeOutcome, out: &mut Vec<Action>) {
        let live = self.nodes.entry(node.to_owned()).or_default();
        live.probing = false;
        live.probed_us = Some(now_us);
        let (reach, directory) = match outcome {
            ProbeOutcome::Found {
                welcome,
                directory,
                fingerprint,
            } if self.identified(node, &welcome) => {
                let mut record = self.hosts.record(node);
                record.pin = record.pin.or(fingerprint);
                record.address = self.address_of(node).or(record.address);
                self.welcomed(node, *welcome, record, out);
                (Reach::Reachable, directory)
            }
            ProbeOutcome::Found { .. } => (Reach::Rejected(Problem::HostKeyChanged), None),
            ProbeOutcome::Rejected(problem) => (Reach::from_problem(problem), None),
            ProbeOutcome::Unreachable => (Reach::Unreachable, None),
        };
        self.nodes.entry(node.to_owned()).or_default().reach = reach;
        if self.directory.asking(node, Via::Probe) {
            self.directory.answered(now_us, node, directory);
        }
    }

    fn address_of(&self, node: &str) -> Option<IpAddr> {
        self.tailnet
            .peers
            .get(node)
            .and_then(|peer| peer.address)
            .map(|address| address.ip())
    }

    fn watched(&mut self, now_us: u64, node: String, watch: u64, update: WatchUpdate, out: &mut Vec<Action>) {
        let home_visible = self.visibility.home_visible;
        let update = match update {
            WatchUpdate::Welcome(welcome) if !self.identified(&node, &welcome) => {
                WatchUpdate::Rejected(Problem::HostKeyChanged)
            }
            update => update,
        };
        let Some(live) = self.nodes.get_mut(&node).filter(|live| live.watch == Some(watch)) else {
            return;
        };
        match update {
            WatchUpdate::Welcome(welcome) => {
                live.welcomed_watch = Some(watch);
                live.presence = welcome.busy.clone().map(|busy| wire::Presence {
                    busy: Some(busy),
                    conditions: welcome.conditions.clone(),
                    input_seq: 0,
                });
                let record = self.hosts.record(&node);
                self.welcomed(&node, *welcome, record, out);
            }
            WatchUpdate::Presence(presence) => {
                let conditions = presence.conditions.clone();
                live.presence = Some(presence);
                self.remember_conditions(&node, &conditions, out);
            }
            WatchUpdate::Directory(directory) => {
                if self.directory.asking(&node, Via::Watch(watch)) {
                    self.directory.answered(now_us, &node, directory);
                }
            }
            WatchUpdate::Rejected(problem) => {
                live.watch = None;
                live.presence = None;
                live.reach = Reach::from_problem(problem);
                live.probed_us = Some(now_us);
                out.push(Action::StopWatch { node });
            }
            WatchUpdate::Closed => {
                live.watch = None;
                live.presence = None;
                if home_visible && !matches!(live.reach, Reach::Rejected(_)) {
                    live.reach = Reach::Unreachable;
                    live.probed_us = Some(now_us);
                }
            }
        }
    }

    fn roster_ready(&self) -> bool {
        self.tailnet_status == ui::TailnetStatus::Ready || !self.env.local_api
    }

    fn sync_roster(&mut self, out: &mut Vec<Action>) {
        if !self.env.local_api {
            let roster = Tailnet::from_roster(&self.hosts, &self.directory.entries);
            if roster != self.tailnet {
                self.tailnet_changed(roster, out);
            }
        }
    }

    fn ask_directory(&mut self, now_us: u64, out: &mut Vec<Action>) {
        self.abandon_lost_directory_ask(now_us);
        if self.env.local_api || !self.visibility.home_visible || !self.directory.due(now_us) {
            return;
        }
        let sources = self.directory_sources();
        if sources.is_empty() {
            if self.directory.tried() {
                self.directory.settle(now_us);
            }
            return;
        }
        let open = sources.iter().find_map(|&(node, _)| {
            self.open_connection(node)
                .map(|(via, action)| (node.to_owned(), via, action))
        });
        if let Some((node, via, action)) = open {
            self.directory.ask(&node, via);
            out.push(action);
            return;
        }
        let idle = sources
            .into_iter()
            .find(|(node, _)| !self.nodes.get(*node).is_some_and(|live| live.probing));
        let Some((node, address)) = idle.map(|(node, address)| (node.to_owned(), address)) else {
            return;
        };
        self.nodes.entry(node.clone()).or_default().probing = true;
        self.directory.ask(&node, Via::Probe);
        out.push(Action::Probe {
            pin: self.hosts.hosts.get(&node).and_then(|record| record.pin),
            node,
            address,
            directory: true,
        });
    }

    fn open_connection(&self, node: &str) -> Option<(Via, Action)> {
        if let Some(watch) = self.nodes.get(node).and_then(Node::open_watch) {
            let action = Action::RequestDirectory {
                node: node.to_owned(),
            };
            return Some((Via::Watch(watch), action));
        }
        self.slots
            .iter()
            .find(|(_, slot)| slot.node == node && slot.welcomed())
            .map(|(&id, _)| {
                let action = Action::Command {
                    id,
                    command: Command::RequestDirectory,
                };
                (Via::Session(id), action)
            })
    }

    fn abandon_lost_directory_ask(&mut self, now_us: u64) {
        let Some((node, via)) = self.directory.pending() else {
            return;
        };
        let open = match via {
            Via::Probe => true,
            Via::Watch(watch) => self.nodes.get(node).and_then(Node::open_watch) == Some(watch),
            Via::Session(id) => self
                .slots
                .get(&id)
                .is_some_and(|slot| slot.node == node && slot.welcomed()),
        };
        if !open {
            let node = node.to_owned();
            self.directory.answered(now_us, &node, None);
        }
    }

    fn directory_sources(&self) -> Vec<(&str, SocketAddr)> {
        let mut sources: Vec<(u8, usize, &str, SocketAddr)> = self
            .tailnet
            .peers
            .iter()
            .filter(|(id, peer)| {
                peer.online && self.hosts.hosts.contains_key(*id) && !self.directory.asked(id)
            })
            .filter_map(|(id, peer)| {
                let rank = match self.nodes.get(id).map(|live| &live.reach) {
                    Some(Reach::Reachable) => 0,
                    Some(Reach::Unknown) | None => 1,
                    Some(Reach::Unreachable) => 2,
                    Some(Reach::Rejected(_)) => return None,
                };
                Some((rank, self.settings.recency(id), id.as_str(), peer.address?))
            })
            .collect();
        sources.sort_unstable();
        sources
            .into_iter()
            .map(|(_, _, node, address)| (node, address))
            .collect()
    }

    fn discover(&mut self, now_us: u64, out: &mut Vec<Action>) {
        if !self.visibility.home_visible || !self.roster_ready() {
            return;
        }
        let mut probing = self.nodes.values().filter(|live| live.probing).count();
        for (id, peer) in &self.tailnet.peers {
            let Some(address) = peer.address.filter(|_| peer.online) else {
                continue;
            };
            let known = self.hosts.hosts.get(id);
            let live = self.nodes.entry(id.clone()).or_default();
            let card = known.is_some() || live.welcome.is_some();
            let pin = known.and_then(|record| record.pin);
            if live.should_watch(card) {
                let watch = self.next_id;
                self.next_id += 1;
                live.watch = Some(watch);
                out.push(Action::Watch {
                    node: id.clone(),
                    watch,
                    address,
                    pin,
                });
            } else if probing < MAX_PROBES && live.should_probe(card, now_us) {
                probing += 1;
                live.probing = true;
                out.push(Action::Probe {
                    node: id.clone(),
                    address,
                    pin,
                    directory: false,
                });
            }
        }
    }

    fn probe_deadline(&self) -> Option<u64> {
        if !self.visibility.home_visible || !self.roster_ready() {
            return None;
        }
        self.tailnet
            .peers
            .iter()
            .filter(|(_, peer)| peer.online && peer.address.is_some())
            .filter_map(|(id, _)| self.nodes.get(id))
            .filter(|live| live.watch.is_none() && !live.probing)
            .filter_map(|live| live.probed_us)
            .map(|at| at + DISCOVERY_CACHE_US)
            .min()
    }

    fn directory_deadline(&self) -> Option<u64> {
        if self.env.local_api || !self.visibility.home_visible {
            return None;
        }
        self.directory.deadline()
    }

    fn host_status(&mut self, status: HostStatus, out: &mut Vec<Action>) {
        let keys: BTreeSet<Bytes> = status
            .approval_requests
            .iter()
            .map(|request| request.key_sha256.clone())
            .collect();
        for request in &status.approval_requests {
            if !self.approvals.contains(&request.key_sha256) {
                out.push(notify(
                    self.env.language,
                    ui::notice::Notice::ApprovalRequested(request.clone()),
                ));
            }
        }
        self.approvals = keys;
        self.survey(out);
        self.host = Some(status);
    }

    fn host_reply(&mut self, reply: Result<hostd_message::Msg, HostControlError>, out: &mut Vec<Action>) {
        match reply {
            Ok(hostd_message::Msg::Status(status)) => {
                self.host_problem = None;
                self.host_status(status, out);
            }
            Ok(reply) => self.host_problem = problem::host_reply(&reply),
            Err(error) => self.host_problem = problem::host_error(&error),
        }
    }

    fn host_gone(&mut self, now_us: u64, error: Option<&HostControlError>) {
        self.host = None;
        self.approvals.clear();
        if let Some(kind) = error.and_then(problem::host_error) {
            self.host_problem = Some(kind);
        }
        if !matches!(error, Some(HostControlError::AlreadyStarted)) {
            self.host_retry_us = Some(now_us + RETRY_US);
        }
    }

    fn timers(&mut self, now_us: u64, out: &mut Vec<Action>) {
        let dwelt = self
            .focus
            .as_ref()
            .filter(|focus| !focus.preconnected && now_us >= focus.since_us + PRECONNECT_DWELL_US)
            .map(|focus| focus.node.clone());
        if let Some(node) = dwelt {
            if let Some(focus) = self.focus.as_mut() {
                focus.preconnected = true;
            }
            self.preconnect(&node, out);
        }
        if self.refresh.at_us.is_some_and(|at| now_us >= at) {
            self.refresh_tailnet(out);
        }
        if self.bus_retry_us.is_some_and(|at| now_us >= at) {
            self.bus_retry_us = None;
            out.push(Action::WatchTailnet);
        }
        if self.host_retry_us.is_some_and(|at| now_us >= at) {
            self.host_retry_us = None;
            out.push(Action::ConnectHost);
        }
    }

    fn flush(&mut self, now_us: u64, out: &mut Vec<Action>) {
        if !self.dirty || self.emitted_us.is_some_and(|at| now_us < at + EMIT_INTERVAL_US) {
            return;
        }
        self.dirty = false;
        let state = self.snapshot();
        if self.emitted.as_ref() != Some(&state) {
            self.emitted = Some(state.clone());
            self.emitted_us = Some(now_us);
            out.push(Action::Emit(Box::new(state)));
        }
    }

    pub(crate) fn report(&self) -> Report {
        Report {
            app_version: self.env.device.app_version.clone(),
            os: self.env.device.os,
            decode_caps: self.env.device.decode_caps.clone(),
            tailnet: self.tailnet().0,
            problem: self.screen_problem().map(|kind| remedy_key(&kind)),
            machines: self.cards().len(),
            hidden: self.hidden().len(),
            sessions: self
                .slots
                .iter()
                .map(|(id, slot)| (*id, slot.label(), slot.path()))
                .collect(),
            host: self
                .host
                .as_ref()
                .map(|host| (host.enabled, host.readiness, host.backend)),
        }
    }

    fn tailnet(&self) -> (ui::TailnetStatus, Option<Kind>) {
        let installed = self.surroundings.tailscale_app_url.is_some();
        if installed && self.tailnet_status == ui::TailnetStatus::NotInstalled {
            return (ui::TailnetStatus::Stopped, Some(Kind::TailscaleStopped(())));
        }
        (self.tailnet_status, self.tailnet_problem.clone())
    }

    fn screen_problem(&self) -> Option<Kind> {
        self.tailnet()
            .1
            .or_else(|| self.screen_problem.clone())
            .or_else(|| self.host_problem.clone())
    }
}

fn notify(language: Language, kind: ui::notice::Notice) -> Action {
    let mut notice = crate::notice::notice(kind);
    openremote_text::present_notice(&mut notice, language);
    Action::Notify(Box::new(notice))
}

fn remedy_key(kind: &Kind) -> String {
    openremote_text::problem_key(kind).to_owned()
}

impl StateMachine for App {
    type Event = Event;
    type Action = Action;

    fn handle(&mut self, now_us: u64, event: Event, out: &mut Vec<Action>) {
        if !matches!(
            event,
            Event::Timer
                | Event::Session {
                    update: Update::Cursor(_),
                    ..
                }
        ) {
            self.dirty = true;
        }
        match event {
            Event::Start { failure } => self.start(failure, out),
            Event::Intent(intent) => self.intent(now_us, intent, out),
            Event::Tailnet(result) => self.tailnet_result(now_us, *result, out),
            Event::TailnetChanged => self.refresh_tailnet(out),
            Event::TailnetWatchEnded => self.bus_retry_us = Some(now_us + RETRY_US),
            Event::Probed { node, outcome } => self.probed(now_us, &node, outcome, out),
            Event::PairProbed { attempt, outcome } => self.pair_probed(now_us, attempt, outcome, out),
            Event::Resolved { attempt, addresses } => self.resolved(attempt, &addresses, out),
            Event::Watch { node, watch, update } => self.watched(now_us, node, watch, update, out),
            Event::Session { id, update } => self.session_update(now_us, id, update, out),
            Event::SessionStopped { id, reason } => self.session_stopped(id, reason, out),
            Event::HostConnected => self.host_retry_us = None,
            Event::HostGone(error) => self.host_gone(now_us, error.as_ref()),
            Event::HostStatus(status) => self.host_status(*status, out),
            Event::HostReply(reply) => self.host_reply(*reply, out),
            Event::Surveyed(surroundings) => self.surroundings = surroundings,
            Event::ThumbnailSaved { node } => self.nodes.entry(node).or_default().thumbnail += 1,
            Event::Failed(id) => self.screen_problem = Some(Kind::Unexpected(id)),
            Event::Timer => self.timers(now_us, out),
        }
        self.sync_roster(out);
        self.ask_directory(now_us, out);
        self.discover(now_us, out);
        self.preconnect_single(out);
        self.flush(now_us, out);
    }

    fn next_deadline(&self) -> Option<u64> {
        let dwell = self
            .focus
            .as_ref()
            .filter(|focus| !focus.preconnected)
            .map(|focus| focus.since_us + PRECONNECT_DWELL_US);
        let emit = self
            .emitted_us
            .filter(|_| self.dirty)
            .map(|at| at + EMIT_INTERVAL_US);
        [
            dwell,
            emit,
            self.refresh.at_us,
            self.bus_retry_us,
            self.host_retry_us,
            self.probe_deadline(),
            self.directory_deadline(),
        ]
        .into_iter()
        .flatten()
        .min()
    }
}
