use std::path::PathBuf;

use openremote_media::{ClipboardData, Role};
use openremote_proto::ipc::{self, SetupStep, app_message};
use openremote_proto::{WireEnum, ui, wire};
use openremote_viewer::{Command, CursorUpdate, EndCause, KeyboardPrefs, Phase, Problem, Update};

use super::directory::Via;
use super::node::Reach;
use super::slot::Slot;
use super::{Action, App, Focus, notify};
use crate::help::{self, Help};
use crate::remedy;
use crate::settings::ViewerSettings;

impl App {
    pub(super) fn intent(&mut self, now_us: u64, intent: ui::Intent, out: &mut Vec<Action>) {
        use ui::intent::Intent;
        let Some(intent) = intent.intent else {
            return;
        };
        match intent {
            Intent::Visibility(visibility) => self.visibility(visibility, out),
            Intent::FocusMachine(node) => self.focus(now_us, node, out),
            Intent::Connect(node) => self.connect(&node, false, out),
            Intent::ConnectViewOnly(node) => self.connect(&node, true, out),
            Intent::CancelConnect(id) => self.command(id, Command::Cancel, out),
            Intent::TakeOver(id) => self.command(id, Command::TakeOver, out),
            Intent::Disconnect(id) => self.disconnect(id, out),
            Intent::SwitchDisplay(switch) => {
                self.command(switch.session, Command::SwitchDisplay(switch.display), out);
            }
            Intent::SetFollowWindow(flag) => {
                self.command(flag.session, Command::SetFollowWindow(flag.on), out);
            }
            Intent::SetSeparateDisplay(flag) => {
                self.command(flag.session, Command::SetSeparateDisplay(flag.on), out);
            }
            Intent::SetFullKeyboard(flag) => {
                if let Some(slot) = self.slots.get_mut(&flag.session) {
                    slot.full_keyboard = flag.on;
                }
            }
            Intent::SetKeyboardPrefs(prefs) => self.keyboard(&prefs, out),
            Intent::SendCtrlAltDel(id) => self.command(id, Command::SendCtrlAltDel, out),
            Intent::SendFiles(send) => self.send_files(send, out),
            Intent::ReceiveFiles(receive) => self.receive_files(receive, out),
            Intent::PasteToRemote(paste) => {
                self.command(paste.session, Command::PasteToRemote(clipboard(paste.items)), out);
            }
            Intent::CopyGrant(node) => self.copy_grant(&node, out),
            Intent::ForgetHostKey(node) => self.forget_host_key(&node, out),
            Intent::NotifyWhenOnline(node) => {
                self.notify.insert(node);
            }
            Intent::SetHostEnabled(enabled) => self.set_host_enabled(enabled, out),
            Intent::RunSetupStep(step) => {
                self.host_request(app_message::Msg::RunSetupStep(ipc::RunSetupStep { step }), out);
            }
            Intent::MarkSetupStepDone(step) => self.mark_step(step, out),
            Intent::DecideApproval(decision) => self.host_request(
                app_message::Msg::DecideApproval(ipc::DecideApproval {
                    key_sha256: decision.key_sha256,
                    approve: decision.approve,
                }),
                out,
            ),
            Intent::RemoveApprovedDevice(key_sha256) => self.host_request(
                app_message::Msg::RemoveApprovedDevice(ipc::RemoveApprovedDevice { key_sha256 }),
                out,
            ),
            Intent::EndRemoteSession(()) => {
                self.host_request(app_message::Msg::EndSession(ipc::EndSession {}), out);
            }
            Intent::SetSettings(settings) => self.set_settings(settings, out),
            Intent::SetHostSettings(settings) => self.host_request(
                app_message::Msg::SetHostSettings(ipc::SetHostSettings {
                    settings: Some(settings),
                }),
                out,
            ),
            Intent::RetryDiscovery(()) => self.retry_discovery(out),
            Intent::CopyDiagnostics(()) => out.push(Action::CopyDiagnostics(Box::new(self.report()))),
            Intent::OpenHelp(key) => {
                let app = self.surroundings.tailscale_app_url.as_deref();
                match help::find(&key, app) {
                    Some(Help::Url(url)) => out.push(Action::OpenUrl(url)),
                    Some(Help::Guide(key)) => self.guide = Some(key),
                    None => {}
                }
            }
            Intent::CloseGuide(()) => self.guide = None,
            Intent::DismissSession(id) => self.dismiss(id),
            Intent::AnswerHostQuestion(enable) => self.answer_host_question(enable, out),
            Intent::Pair(link) => self.pair(link, out),
            Intent::AddMachineByName(name) => self.add_by_name(&name, out),
            Intent::ForgetMachine(node) => self.forget_machine(now_us, &node, out),
        }
    }

    fn visibility(&mut self, next: ui::Visibility, out: &mut Vec<Action>) {
        let previous = std::mem::replace(&mut self.visibility, next);
        if (next.home_visible && !previous.home_visible) || (next.app_active && !previous.app_active) {
            out.push(Action::Reword);
        }
        if next.home_visible && !previous.home_visible {
            out.push(Action::HomeShown);
            self.refresh_tailnet(out);
        }
        if !next.home_visible && previous.home_visible {
            out.push(Action::HomeHidden);
        }
        if next.app_active && !previous.app_active {
            self.auto_preconnect = true;
            self.survey(out);
            self.refresh_tailnet(out);
            self.host_request(app_message::Msg::Subscribe(ipc::Subscribe {}), out);
        }
        if !next.app_active && previous.app_active {
            self.auto_preconnect = false;
            self.leave_focus(out);
        }
    }

    fn focus(&mut self, now_us: u64, node: String, out: &mut Vec<Action>) {
        if self.focus.as_ref().is_some_and(|focus| focus.node == node) {
            return;
        }
        self.leave_focus(out);
        self.auto_preconnect = false;
        if !node.is_empty() {
            self.focus = Some(Focus {
                node,
                since_us: now_us,
                preconnected: false,
            });
        }
    }

    fn leave_focus(&mut self, out: &mut Vec<Action>) {
        if let Some(focus) = self.focus.take()
            && focus.preconnected
            && let Some(id) = self.live_slot(&focus.node)
        {
            out.push(Action::Command {
                id,
                command: Command::FocusLeft,
            });
        }
    }

    pub(super) fn preconnect_single(&mut self, out: &mut Vec<Action>) {
        let settled =
            self.roster_ready() && !self.refresh.in_flight && !self.nodes.values().any(|live| live.probing);
        if !self.auto_preconnect || !self.visibility.app_active || !self.visibility.home_visible || !settled {
            return;
        }
        self.auto_preconnect = false;
        if let [only] = self.card_ids().as_slice()
            && self.focus.is_none()
        {
            self.focus = Some(Focus {
                node: only.clone(),
                since_us: 0,
                preconnected: true,
            });
            self.preconnect(only, out);
        }
    }

    pub(super) fn preconnect(&mut self, node: &str, out: &mut Vec<Action>) {
        if !self.pressable(node) {
            return;
        }
        let Some(id) = self.ensure_slot(node, out) else {
            return;
        };
        if self.slots.get(&id).is_some_and(|slot| !slot.open) {
            out.push(Action::Command {
                id,
                command: Command::Preconnect,
            });
        }
    }

    pub(super) fn live_slot(&self, node: &str) -> Option<u64> {
        self.slots
            .iter()
            .find(|(_, slot)| slot.alive && slot.node == node)
            .map(|(&id, _)| id)
    }

    fn ensure_slot(&mut self, node: &str, out: &mut Vec<Action>) -> Option<u64> {
        if let Some(id) = self.live_slot(node) {
            return Some(id);
        }
        let peer = self.tailnet.peers.get(node)?;
        let address = peer.address?;
        let id = self.next_id;
        self.next_id += 1;
        self.slots.insert(id, Slot::new(node.to_owned(), peer.route));
        out.push(Action::OpenSession {
            id,
            record: Box::new(self.hosts.record(node)),
            address,
        });
        if let Some(route) = peer.route {
            out.push(Action::Command {
                id,
                command: Command::Path(route),
            });
        }
        if self.settings.data_saver {
            out.push(Action::Command {
                id,
                command: Command::SetDataSaver(true),
            });
        }
        Some(id)
    }

    fn connect(&mut self, node: &str, view_only: bool, out: &mut Vec<Action>) {
        if self
            .live_slot(node)
            .and_then(|id| self.slots.get(&id))
            .is_some_and(|slot| slot.open && slot.active())
        {
            return;
        }
        let Some(id) = self.ensure_slot(node, out) else {
            return;
        };
        self.slots
            .retain(|&other, slot| other == id || slot.alive || slot.node != node);
        if let Some(slot) = self.slots.get_mut(&id) {
            slot.begin();
        }
        if let Some(focus) = self.focus.as_mut().filter(|focus| focus.node == node) {
            focus.preconnected = true;
        }
        out.push(Action::Command {
            id,
            command: Command::Start { view_only },
        });
        self.settings.connected(node);
        self.save_settings(out);
    }

    fn command(&self, id: u64, command: Command, out: &mut Vec<Action>) {
        if self.slots.get(&id).is_some_and(|slot| slot.alive) {
            out.push(Action::Command { id, command });
        }
    }

    fn disconnect(&mut self, id: u64, out: &mut Vec<Action>) {
        if self.slots.get(&id).is_some_and(Slot::active) {
            self.command(id, Command::Disconnect, out);
        }
    }

    fn dismiss(&mut self, id: u64) {
        let Some(slot) = self
            .slots
            .get_mut(&id)
            .filter(|slot| matches!(slot.phase, Phase::Ended(_)))
        else {
            return;
        };
        slot.open = false;
        if !slot.alive {
            self.slots.remove(&id);
        }
    }

    fn keyboard(&mut self, prefs: &ui::SetKeyboardPrefs, out: &mut Vec<Action>) {
        let given = prefs.prefs.unwrap_or_default();
        let keyboard = KeyboardPrefs {
            swap_command_control: given.swap_command_control,
            caps_lock_switches_input: given.caps_lock_switches_input,
        };
        let mut record = self.hosts.record(&prefs.machine);
        record.keyboard = Some(keyboard);
        self.remember(record, out);
        if let Some(id) = self.live_slot(&prefs.machine) {
            out.push(Action::Command {
                id,
                command: Command::SetKeyboard(keyboard),
            });
        }
    }

    fn send_files(&mut self, send: ui::SendFiles, out: &mut Vec<Action>) {
        if let Some(slot) = self.slots.get_mut(&send.session) {
            slot.expect_files(false, u32::try_from(send.paths.len()).unwrap_or(u32::MAX));
        }
        let paths = send.paths.into_iter().map(PathBuf::from).collect();
        self.command(send.session, Command::SendFiles(paths), out);
    }

    fn receive_files(&mut self, receive: ui::ReceiveFiles, out: &mut Vec<Action>) {
        if let Some(slot) = self.slots.get_mut(&receive.session) {
            let files = slot.incoming.iter().filter(|entry| !entry.directory).count();
            slot.expect_files(true, u32::try_from(files).unwrap_or(u32::MAX));
        }
        self.command(
            receive.session,
            Command::ReceiveFiles(PathBuf::from(receive.folder)),
            out,
        );
    }

    fn copy_grant(&self, node: &str, out: &mut Vec<Action>) {
        if let Some(ui::deny_hint::Hint::HostTagged(tagged)) = self.hint(node).hint {
            out.push(Action::WriteClipboard(tagged.grant));
        }
    }

    fn forget_host_key(&mut self, node: &str, out: &mut Vec<Action>) {
        if let Some(record) = self.hosts.hosts.get(node).filter(|record| record.pin.is_some()) {
            let mut record = record.clone();
            record.pin = None;
            self.remember(record, out);
        }
        if let Some(live) = self.nodes.get_mut(node)
            && live.reach == Reach::Rejected(Problem::HostKeyChanged)
        {
            live.reach = Reach::Unknown;
            live.probed_us = None;
        }
        self.close_idle_slots(node, out);
    }

    fn close_idle_slots(&mut self, node: &str, out: &mut Vec<Action>) {
        let stale: Vec<u64> = self
            .slots
            .iter()
            .filter(|(_, slot)| slot.node == node && !slot.active())
            .map(|(&id, _)| id)
            .collect();
        for id in stale {
            self.slots.remove(&id);
            out.push(Action::CloseSession { id });
        }
    }

    fn forget_machine(&mut self, now_us: u64, node: &str, out: &mut Vec<Action>) {
        if self.hosts.hosts.remove(node).is_some() {
            out.push(Action::SaveHosts(Box::new(self.hosts.clone())));
        }
        if self.settings.forget(node) {
            self.save_settings(out);
        }
        if let Some(live) = self.nodes.get_mut(node) {
            if live.watch.take().is_some() {
                out.push(Action::StopWatch {
                    node: node.to_owned(),
                });
            }
            if std::mem::take(&mut live.thumbnail) > 0 {
                out.push(Action::DeleteThumbnails(vec![node.to_owned()]));
            }
            live.reach = Reach::Unknown;
            live.welcome = None;
            live.presence = None;
            live.probed_us = Some(now_us);
        }
        self.close_idle_slots(node, out);
    }

    fn host_request(&self, request: app_message::Msg, out: &mut Vec<Action>) {
        if self.env.host {
            out.push(Action::HostRequest(request));
        }
    }

    fn set_host_enabled(&mut self, enabled: bool, out: &mut Vec<Action>) {
        self.host_request(app_message::Msg::SetEnabled(ipc::SetEnabled { enabled }), out);
        if !self.settings.host_question_answered {
            self.settings.host_question_answered = true;
            self.save_settings(out);
        }
    }

    fn answer_host_question(&mut self, enable: bool, out: &mut Vec<Action>) {
        self.settings.host_question_answered = true;
        self.save_settings(out);
        if enable {
            self.host_request(
                app_message::Msg::SetEnabled(ipc::SetEnabled { enabled: true }),
                out,
            );
        }
    }

    fn mark_step(&mut self, step: i32, out: &mut Vec<Action>) {
        if let Ok(step) = SetupStep::try_from(step)
            && step != SetupStep::Unspecified
            && !self.settings.marked(step)
        {
            self.settings.mark(step);
            self.save_settings(out);
        }
    }

    fn set_settings(&mut self, settings: ui::Settings, out: &mut Vec<Action>) {
        let previous: ViewerSettings = self.settings.clone();
        self.settings.save_last_screen = settings.save_last_screen;
        self.settings.data_saver = settings.data_saver;
        self.settings.check_for_updates = settings.check_for_updates;
        if previous == self.settings {
            return;
        }
        self.save_settings(out);
        if previous.data_saver != settings.data_saver {
            for (&id, slot) in &self.slots {
                if slot.alive {
                    out.push(Action::Command {
                        id,
                        command: Command::SetDataSaver(settings.data_saver),
                    });
                }
            }
        }
        if previous.save_last_screen && !settings.save_last_screen {
            let saved: Vec<String> = self
                .nodes
                .iter_mut()
                .filter(|(_, live)| live.thumbnail > 0)
                .map(|(id, live)| {
                    live.thumbnail = 0;
                    id.clone()
                })
                .collect();
            out.push(Action::DeleteThumbnails(saved));
        }
    }

    fn retry_discovery(&mut self, out: &mut Vec<Action>) {
        for live in self.nodes.values_mut() {
            live.probed_us = None;
        }
        self.directory.refresh();
        self.refresh_tailnet(out);
    }

    pub(super) fn session_update(&mut self, now_us: u64, id: u64, update: Update, out: &mut Vec<Action>) {
        let save_last_screen = self.settings.save_last_screen;
        let language = self.env.language;
        let Some(slot) = self.slots.get_mut(&id) else {
            return;
        };
        let node = slot.node.clone();
        match update {
            Update::Phase(phase) => {
                if ends_quietly(&phase) {
                    slot.open = false;
                }
                slot.phase = phase.clone();
                self.reach_after(now_us, &node, &phase);
            }
            Update::Welcome(welcome) => {
                let live = self.nodes.entry(node).or_default();
                live.reach = Reach::Reachable;
                live.welcome = Some(welcome);
            }
            Update::Started { role } => slot.role = role_view(role),
            Update::Stream(stream) => slot.stream = Some(stream),
            Update::Displays(displays) => slot.displays = displays,
            Update::Notice(notice) => slot.notice = notice,
            Update::Cursor(cursor) => out.push(Action::Cursor(Box::new(cursor_view(id, cursor)))),
            Update::Stats(stats) => slot.stats = Some(stats),
            Update::IncomingFiles(files) => slot.incoming = files,
            Update::Transfer(progress) => {
                if let Some(files) = slot.transfer(progress) {
                    out.push(notify(
                        language,
                        ui::notice::Notice::TransferDone(ui::notice::TransferDone { session: id, files }),
                    ));
                }
            }
            Update::Thumbnail(png) => {
                if save_last_screen {
                    out.push(Action::SaveThumbnail { node, png });
                }
            }
            Update::Remember(record) => self.remember(record, out),
            Update::Escape => slot.full_keyboard = false,
            Update::Directory(directory) => {
                if self.directory.asking(&node, Via::Session(id)) {
                    self.directory.answered(now_us, &node, directory);
                }
            }
        }
    }

    fn reach_after(&mut self, now_us: u64, node: &str, phase: &Phase) {
        let reach = match phase {
            Phase::Idle {
                problem: Some(problem),
            } => Some(Reach::from_problem(problem.clone())),
            Phase::Ended(EndCause::Problem(problem)) => Reach::after_end(problem),
            Phase::Streaming => Some(Reach::Reachable),
            _ => None,
        };
        if let Some(reach) = reach {
            let live = self.nodes.entry(node.to_owned()).or_default();
            if reach != Reach::Reachable {
                live.probed_us = Some(now_us);
            }
            live.reach = reach;
        }
    }

    pub(super) fn session_stopped(&mut self, id: u64, reason: &str, out: &mut Vec<Action>) {
        let Some(slot) = self.slots.get_mut(&id) else {
            return;
        };
        slot.alive = false;
        if slot.open && slot.active() {
            slot.phase = Phase::Ended(EndCause::Problem(Problem::Unexpected(reason.to_owned())));
        }
        if !slot.open {
            self.slots.remove(&id);
        }
        out.push(Action::CloseSession { id });
    }
}

fn ends_quietly(phase: &Phase) -> bool {
    matches!(phase, Phase::Ended(EndCause::Reason { reason, .. }) if remedy::is_silent(*reason))
}

fn clipboard(items: Vec<ui::PasteItem>) -> Vec<ClipboardData> {
    items
        .into_iter()
        .filter_map(|item| match wire::ClipboardFormat::try_from(item.format) {
            Ok(wire::ClipboardFormat::Text) => Some(ClipboardData::Text(
                String::from_utf8_lossy(&item.data).into_owned(),
            )),
            Ok(wire::ClipboardFormat::Html) => Some(ClipboardData::Html(
                String::from_utf8_lossy(&item.data).into_owned(),
            )),
            Ok(wire::ClipboardFormat::Png) => Some(ClipboardData::Png(item.data)),
            _ => None,
        })
        .collect()
}

fn role_view(role: Role) -> wire::Role {
    wire::Role::try_from(role.to_wire()).unwrap_or(wire::Role::Unspecified)
}

fn cursor_view(session: u64, cursor: CursorUpdate) -> ui::CursorUpdate {
    let update = match cursor {
        CursorUpdate::Shape(shape) => ui::cursor_update::Update::Shape(shape),
        CursorUpdate::Set { id, visible } => ui::cursor_update::Update::Set(wire::CursorSet { id, visible }),
        CursorUpdate::Moved(point) => ui::cursor_update::Update::Moved(ui::SurfacePoint {
            x: point.x,
            y: point.y,
        }),
    };
    ui::CursorUpdate {
        session,
        update: Some(update),
    }
}
