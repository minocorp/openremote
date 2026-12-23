use openremote_auth::{Fingerprint, Peer, Role as Granted};
use openremote_media::{DisplayMode, Negotiated, Role, Size};
use openremote_proto::wire::{Configure, EndReason, Ended, server_message::Msg};
use openremote_transport::Scale;

use super::admission::send;
use super::conn::Viewer;
use super::{ConnId, HostCommand, HostMachine, StreamOp, SystemOp};
use crate::machine::{ClipboardOp, DisplayOp};
use crate::uploads::UploadEvent;

pub(super) const RESUME_US: u64 = 30_000_000;
pub(super) const RECHECK_US: u64 = 60_000_000;
pub(super) const RETRY_US: u64 = 500_000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Retry {
    pub(super) used: bool,
    pub(super) at_us: Option<u64>,
}

#[derive(Debug)]
pub(super) struct Session {
    pub(super) id: [u8; 16],
    pub(super) token: [u8; 32],
    pub(super) device: Fingerprint,
    pub(super) conn: Option<ConnId>,
    pub(super) suspended_at_us: Option<u64>,
    pub(super) peer: Peer,
    pub(super) granted: Granted,
    pub(super) role: Role,
    pub(super) viewer: Viewer,
    pub(super) started_us: u64,
    pub(super) epoch: u16,
    pub(super) display: u32,
    pub(super) source: Size,
    pub(super) negotiated: Negotiated,
    pub(super) configure: Configure,
    pub(super) scale: Scale,
    pub(super) bitrate: u32,
    pub(super) retry: Retry,
    pub(super) shown: bool,
    pub(super) fitted: Option<DisplayMode>,
    pub(super) virtual_display: Option<u32>,
    pub(super) recheck_at_us: Option<u64>,
    pub(super) input_seq: u32,
}

impl Session {
    pub(super) fn deadline(&self) -> Option<u64> {
        [
            self.suspended_at_us.map(|at_us| at_us + RESUME_US),
            self.retry.at_us,
            self.recheck_at_us,
        ]
        .into_iter()
        .flatten()
        .min()
    }

    pub(super) fn control(&self) -> bool {
        self.role == Role::Control
    }
}

#[derive(Debug)]
pub(super) struct Fresh {
    pub(super) conn: ConnId,
    pub(super) peer: Peer,
    pub(super) granted: Granted,
    pub(super) role: Role,
    pub(super) viewer: Viewer,
    pub(super) device: Fingerprint,
    pub(super) display: u32,
    pub(super) source: Size,
    pub(super) negotiated: Negotiated,
    pub(super) configure: Configure,
    pub(super) bitrate: u32,
    pub(super) inherited: Option<Session>,
}

#[derive(Debug)]
pub(super) enum Starting {
    Fresh { epoch: u16, start: Box<Fresh> },
    Session { epoch: u16 },
}

impl Starting {
    pub(super) const fn epoch(&self) -> u16 {
        match self {
            Self::Fresh { epoch, .. } | Self::Session { epoch } => *epoch,
        }
    }
}

impl HostMachine {
    pub(super) fn end_session(&mut self, reason: Option<EndReason>, out: &mut Vec<HostCommand>) {
        if matches!(self.starting, Some(Starting::Session { .. })) {
            self.starting = None;
        }
        let Some(session) = self.session.take() else {
            return;
        };
        if let Some(conn) = session.conn {
            if let Some(reason) = reason {
                send(conn, ended(reason, String::new()), out);
            }
            self.close(conn, out);
        }
        self.end_processing(&session, reason != Some(EndReason::RoleChanged), out);
    }

    pub(super) fn revoke(&mut self, key: Fingerprint, out: &mut Vec<HostCommand>) {
        if self
            .session
            .as_ref()
            .is_some_and(|session| session.viewer.holds(key))
        {
            self.end_session(Some(EndReason::AccessRevoked), out);
        }
        if let Some(Starting::Fresh { start, .. }) = self.starting.as_ref()
            && start.viewer.holds(key)
        {
            let conn = start.conn;
            send(conn, ended(EndReason::AccessRevoked, String::new()), out);
            self.close(conn, out);
        }
    }

    pub(super) fn end_processing(&mut self, session: &Session, lock: bool, out: &mut Vec<HostCommand>) {
        if session.conn.is_some() {
            out.push(HostCommand::Detach);
        }
        out.push(HostCommand::Stream(StreamOp::Stop));
        out.push(HostCommand::Audio(false));
        if session.control() {
            out.push(HostCommand::Clipboard(ClipboardOp::Unwatch));
        }
        if self.journal.take_written() {
            out.push(HostCommand::Display(DisplayOp::RestoreJournal));
        }
        out.push(HostCommand::System(SystemOp::HoldAwake(false)));
        if lock && self.config.lock_on_end {
            out.push(HostCommand::System(SystemOp::LockScreen));
        }
        out.push(HostCommand::System(SystemOp::Indicator(None)));
        self.host_offer = None;
        self.forget_uploads(out);
        self.status_dirty = true;
    }

    pub(super) fn suspend(&mut self, now_us: u64, out: &mut Vec<HostCommand>) {
        if matches!(self.starting, Some(Starting::Session { .. })) {
            self.starting = None;
        }
        let Some(session) = self.session.as_mut() else {
            return;
        };
        session.conn = None;
        session.suspended_at_us = Some(now_us);
        session.recheck_at_us = None;
        session.retry = Retry::default();
        out.push(HostCommand::Detach);
        out.push(HostCommand::Stream(StreamOp::Stop));
        out.push(HostCommand::Audio(false));
        self.upload(UploadEvent::Linked(None), out);
        self.status_dirty = true;
    }

    pub(super) fn session_deadlines(&mut self, now_us: u64, out: &mut Vec<HostCommand>) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let due = |at_us: Option<u64>| at_us.is_some_and(|at_us| now_us >= at_us);
        if due(session.suspended_at_us.map(|at_us| at_us + RESUME_US)) {
            self.end_session(None, out);
            return;
        }
        let recheck = due(session.recheck_at_us);
        if due(session.retry.at_us) {
            session.retry.at_us = None;
            self.restart_stream(out);
        }
        if recheck {
            self.recheck(now_us, out);
        }
    }

    pub(super) fn recheck(&mut self, now_us: u64, out: &mut Vec<HostCommand>) {
        let Some(conn) = self.session.as_mut().and_then(|session| {
            session.recheck_at_us = Some(now_us + RECHECK_US);
            session.conn
        }) else {
            return;
        };
        if let Some(remote) = self.conns.get(&conn).map(|conn| conn.remote) {
            out.push(HostCommand::WhoIs {
                conn,
                address: remote,
            });
        }
    }

    pub(super) fn rechecked(&mut self, granted: Option<Granted>, out: &mut Vec<HostCommand>) {
        let Some(session) = self.session.as_ref() else {
            return;
        };
        match granted {
            None => self.end_session(Some(EndReason::AccessRevoked), out),
            Some(granted) if granted != session.granted => {
                self.end_session(Some(EndReason::RoleChanged), out);
            }
            Some(_) => {}
        }
    }

    pub(super) fn input_applied(&mut self, now_us: u64, seq: u32) {
        if let Some(session) = self.session.as_mut() {
            session.input_seq = seq;
        }
        self.pulse.input(now_us);
    }
}

pub(super) fn ended(reason: EndReason, by_device: String) -> Msg {
    Msg::Ended(Ended {
        reason: reason.into(),
        by_device,
    })
}
