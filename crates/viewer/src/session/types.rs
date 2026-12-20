use std::path::PathBuf;

use bytes::Bytes;
use openremote_auth::{BiometricError, Fingerprint};
use openremote_media::{CallError, ClipboardData, Role, Size};
use openremote_proto::datagram::{AudioPacket, HostDatagram, ViewerDatagram};
use openremote_proto::wire;
use openremote_tailnet::Route;

use crate::host::{HostRecord, IdentitySource, KeyboardPrefs};
use crate::input::{ShellInput, SurfacePoint};
use crate::link::{ConnectFailure, ViewerInfo};
use crate::problem::{EndCause, Problem};
use crate::stats::StatsSample;
use crate::stream::{PresentCommand, PresentReport};
use crate::transfer::{TransferAction, TransferEvent, TransferProgress};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionConfig {
    pub record: HostRecord,
    pub identity: IdentitySource,
    pub viewer: ViewerInfo,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Preconnect,
    FocusLeft,
    Start { view_only: bool },
    Cancel,
    TakeOver,
    Disconnect,
    SwitchDisplay(u32),
    SetFollowWindow(bool),
    SetSeparateDisplay(bool),
    SetMaxFps(u32),
    SetDataSaver(bool),
    SetKeyboard(KeyboardPrefs),
    SendCtrlAltDel,
    SendFiles(Vec<PathBuf>),
    ReceiveFiles(PathBuf),
    PasteToRemote(Vec<ClipboardData>),
    Path(Route),
    RequestDirectory,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phase {
    Idle { problem: Option<Problem> },
    Preconnecting,
    Ready,
    Starting,
    Authenticating,
    AwaitingApproval { code: String },
    AwaitingTakeOver { busy: wire::Busy },
    Streaming,
    Reconnecting,
    Ended(EndCause),
}

#[derive(Debug, Clone, PartialEq)]
pub enum CursorUpdate {
    Shape(wire::CursorShape),
    Set { id: u64, visible: bool },
    Moved(SurfacePoint),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Update {
    Phase(Phase),
    Welcome(Box<wire::Welcome>),
    Started { role: Role },
    Stream(wire::StreamStarted),
    Displays(Vec<wire::Display>),
    Notice(Option<Problem>),
    Cursor(CursorUpdate),
    Stats(StatsSample),
    IncomingFiles(Vec<wire::FileEntry>),
    Transfer(TransferProgress),
    Thumbnail(Bytes),
    Remember(HostRecord),
    Escape,
    Directory(Option<wire::Directory>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct LinkId(pub(crate) u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SignFailure {
    Canceled,
    Unavailable,
    Failed,
}

impl From<&BiometricError> for SignFailure {
    fn from(error: &BiometricError) -> Self {
        match error {
            BiometricError::Canceled => Self::Canceled,
            BiometricError::Unavailable => Self::Unavailable,
            BiometricError::Failed(_) => Self::Failed,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SurfaceChange {
    Attached {
        size: Size,
        scale_milli: u32,
        refresh_millihz: u32,
    },
    Resized {
        size: Size,
        scale_milli: u32,
    },
    Detached,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SessionEvent {
    Command(Command),
    Input(ShellInput),
    Surface(SurfaceChange),
    Connected {
        link: LinkId,
        fingerprint: Option<Fingerprint>,
    },
    ConnectFailed {
        link: LinkId,
        failure: ConnectFailure,
    },
    Disconnected {
        link: LinkId,
    },
    Control {
        link: LinkId,
        message: wire::server_message::Msg,
    },
    HostEvent {
        link: LinkId,
        event: wire::host_event::Event,
    },
    Datagram {
        link: LinkId,
        datagram: HostDatagram,
    },
    Refine {
        link: LinkId,
        epoch: u32,
        frame: u32,
        tile: wire::RefineTile,
    },
    Signed {
        link: LinkId,
        result: Result<Bytes, SignFailure>,
    },
    Rtt {
        link: LinkId,
        srtt_us: u64,
    },
    VersionChecked(Option<wire::VersionInfo>),
    Presented(PresentReport),
    PresentFailed(CallError),
    KeyframeWanted,
    Thumbnail(Bytes),
    Transfer(TransferEvent),
    Timer,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SessionAction {
    Connect {
        link: LinkId,
        pin: Option<Fingerprint>,
    },
    CheckVersion {
        pin: Option<Fingerprint>,
    },
    Send {
        link: LinkId,
        message: wire::client_message::Msg,
    },
    OpenInput {
        link: LinkId,
    },
    SendInput {
        link: LinkId,
        event: wire::InputEvent,
    },
    SendDatagram {
        link: LinkId,
        datagram: ViewerDatagram,
    },
    Sign {
        link: LinkId,
    },
    MeasureRtt {
        link: LinkId,
    },
    Close {
        link: LinkId,
    },
    Present(PresentCommand),
    Audio(AudioPacket),
    Transfer {
        link: Option<LinkId>,
        action: TransferAction,
    },
    Update(Update),
}
