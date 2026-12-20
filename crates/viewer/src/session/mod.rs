mod commands;
mod configure;
mod flow;
mod types;

use bytes::Bytes;
use openremote_auth::Fingerprint;
use openremote_media::Role;
use openremote_media::keymap::NativeKeys;
use openremote_proto::{StateMachine, wire};
use openremote_tailnet::Route;

use self::configure::Configurator;
pub use self::types::{Command, CursorUpdate, Phase, SessionConfig, Update};
pub(crate) use self::types::{LinkId, SessionAction, SessionEvent, SignFailure, SurfaceChange};
use crate::host::{HostRecord, IdentitySource};
use crate::input::{InputMapper, InputOut, ShellInput};
use crate::link::ViewerInfo;
use crate::problem::{EndCause, Problem};
use crate::stream::{Playback, PlaybackAction, PlaybackEvent, PresentCommand};
use crate::transfer::{TransferAction, TransferEvent, Transfers};

#[derive(Debug)]
struct Link {
    id: LinkId,
    open: bool,
    fingerprint: Option<Fingerprint>,
    welcome: Option<Box<wire::Welcome>>,
    start_sent: bool,
    resumed: bool,
    signature: Bytes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Resume {
    since_us: u64,
    attempt: usize,
    next_us: Option<u64>,
}

#[derive(Debug)]
pub(crate) struct Session {
    viewer: ViewerInfo,
    identity: IdentitySource,
    record: HostRecord,
    phase: Phase,
    link: Option<Link>,
    next_link: u64,
    take_over: Option<bool>,
    view_only: bool,
    rate_limited: u32,
    retry_at: Option<u64>,
    linger_until: Option<u64>,
    resume: Option<Resume>,
    resume_token: Bytes,
    checking_version: bool,
    closing: Vec<(LinkId, u64)>,
    configure: Configurator,
    input: InputMapper,
    playback: Option<Playback>,
    transfers: Transfers,
    path: Option<Route>,
    directory_due: Option<u64>,
}

impl Session {
    pub(crate) fn new(config: SessionConfig) -> Self {
        let native = native_keys(config.viewer.os);
        let prefs = config.record.keyboard_for(config.viewer.os);
        Self {
            configure: Configurator::new(config.record.last_display),
            input: InputMapper::new(native, prefs),
            viewer: config.viewer,
            identity: config.identity,
            record: config.record,
            phase: Phase::Idle { problem: None },
            link: None,
            next_link: 0,
            take_over: None,
            view_only: false,
            rate_limited: 0,
            retry_at: None,
            linger_until: None,
            resume: None,
            resume_token: Bytes::new(),
            checking_version: false,
            closing: Vec::new(),
            playback: None,
            transfers: Transfers::default(),
            path: None,
            directory_due: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn phase(&self) -> &Phase {
        &self.phase
    }

    fn current(&self, link: LinkId) -> bool {
        self.link.as_ref().is_some_and(|current| current.id == link)
    }

    fn link_id(&self) -> Option<LinkId> {
        self.link.as_ref().map(|link| link.id)
    }

    fn set_phase(&mut self, phase: Phase, out: &mut Vec<SessionAction>) {
        if self.phase != phase {
            self.phase = phase.clone();
            out.push(SessionAction::Update(Update::Phase(phase)));
        }
    }

    fn remember(&self, out: &mut Vec<SessionAction>) {
        out.push(SessionAction::Update(Update::Remember(self.record.clone())));
    }

    fn connect(&mut self, out: &mut Vec<SessionAction>) {
        self.close_link(out);
        self.next_link += 1;
        let id = LinkId(self.next_link);
        self.link = Some(Link {
            id,
            open: false,
            fingerprint: None,
            welcome: None,
            start_sent: false,
            resumed: false,
            signature: Bytes::new(),
        });
        out.push(SessionAction::Connect {
            link: id,
            pin: self.record.pin,
        });
    }

    fn close_link(&mut self, out: &mut Vec<SessionAction>) {
        if let Some(link) = self.link.take() {
            out.push(SessionAction::Close { link: link.id });
        }
    }

    fn send(&self, message: wire::client_message::Msg, out: &mut Vec<SessionAction>) {
        if let Some(link) = self.link_id() {
            out.push(SessionAction::Send { link, message });
        }
    }

    fn idle(&mut self, problem: Option<Problem>, out: &mut Vec<SessionAction>) {
        self.close_link(out);
        self.take_over = None;
        self.linger_until = None;
        self.retry_at = None;
        self.rate_limited = 0;
        self.set_phase(Phase::Idle { problem }, out);
    }

    fn end(&mut self, cause: EndCause, out: &mut Vec<SessionAction>) {
        if self.playback.take().is_some() {
            out.push(SessionAction::Present(PresentCommand::Thumbnail));
        }
        self.close_link(out);
        self.stop_streaming(out);
        self.take_over = None;
        self.resume = None;
        self.retry_at = None;
        self.linger_until = None;
        self.rate_limited = 0;
        self.configure.stop();
        self.set_phase(Phase::Ended(cause), out);
    }

    fn fail(&mut self, problem: Problem, out: &mut Vec<SessionAction>) {
        match self.phase {
            Phase::Idle { .. } | Phase::Preconnecting | Phase::Ready => self.idle(Some(problem), out),
            _ => self.end(EndCause::Problem(problem), out),
        }
    }

    fn stop_streaming(&mut self, out: &mut Vec<SessionAction>) {
        self.input.set_enabled(false);
        self.route_transfers(0, TransferEvent::Disable, out);
    }

    fn route_input(&self, items: Vec<InputOut>, out: &mut Vec<SessionAction>) {
        let link = self.link_id().filter(|_| self.phase == Phase::Streaming);
        for item in items {
            match (item, link) {
                (InputOut::Escape, _) => out.push(SessionAction::Update(Update::Escape)),
                (InputOut::Stream(event), Some(link)) => out.push(SessionAction::SendInput { link, event }),
                (InputOut::Pointer(pointer), Some(link)) => out.push(SessionAction::SendDatagram {
                    link,
                    datagram: openremote_proto::datagram::ViewerDatagram::Pointer(pointer),
                }),
                (InputOut::Stream(_) | InputOut::Pointer(_), None) => {}
            }
        }
    }

    fn shell_input(&mut self, now_us: u64, input: ShellInput, out: &mut Vec<SessionAction>) {
        let mut items = Vec::new();
        self.input.handle(now_us, input, &mut items);
        self.route_input(items, out);
    }

    fn play(&mut self, now_us: u64, event: PlaybackEvent, out: &mut Vec<SessionAction>) {
        let Some(playback) = self.playback.as_mut() else {
            return;
        };
        let mut actions = Vec::new();
        playback.handle(now_us, event, &mut actions);
        let link = self.link_id();
        for action in actions {
            match (action, link) {
                (PlaybackAction::Present(command), _) => out.push(SessionAction::Present(command)),
                (PlaybackAction::Audio(packet), _) => out.push(SessionAction::Audio(packet)),
                (PlaybackAction::Stats(sample), _) => out.push(SessionAction::Update(Update::Stats(sample))),
                (PlaybackAction::Cursor(position), _) => {
                    if let Some(point) = self.input.cursor(&position) {
                        out.push(SessionAction::Update(Update::Cursor(CursorUpdate::Moved(point))));
                    }
                }
                (PlaybackAction::Datagram(datagram), Some(link)) => {
                    out.push(SessionAction::SendDatagram { link, datagram });
                }
                (PlaybackAction::Control(message), Some(link)) => {
                    out.push(SessionAction::Send { link, message });
                }
                (PlaybackAction::MeasureRtt, Some(link)) => out.push(SessionAction::MeasureRtt { link }),
                (
                    PlaybackAction::Datagram(_) | PlaybackAction::Control(_) | PlaybackAction::MeasureRtt,
                    None,
                ) => {}
            }
        }
    }

    fn route_transfers(&mut self, now_us: u64, event: TransferEvent, out: &mut Vec<SessionAction>) {
        let mut actions = Vec::new();
        self.transfers.handle(now_us, event, &mut actions);
        let link = self.link_id();
        for action in actions {
            match action {
                TransferAction::Control(message) => self.send(message, out),
                TransferAction::IncomingFiles(entries) => {
                    out.push(SessionAction::Update(Update::IncomingFiles(entries)));
                }
                TransferAction::Progress(progress) => {
                    out.push(SessionAction::Update(Update::Transfer(progress)));
                }
                action => out.push(SessionAction::Transfer { link, action }),
            }
        }
    }

    fn timer(&mut self, now_us: u64, out: &mut Vec<SessionAction>) {
        if self.linger_until.is_some_and(|until| until <= now_us) {
            self.linger_until = None;
            if matches!(self.phase, Phase::Preconnecting | Phase::Ready) {
                self.idle(None, out);
            }
        }
        if self.retry_at.is_some_and(|at| at <= now_us) {
            self.retry_at = None;
            self.connect(out);
        }
        self.resume_timer(now_us, out);
        let (due, later): (Vec<_>, Vec<_>) = self.closing.iter().partition(|&&(_, at)| at <= now_us);
        self.closing = later;
        out.extend(due.into_iter().map(|(link, _)| SessionAction::Close { link }));
        if let Some(configure) = self.configure.due(now_us) {
            self.send(wire::client_message::Msg::Configure(configure), out);
        }
        let mut items = Vec::new();
        self.input.flush(now_us, &mut items);
        self.route_input(items, out);
        if self
            .playback
            .as_ref()
            .and_then(StateMachine::next_deadline)
            .is_some_and(|due| due <= now_us)
        {
            self.play(now_us, PlaybackEvent::Tick, out);
        }
        if self.transfers.next_deadline().is_some_and(|due| due <= now_us) {
            self.route_transfers(now_us, TransferEvent::Tick, out);
        }
        if self.directory_due.is_some_and(|due| due <= now_us) {
            self.directory_due = None;
            out.push(SessionAction::Update(Update::Directory(None)));
        }
    }
}

impl StateMachine for Session {
    type Event = SessionEvent;
    type Action = SessionAction;

    fn handle(&mut self, now_us: u64, event: SessionEvent, out: &mut Vec<SessionAction>) {
        match event {
            SessionEvent::Command(command) => self.command(now_us, command, out),
            SessionEvent::Input(input) => self.shell_input(now_us, input, out),
            SessionEvent::Surface(change) => self.surface(now_us, change, out),
            SessionEvent::Connected { link, fingerprint } if self.current(link) => {
                self.connected(fingerprint, out);
            }
            SessionEvent::Connected { link, .. } => out.push(SessionAction::Close { link }),
            SessionEvent::ConnectFailed { link, failure } if self.current(link) => {
                self.connect_failed(now_us, failure, out);
            }
            SessionEvent::Disconnected { link } if self.current(link) => self.disconnected(now_us, out),
            SessionEvent::Control { link, message } if self.current(link) => {
                self.control(now_us, message, out);
            }
            SessionEvent::HostEvent { link, event } if self.current(link) => {
                self.host_event(now_us, event, out);
            }
            SessionEvent::Datagram { link, datagram } if self.current(link) => {
                self.play(now_us, PlaybackEvent::Datagram(datagram), out);
            }
            SessionEvent::Refine {
                link,
                epoch,
                frame,
                tile,
            } if self.current(link) => self.play(now_us, PlaybackEvent::Refine { epoch, frame, tile }, out),
            SessionEvent::Signed { link, result } if self.current(link) => self.signed(result, out),
            SessionEvent::Rtt { link, srtt_us } if self.current(link) => {
                self.play(now_us, PlaybackEvent::Rtt { srtt_us }, out);
            }
            SessionEvent::VersionChecked(info) => self.version_checked(info.as_ref(), out),
            SessionEvent::Presented(report) => self.play(now_us, PlaybackEvent::Presented(report), out),
            SessionEvent::PresentFailed(error) => self.present_failed(now_us, &error, out),
            SessionEvent::KeyframeWanted => self.play(now_us, PlaybackEvent::KeyframeWanted, out),
            SessionEvent::Thumbnail(png) => out.push(SessionAction::Update(Update::Thumbnail(png))),
            SessionEvent::Transfer(event) => self.route_transfers(now_us, event, out),
            SessionEvent::Timer => self.timer(now_us, out),
            SessionEvent::ConnectFailed { .. }
            | SessionEvent::Disconnected { .. }
            | SessionEvent::Control { .. }
            | SessionEvent::HostEvent { .. }
            | SessionEvent::Datagram { .. }
            | SessionEvent::Refine { .. }
            | SessionEvent::Signed { .. }
            | SessionEvent::Rtt { .. } => {}
        }
    }

    fn next_deadline(&self) -> Option<u64> {
        let resume = self.resume.map(|resume| {
            let give_up = resume.since_us + flow::RESUME_WINDOW_US;
            resume.next_us.map_or(give_up, |next| next.min(give_up))
        });
        [
            self.linger_until,
            self.retry_at,
            resume,
            self.closing.iter().map(|&(_, at)| at).min(),
            self.configure.next_deadline(),
            self.input.next_deadline(),
            self.playback.as_ref().and_then(StateMachine::next_deadline),
            self.transfers.next_deadline(),
            self.directory_due,
        ]
        .into_iter()
        .flatten()
        .min()
    }
}

fn native_keys(os: wire::Os) -> NativeKeys {
    match os {
        wire::Os::Macos => NativeKeys::Mac,
        wire::Os::Windows => NativeKeys::Windows,
        wire::Os::Linux => NativeKeys::Evdev,
        wire::Os::Ios | wire::Os::Ipados | wire::Os::Unspecified => NativeKeys::Ipad,
    }
}

fn role(raw: i32) -> Role {
    openremote_proto::WireEnum::from_wire(raw).unwrap_or(Role::View)
}

#[cfg(test)]
mod tests;
