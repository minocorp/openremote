mod admission;
mod conn;
mod control;
mod displays;
mod session;
mod start;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;

use openremote_auth::{ApprovalEvent, Approvals, ApprovedDevices, Fingerprint, Peer};
use openremote_media::{
    CallError, ClipboardFormat, CodecCaps, DisplayInfo, DisplayMode, HostCondition, IndicatorInfo, Role,
    StreamParams, StreamRequest, SystemState,
};
use openremote_proto::StateMachine;
use openremote_proto::ipc::{Backend, HostStatus, SetupStep, UnsupportedReason};
use openremote_proto::wire::{ClientMessage, Directory, EndReason, FileList, HostEvent, Os, ServerMessage};
use openremote_transport::Scale;

use self::admission::PresenceKey;
use self::conn::Conn;
use self::displays::Journal;
use self::session::{Session, Starting};
use crate::conditions::conditions;
use crate::config::HostConfig;
use crate::control::{Reply, Request};
use crate::media::MediaSignal;
use crate::presence::InputPulse;
use crate::rate_limit::HandshakeLimiter;
use crate::tokens::Tokens;
use crate::uploads::{Fetched, UploadEvent, UploadOp, Uploads};

pub(crate) const PROTOCOL_MINOR: u32 = 0;
pub(crate) const MIN_VIEWER_MINOR: u32 = 0;
const TAILNET_RETRY_US: u64 = 2_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct ConnId(pub(crate) u64);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Device {
    pub(crate) name: String,
    pub(crate) os: Os,
    pub(crate) app_version: String,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SelfNode {
    pub(crate) id: String,
    pub(crate) peer: Peer,
    pub(crate) addresses: Vec<IpAddr>,
}

#[derive(Debug)]
pub(crate) struct HostSetup {
    pub(crate) device: Device,
    pub(crate) backend: Backend,
    pub(crate) unsupported: Option<UnsupportedReason>,
    pub(crate) caps: CodecCaps,
    pub(crate) host_key: Fingerprint,
    pub(crate) downloads: Option<PathBuf>,
    pub(crate) config: HostConfig,
    pub(crate) approved: ApprovedDevices,
    pub(crate) system: SystemState,
    pub(crate) displays: Vec<DisplayInfo>,
    pub(crate) seed: [u8; 32],
    pub(crate) min_viewer_minor: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Resident {
    Absent,
    Creating,
    Present(u32),
}

impl Resident {
    const fn id(self) -> Option<u32> {
        match self {
            Self::Present(id) => Some(id),
            Self::Absent | Self::Creating => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VirtualPurpose {
    Session,
    Resident,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pull {
    Clipboard { offer_id: u64, format: ClipboardFormat },
    File { transfer_id: u64 },
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum HostSignal {
    Started {
        journal: bool,
    },
    TailnetUp(SelfNode),
    TailnetDown,
    TailnetWatchEnded,
    NetmapChanged,
    Accepted {
        conn: ConnId,
        remote: SocketAddr,
        device: Fingerprint,
        exporter: [u8; 32],
    },
    WhoIs {
        conn: ConnId,
        peer: Option<Peer>,
    },
    Client {
        conn: ConnId,
        message: ClientMessage,
    },
    Closed(ConnId),
    DirectoryFetched {
        conn: ConnId,
        directory: Directory,
    },
    StreamStarted {
        epoch: u16,
        result: Result<StreamParams, CallError>,
    },
    StreamFailed {
        epoch: u16,
    },
    FirstFrameSent(u16),
    Rescale(Scale),
    Bitrate(u32),
    InputApplied(u32),
    System(SystemState),
    EndRequested,
    Displays(Vec<DisplayInfo>),
    Journaled(bool),
    VirtualCreated {
        purpose: VirtualPurpose,
        result: Result<u32, CallError>,
    },
    ClipboardChanged(Vec<ClipboardFormat>),
    DownloadsMeasured {
        transfer_id: u64,
        free_bytes: Option<u64>,
    },
    DownloadsListed {
        transfer_id: u64,
        names: Vec<String>,
    },
    Fetched(Fetched),
    Pull {
        conn: ConnId,
        ticket: u64,
        pull: Pull,
    },
    Control {
        ticket: u64,
        request: Request,
        unix_s: u64,
    },
    Tick,
    Shutdown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Attachment {
    pub(crate) conn: ConnId,
    pub(crate) role: Role,
    pub(crate) input_seq: u32,
    pub(crate) fec: bool,
    pub(crate) audio: bool,
    pub(crate) data_saver: bool,
    pub(crate) start_bps: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StreamOp {
    Prepare(u32),
    Start(StreamRequest),
    Stop,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SystemOp {
    Indicator(Option<IndicatorInfo>),
    HoldAwake(bool),
    LockScreen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DisplayOp {
    WriteJournal,
    JournalVirtual(Option<u32>),
    RestoreJournal,
    CreateVirtual(DisplayMode, VirtualPurpose),
    ResizeVirtual(u32, DisplayMode),
    SetMode(u32, DisplayMode),
    Destroy(u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ClipboardOp {
    Watch,
    Unwatch,
    Promise {
        conn: ConnId,
        offer_id: u64,
        formats: Vec<ClipboardFormat>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Save {
    Config(HostConfig),
    Approved(ApprovedDevices),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum HostCommand {
    Bind(Vec<IpAddr>),
    WatchTailnet,
    WhoIs { conn: ConnId, address: SocketAddr },
    FetchDirectory(ConnId),
    Send { conn: ConnId, message: ServerMessage },
    Close(ConnId),
    Attach(Attachment),
    Detach,
    Media(MediaSignal),
    Event(HostEvent),
    Stream(StreamOp),
    System(SystemOp),
    Display(DisplayOp),
    Audio(bool),
    Clipboard(ClipboardOp),
    Upload(UploadOp),
    Serve { ticket: u64, allowed: bool },
    Save(Save),
    Reply { ticket: u64, reply: Reply },
    RunSetup { ticket: u64, step: SetupStep },
    Diagnostics { ticket: u64 },
    Exit,
    Status(HostStatus),
}

#[derive(Debug)]
pub(crate) struct HostMachine {
    device: Device,
    backend: Backend,
    unsupported: Option<UnsupportedReason>,
    caps: CodecCaps,
    host_key: Fingerprint,
    downloads: Option<PathBuf>,
    config: HostConfig,
    approvals: Approvals,
    approval_os: BTreeMap<Fingerprint, Os>,
    tailnet: Option<SelfNode>,
    bound: Vec<IpAddr>,
    watch_retry_us: Option<u64>,
    conditions: Vec<HostCondition>,
    displays: Vec<DisplayInfo>,
    resident: Resident,
    conns: BTreeMap<ConnId, Conn>,
    limiter: HandshakeLimiter,
    session: Option<Session>,
    starting: Option<Starting>,
    prepared: Option<ConnId>,
    journal: Journal,
    tokens: Tokens,
    next_epoch: u16,
    pulse: InputPulse,
    host_offer: Option<(u64, Vec<ClipboardFormat>)>,
    next_offer: u64,
    uploads: Uploads,
    offers: Vec<(ConnId, FileList)>,
    presence_sent: Option<PresenceKey>,
    status_dirty: bool,
    min_viewer_minor: u32,
}

impl HostMachine {
    pub(crate) fn new(setup: HostSetup) -> Self {
        Self {
            device: setup.device,
            backend: setup.backend,
            unsupported: setup.unsupported,
            caps: setup.caps,
            host_key: setup.host_key,
            downloads: setup.downloads,
            config: setup.config,
            approvals: Approvals::new(setup.approved),
            approval_os: BTreeMap::new(),
            tailnet: None,
            bound: Vec::new(),
            watch_retry_us: None,
            conditions: conditions(&setup.system),
            displays: setup.displays,
            resident: Resident::Absent,
            conns: BTreeMap::new(),
            limiter: HandshakeLimiter::default(),
            session: None,
            starting: None,
            prepared: None,
            journal: Journal::default(),
            tokens: Tokens::new(setup.seed),
            next_epoch: 1,
            pulse: InputPulse::default(),
            host_offer: None,
            next_offer: 1,
            uploads: Uploads::default(),
            offers: Vec::new(),
            presence_sent: None,
            min_viewer_minor: setup.min_viewer_minor,
            status_dirty: true,
        }
    }

    fn started(&mut self, journal: bool, out: &mut Vec<HostCommand>) {
        out.push(HostCommand::WatchTailnet);
        if journal {
            out.push(HostCommand::Display(DisplayOp::RestoreJournal));
        }
        self.keep_resident(out);
    }

    fn tailnet_up(&mut self, node: SelfNode, out: &mut Vec<HostCommand>) {
        if node.addresses != self.bound {
            self.bound.clone_from(&node.addresses);
            out.push(HostCommand::Bind(self.bound.clone()));
        }
        self.tailnet = Some(node);
        self.status_dirty = true;
    }

    fn tailnet_down(&mut self, out: &mut Vec<HostCommand>) {
        self.tailnet = None;
        if !self.bound.is_empty() {
            self.bound.clear();
            out.push(HostCommand::Bind(Vec::new()));
        }
        self.status_dirty = true;
    }

    fn shutdown(&mut self, out: &mut Vec<HostCommand>) {
        self.end_session(Some(EndReason::HostShuttingDown), out);
        let open: Vec<ConnId> = self.conns.keys().copied().collect();
        for conn in open {
            self.close(conn, out);
        }
        if let Resident::Present(id) = std::mem::replace(&mut self.resident, Resident::Absent) {
            out.push(HostCommand::Display(DisplayOp::Destroy(id)));
        }
    }

    fn take_epoch(&mut self) -> u16 {
        let epoch = self.next_epoch;
        self.next_epoch = self.next_epoch.checked_add(1).unwrap_or(1);
        epoch
    }

    fn tick(&mut self, now_us: u64, out: &mut Vec<HostCommand>) {
        if self.watch_retry_us.is_some_and(|at_us| at_us <= now_us) {
            self.watch_retry_us = None;
            out.push(HostCommand::WatchTailnet);
        }
        self.close_expired_probes(now_us, out);
        self.session_deadlines(now_us, out);
        self.pulse.tick(now_us);
        self.approval(now_us, ApprovalEvent::Tick, out);
    }
}

impl StateMachine for HostMachine {
    type Event = HostSignal;
    type Action = HostCommand;

    fn handle(&mut self, now_us: u64, signal: HostSignal, out: &mut Vec<HostCommand>) {
        let exit = matches!(signal, HostSignal::Shutdown);
        match signal {
            HostSignal::Started { journal } => self.started(journal, out),
            HostSignal::TailnetUp(node) => self.tailnet_up(node, out),
            HostSignal::TailnetDown => self.tailnet_down(out),
            HostSignal::TailnetWatchEnded => self.watch_retry_us = Some(now_us + TAILNET_RETRY_US),
            HostSignal::NetmapChanged => self.recheck(now_us, out),
            HostSignal::Accepted {
                conn,
                remote,
                device,
                exporter,
            } => self.accepted(now_us, conn, remote, device, exporter, out),
            HostSignal::WhoIs { conn, peer } => self.whois(now_us, conn, peer, out),
            HostSignal::Client { conn, message } => self.client(now_us, conn, message, out),
            HostSignal::Closed(conn) => self.closed(now_us, conn, out),
            HostSignal::DirectoryFetched { conn, directory } => self.directory_fetched(conn, directory, out),
            HostSignal::StreamStarted { epoch, result } => self.stream_started(now_us, epoch, result, out),
            HostSignal::StreamFailed { epoch } => self.stream_failed(now_us, epoch, out),
            HostSignal::FirstFrameSent(epoch) => self.first_frame_sent(epoch, out),
            HostSignal::Rescale(scale) => self.rescale(scale, out),
            HostSignal::Bitrate(bps) => self.bitrate(bps),
            HostSignal::InputApplied(seq) => self.input_applied(now_us, seq),
            HostSignal::System(state) => self.system(&state, out),
            HostSignal::EndRequested => self.end_session(Some(EndReason::HostEnded), out),
            HostSignal::Displays(displays) => self.displays_changed(displays, out),
            HostSignal::Journaled(ok) => self.journaled(ok, out),
            HostSignal::VirtualCreated { purpose, result } => self.virtual_created(purpose, result, out),
            HostSignal::ClipboardChanged(formats) => self.clipboard_changed(&formats, out),
            HostSignal::DownloadsMeasured {
                transfer_id,
                free_bytes,
            } => self.downloads_measured(transfer_id, free_bytes, out),
            HostSignal::DownloadsListed { transfer_id, names } => {
                self.upload(UploadEvent::Listed { transfer_id, names }, out);
            }
            HostSignal::Fetched(fetched) => self.upload(UploadEvent::Fetched(fetched), out),
            HostSignal::Pull { conn, ticket, pull } => self.pull(conn, ticket, pull, out),
            HostSignal::Control {
                ticket,
                request,
                unix_s,
            } => self.control(now_us, ticket, request, unix_s, out),
            HostSignal::Tick => self.tick(now_us, out),
            HostSignal::Shutdown => self.shutdown(out),
        }
        self.publish(now_us, out);
        if exit {
            out.push(HostCommand::Exit);
        }
    }

    fn next_deadline(&self) -> Option<u64> {
        [
            self.watch_retry_us,
            self.conns.values().filter_map(|conn| conn.close_at_us).min(),
            self.session.as_ref().and_then(Session::deadline),
            self.approvals.next_deadline(),
            self.pulse.deadline(),
        ]
        .into_iter()
        .flatten()
        .min()
    }
}
