use std::mem;
use std::net::SocketAddr;

use openremote_auth::{Access, Fingerprint, Peer, allow, can_take_over, session_role};
use openremote_media::DisplayInfo;
use openremote_proto::wire::{
    Busy, ClientMessage, Directory, DisplayKind, Feature, Hello, Presence, Purpose, Reject, RejectReason,
    ServerMessage, Welcome, client_message, server_message::Msg,
};
use openremote_proto::{WireEnum, to_wire};

use super::conn::{Conn, Verdict, Viewer};
use super::session::{RESUME_US, ended};
use super::{ConnId, HostCommand, HostMachine, PROTOCOL_MINOR};
use crate::conditions::input_allowed;
use crate::media::MediaSignal;
use crate::roles::media_role;
use crate::uploads::UploadEvent;

const PROBE_LINGER_US: u64 = 2_000_000;
const MAX_WATCHERS: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PresenceKey {
    session: Option<([u8; 16], i32)>,
    conditions: Vec<i32>,
    input_seq: u64,
}

pub(super) fn send(conn: ConnId, msg: Msg, out: &mut Vec<HostCommand>) {
    out.push(HostCommand::Send {
        conn,
        message: ServerMessage { msg: Some(msg) },
    });
}

impl HostMachine {
    pub(super) fn close(&mut self, conn_id: ConnId, out: &mut Vec<HostCommand>) {
        if let Some(conn) = self.conns.get_mut(&conn_id)
            && !conn.closing
        {
            conn.closing = true;
            conn.close_at_us = None;
            out.push(HostCommand::Close(conn_id));
        }
    }

    pub(super) fn accepted(
        &mut self,
        now_us: u64,
        conn: ConnId,
        remote: SocketAddr,
        device: Fingerprint,
        exporter: [u8; 32],
        out: &mut Vec<HostCommand>,
    ) {
        let verdict = if self.limiter.admit(now_us, remote.ip()) {
            out.push(HostCommand::WhoIs {
                conn,
                address: remote,
            });
            Verdict::Pending
        } else {
            Verdict::RateLimited
        };
        self.conns
            .insert(conn, Conn::new(remote, device, exporter, verdict));
    }

    pub(super) fn whois(
        &mut self,
        now_us: u64,
        conn_id: ConnId,
        peer: Option<Peer>,
        out: &mut Vec<HostCommand>,
    ) {
        let access = self
            .tailnet
            .as_ref()
            .map_or(Access::Denied, |node| allow(&node.peer, peer.as_ref()));
        let Some(conn) = self.conns.get_mut(&conn_id) else {
            return;
        };
        if conn.verdict != Verdict::Pending {
            if self.session.as_ref().and_then(|session| session.conn) == Some(conn_id) {
                self.rechecked(access.role(), out);
            }
            return;
        }
        conn.verdict = if access == Access::Denied {
            Verdict::Denied
        } else {
            Verdict::Allowed(access)
        };
        conn.peer = peer;
        for message in mem::take(&mut conn.queued) {
            self.client(now_us, conn_id, message, out);
        }
    }

    pub(super) fn client(
        &mut self,
        now_us: u64,
        conn_id: ConnId,
        message: ClientMessage,
        out: &mut Vec<HostCommand>,
    ) {
        let Some(conn) = self.conns.get_mut(&conn_id) else {
            return;
        };
        if conn.closing {
            return;
        }
        if conn.verdict == Verdict::Pending {
            conn.queued.push(message);
            return;
        }
        let welcomed = conn.purpose.is_some();
        let Some(msg) = message.msg else {
            return;
        };
        match msg {
            client_message::Msg::Hello(hello) => self.hello(now_us, conn_id, &hello, out),
            _ if !welcomed => {}
            client_message::Msg::Start(start) => self.start(now_us, conn_id, &start, out),
            client_message::Msg::Configure(configure) => self.configure(conn_id, configure, out),
            client_message::Msg::KeyframeRequest(_) => {
                self.to_media(conn_id, MediaSignal::KeyframeRequest, out);
            }
            client_message::Msg::ViewerReport(report) => {
                self.to_media(conn_id, MediaSignal::ViewerReport(report.decode_backlog_max), out);
            }
            client_message::Msg::ClipboardOffer(offer) => self.viewer_clipboard(conn_id, &offer, out),
            client_message::Msg::FileOffer(offer) => {
                self.file_offer(conn_id, offer.files.unwrap_or_default(), out);
            }
            client_message::Msg::DirectoryRequest(_) => self.directory_request(conn_id, out),
            client_message::Msg::Goodbye(_) => self.goodbye(conn_id, out),
        }
    }

    fn to_media(&self, conn_id: ConnId, signal: MediaSignal, out: &mut Vec<HostCommand>) {
        if self.is_session_conn(conn_id) {
            out.push(HostCommand::Media(signal));
        }
    }

    pub(super) fn is_session_conn(&self, conn_id: ConnId) -> bool {
        self.session
            .as_ref()
            .is_some_and(|session| session.conn == Some(conn_id))
    }

    fn hello(&mut self, now_us: u64, conn_id: ConnId, hello: &Hello, out: &mut Vec<HostCommand>) {
        let Some(conn) = self.conns.get(&conn_id) else {
            return;
        };
        if conn.purpose.is_some() {
            return;
        }
        let refusal = match conn.verdict {
            Verdict::RateLimited => Some(RejectReason::RateLimited),
            Verdict::Pending | Verdict::Denied => Some(RejectReason::NotAllowed),
            Verdict::Allowed(_) if !self.config.enabled => Some(RejectReason::HostDisabled),
            Verdict::Allowed(_) if hello.protocol_minor < self.min_viewer_minor => {
                Some(RejectReason::ViewerTooOld)
            }
            Verdict::Allowed(_) => None,
        };
        if let Some(reason) = refusal {
            send(
                conn_id,
                Msg::Reject(Reject {
                    reason: reason.into(),
                }),
                out,
            );
            self.close(conn_id, out);
            return;
        }
        let viewer = Viewer::new(hello, conn.peer.as_ref().unwrap_or(&Peer::default()));
        let purpose = match Purpose::try_from(hello.purpose) {
            Ok(Purpose::Session) => Purpose::Session,
            Ok(Purpose::Watch) => Purpose::Watch,
            Ok(Purpose::Probe | Purpose::Unspecified) | Err(_) => Purpose::Probe,
        };
        if let Some(conn) = self.conns.get_mut(&conn_id) {
            conn.purpose = Some(purpose);
            conn.viewer = Some(viewer);
        }
        match purpose {
            Purpose::Session
                if !hello.resume_token.is_empty()
                    && self.resume(now_us, conn_id, &hello.resume_token, out) => {}
            Purpose::Session => {
                self.welcome(now_us, conn_id, false, out);
                self.prepare(conn_id, hello.prepare_display_id, out);
            }
            Purpose::Watch => {
                self.welcome(now_us, conn_id, false, out);
                let presence = self.presence(now_us, conn_id);
                send(conn_id, Msg::Presence(presence), out);
                self.cap_watchers(out);
            }
            Purpose::Probe | Purpose::Unspecified => {
                self.welcome(now_us, conn_id, false, out);
                if let Some(conn) = self.conns.get_mut(&conn_id) {
                    conn.close_at_us = Some(now_us + PROBE_LINGER_US);
                }
            }
        }
    }

    pub(super) fn welcome(&self, now_us: u64, conn_id: ConnId, resumed: bool, out: &mut Vec<HostCommand>) {
        let Some(conn) = self.conns.get(&conn_id) else {
            return;
        };
        let granted = conn
            .access()
            .and_then(Access::role)
            .unwrap_or(openremote_auth::Role::View);
        let role = media_role(session_role(granted, input_allowed(&self.conditions)));
        let key = conn
            .viewer
            .as_ref()
            .map_or_default(|viewer| viewer.biometric_key.as_slice());
        let welcome = Welcome {
            protocol_minor: PROTOCOL_MINOR,
            app_version: self.device.app_version.clone(),
            host_name: self.device.name.clone(),
            host_os: self.device.os.into(),
            stable_node_id: self.tailnet.as_ref().map_or_default(|node| node.id.clone()),
            role: role.to_wire(),
            displays: self.wire_displays(),
            encode_caps: Some(openremote_proto::wire::CodecCaps::from_encoders(&self.caps)),
            features: self.features().into_iter().map(i32::from).collect(),
            biometric_required: self.config.require_biometric,
            busy: self.busy(now_us, conn_id),
            conditions: to_wire(&self.conditions),
            resumed,
            biometric_approved: !key.is_empty() && self.approvals.is_approved(key),
        };
        send(conn_id, Msg::Welcome(welcome), out);
    }

    pub(super) fn features(&self) -> Vec<Feature> {
        let mut features = Vec::new();
        if self.caps.encode.iter().any(|cap| cap.ltr) {
            features.push(Feature::LtrRecovery);
        }
        features.extend([
            Feature::Fec,
            Feature::Refine,
            Feature::Audio,
            Feature::ClipboardRich,
        ]);
        if self.downloads.is_some() {
            features.push(Feature::Files);
        }
        features.extend([Feature::VirtualDisplay, Feature::Biometric]);
        features
    }

    pub(super) fn wire_displays(&self) -> Vec<openremote_proto::wire::Display> {
        self.displays
            .iter()
            .map(|info| openremote_proto::wire::Display::from_info(info, self.display_kind(info)))
            .collect()
    }

    fn display_kind(&self, info: &DisplayInfo) -> DisplayKind {
        if Some(info.id) == self.resident.id() {
            DisplayKind::ResidentVirtual
        } else if self.session.as_ref().and_then(|session| session.virtual_display) == Some(info.id) {
            DisplayKind::SessionVirtual
        } else {
            DisplayKind::Physical
        }
    }

    pub(super) fn busy(&self, now_us: u64, conn_id: ConnId) -> Option<Busy> {
        let session = self
            .session
            .as_ref()
            .filter(|session| session.conn != Some(conn_id))?;
        let requester = self.conns.get(&conn_id).and_then(|conn| conn.peer.as_ref());
        Some(Busy {
            device_name: session.viewer.device_name.clone(),
            user_name: session.viewer.user_name.clone(),
            elapsed_ms: now_us.saturating_sub(session.started_us) / 1_000,
            can_take_over: requester.is_some_and(|requester| can_take_over(&session.peer, requester)),
            role: session.role.to_wire(),
            device_os: session.viewer.os.into(),
        })
    }

    pub(super) fn presence(&self, now_us: u64, conn_id: ConnId) -> Presence {
        Presence {
            busy: self.busy(now_us, conn_id),
            conditions: to_wire(&self.conditions),
            input_seq: self.pulse.seq(),
        }
    }

    pub(super) fn presence_key(&self) -> PresenceKey {
        PresenceKey {
            session: self
                .session
                .as_ref()
                .map(|session| (session.id, session.role.to_wire())),
            conditions: to_wire(&self.conditions),
            input_seq: self.pulse.seq(),
        }
    }

    pub(super) fn publish_presence(&mut self, now_us: u64, out: &mut Vec<HostCommand>) {
        let key = self.presence_key();
        if self.presence_sent.as_ref() == Some(&key) {
            return;
        }
        self.presence_sent = Some(key);
        for conn_id in self.watchers() {
            let presence = self.presence(now_us, conn_id);
            send(conn_id, Msg::Presence(presence), out);
        }
    }

    fn watchers(&self) -> Vec<ConnId> {
        self.conns
            .iter()
            .filter(|(_, conn)| conn.purpose == Some(Purpose::Watch) && !conn.closing)
            .map(|(&id, _)| id)
            .collect()
    }

    fn cap_watchers(&mut self, out: &mut Vec<HostCommand>) {
        let watchers = self.watchers();
        for &oldest in watchers.iter().take(watchers.len().saturating_sub(MAX_WATCHERS)) {
            self.close(oldest, out);
        }
    }

    pub(super) fn close_expired_probes(&mut self, now_us: u64, out: &mut Vec<HostCommand>) {
        let expired: Vec<ConnId> = self
            .conns
            .iter()
            .filter(|(_, conn)| conn.close_at_us.is_some_and(|at_us| at_us <= now_us))
            .map(|(&id, _)| id)
            .collect();
        for conn in expired {
            self.close(conn, out);
        }
    }

    fn prepare(&mut self, conn_id: ConnId, display: u32, out: &mut Vec<HostCommand>) {
        if self.session.is_some() || self.starting.is_some() {
            return;
        }
        if let Some(display) = self.pick_display(display).map(|display| display.id) {
            self.prepared = Some(conn_id);
            out.push(HostCommand::Stream(super::StreamOp::Prepare(display)));
        }
    }

    fn resume(&mut self, now_us: u64, conn_id: ConnId, token: &[u8], out: &mut Vec<HostCommand>) -> bool {
        let Some(conn) = self.conns.get(&conn_id) else {
            return false;
        };
        let granted = conn.access().and_then(Access::role);
        let device = conn.device;
        let Some(session) = self.session.as_ref() else {
            return false;
        };
        let fresh = session
            .suspended_at_us
            .is_none_or(|at_us| now_us < at_us + RESUME_US);
        if session.token.as_slice() != token
            || session.device != device
            || granted != Some(session.granted)
            || !fresh
        {
            return false;
        }
        if let Some(old) = session.conn {
            self.close(old, out);
            self.suspend(now_us, out);
        }
        let token = self.tokens.token();
        let Some(session) = self.session.as_mut() else {
            return false;
        };
        session.conn = Some(conn_id);
        session.suspended_at_us = None;
        session.token = token;
        session.recheck_at_us = Some(now_us + super::session::RECHECK_US);
        self.status_dirty = true;
        self.upload(UploadEvent::Linked(Some(conn_id)), out);
        self.welcome(now_us, conn_id, true, out);
        self.send_session_started(conn_id, out);
        self.attach(conn_id, out);
        self.restart_stream(out);
        true
    }

    pub(super) fn closed(&mut self, now_us: u64, conn_id: ConnId, out: &mut Vec<HostCommand>) {
        self.conns.remove(&conn_id);
        if self.prepared == Some(conn_id) {
            self.prepared = None;
            if self.session.is_none() && self.starting.is_none() {
                out.push(HostCommand::Stream(super::StreamOp::Stop));
            }
        }
        if self.is_session_conn(conn_id) {
            self.suspend(now_us, out);
        }
    }

    fn goodbye(&mut self, conn_id: ConnId, out: &mut Vec<HostCommand>) {
        if self.is_session_conn(conn_id) {
            self.end_session(Some(openremote_proto::wire::EndReason::ViewerLeft), out);
        } else {
            send(
                conn_id,
                ended(openremote_proto::wire::EndReason::ViewerLeft, String::new()),
                out,
            );
            self.close(conn_id, out);
        }
    }

    fn directory_request(&self, conn_id: ConnId, out: &mut Vec<HostCommand>) {
        let Some(conn) = self.conns.get(&conn_id) else {
            return;
        };
        if conn.access().is_some_and(Access::sees_directory) {
            out.push(HostCommand::FetchDirectory(conn_id));
        } else {
            send(conn_id, Msg::Directory(Directory::default()), out);
        }
    }

    pub(super) fn directory_fetched(
        &self,
        conn_id: ConnId,
        directory: Directory,
        out: &mut Vec<HostCommand>,
    ) {
        if self.conns.get(&conn_id).is_some_and(|conn| !conn.closing) {
            send(conn_id, Msg::Directory(directory), out);
        }
    }
}
