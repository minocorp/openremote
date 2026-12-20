use openremote_auth::{Access, session_role};
use openremote_media::{
    CallError, DisplayInfo, IndicatorInfo, Link, Negotiated, Role, Size, StreamParams, StreamRequest, Target,
    negotiate,
};
use openremote_proto::WireEnum;
use openremote_proto::wire::{
    Configure, EndReason, Feature, Purpose, Recovery, SessionStarted, Start, StartRefused,
    StreamStarted as StreamStartedMessage, server_message::Msg,
};
use openremote_transport::{Scale, start_bitrate};

use super::admission::send;
use super::conn::Viewer;
use super::session::{Fresh, RECHECK_US, RETRY_US, Retry, Session, Starting, ended};
use super::{Attachment, ClipboardOp, ConnId, HostCommand, HostMachine, StreamOp, SystemOp};
use crate::checks::{Admitted, Biometric, Refusal, StartRequest, check_start};
use crate::conditions::input_allowed;
use crate::media::{EpochInfo, MediaSignal};
use crate::roles::media_role;
use crate::uploads::UploadEvent;

const DEFAULT_FPS: u32 = 60;

impl HostMachine {
    pub(super) fn start(&mut self, now_us: u64, conn_id: ConnId, start: &Start, out: &mut Vec<HostCommand>) {
        let Some(conn) = self.conns.get(&conn_id) else {
            return;
        };
        if conn.purpose != Some(Purpose::Session) || self.is_session_conn(conn_id) {
            return;
        }
        let (Some(granted), Some(viewer)) = (conn.access().and_then(Access::role), conn.viewer.clone())
        else {
            return;
        };
        if self.starting.is_some() {
            self.refuse(now_us, conn_id, Refusal::Busy { can_take_over: false }, out);
            return;
        }
        let configure = start.configure.unwrap_or_default();
        let Some(display) = self.pick_display(configure.display_id).cloned() else {
            self.refuse(now_us, conn_id, Refusal::CaptureFailed, out);
            return;
        };
        let peer = conn.peer.clone().unwrap_or_default();
        let device = conn.device;
        let role = media_role(session_role(granted, input_allowed(&self.conditions)));
        let checked = check_start(&StartRequest {
            biometric: Biometric {
                required: self.config.require_biometric,
                public_key: &viewer.biometric_key,
                signature: &start.biometric_signature,
                exporter: &conn.exporter,
                approved: self.approvals.is_approved(&viewer.biometric_key),
            },
            current: self.session.as_ref().map(|session| &session.peer),
            requester: &peer,
            take_over: start.take_over,
            conditions: &self.conditions,
            host_caps: &self.caps,
            viewer_caps: &viewer.caps,
            target: target(&configure, &viewer, &display),
            link: self.link(&viewer),
        });
        let Admitted {
            taking_over,
            negotiated,
        } = match checked {
            Ok(admitted) => admitted,
            Err(refusal) => {
                if refusal == Refusal::BiometricNotApproved {
                    self.request_approval(now_us, &viewer, out);
                }
                self.refuse(now_us, conn_id, refusal, out);
                return;
            }
        };
        let inherited = if taking_over {
            self.hand_over(&viewer.device_name, out)
        } else {
            None
        };
        let remembered = (start.start_bitrate_bps > 0).then_some(start.start_bitrate_bps);
        let bitrate = start_bitrate(remembered, configure.data_saver);
        out.push(HostCommand::Attach(Attachment {
            conn: conn_id,
            role,
            input_seq: 0,
            fec: viewer.has(Feature::Fec),
            audio: viewer.has(Feature::Audio),
            data_saver: configure.data_saver,
            start_bps: bitrate,
        }));
        let epoch = self.take_epoch();
        begin_stream(epoch, display.id, &negotiated, Scale::Full, bitrate, out);
        self.prepared = None;
        self.starting = Some(Starting::Fresh {
            epoch,
            start: Box::new(Fresh {
                conn: conn_id,
                peer,
                granted,
                role,
                viewer,
                device,
                display: display.id,
                source: display.pixel_size,
                negotiated,
                configure,
                bitrate,
                inherited,
            }),
        });
    }

    fn refuse(&self, now_us: u64, conn_id: ConnId, refusal: Refusal, out: &mut Vec<HostCommand>) {
        let busy = match refusal {
            Refusal::Busy { can_take_over } => self.busy(now_us, conn_id).map(|mut busy| {
                busy.can_take_over = can_take_over;
                busy
            }),
            _ => None,
        };
        let permission = match refusal {
            Refusal::PermissionMissing(kind) => kind.to_wire(),
            _ => 0,
        };
        let refused = StartRefused {
            reason: refusal.reason().into(),
            busy,
            permission,
        };
        send(conn_id, Msg::StartRefused(refused), out);
    }

    fn hand_over(&mut self, by_device: &str, out: &mut Vec<HostCommand>) -> Option<Session> {
        let mut old = self.session.take()?;
        if let Some(conn) = old.conn.take() {
            send(conn, ended(EndReason::TakenOver, by_device.to_owned()), out);
            self.close(conn, out);
            out.push(HostCommand::Detach);
        }
        out.push(HostCommand::Stream(StreamOp::Stop));
        out.push(HostCommand::Audio(false));
        self.forget_uploads(out);
        Some(old)
    }

    pub(super) fn link(&self, viewer: &Viewer) -> Link {
        Link {
            ltr: viewer.has(Feature::LtrRecovery) && self.caps.encode.iter().any(|cap| cap.ltr),
            refine: viewer.has(Feature::Refine),
        }
    }

    pub(super) fn pick_display(&self, id: u32) -> Option<&DisplayInfo> {
        self.displays
            .iter()
            .find(|display| id != 0 && display.id == id)
            .or_else(|| self.displays.iter().find(|display| display.is_primary))
            .or_else(|| self.displays.first())
    }

    pub(super) fn stream_started(
        &mut self,
        now_us: u64,
        epoch: u16,
        result: Result<StreamParams, CallError>,
        out: &mut Vec<HostCommand>,
    ) {
        if self
            .starting
            .as_ref()
            .is_none_or(|starting| starting.epoch() != epoch)
        {
            return;
        }
        let Some(starting) = self.starting.take() else {
            return;
        };
        match (starting, result) {
            (Starting::Fresh { start, .. }, Ok(params)) => self.activate(now_us, epoch, *start, &params, out),
            (Starting::Fresh { start, .. }, Err(_)) => self.start_failed(*start, out),
            (Starting::Session { .. }, Ok(params)) => {
                if let Some(session) = self.session.as_ref()
                    && let Some(conn) = session.conn
                {
                    let message = stream_started(epoch, session.display, &session.negotiated, &params);
                    send(conn, Msg::StreamStarted(message), out);
                }
            }
            (Starting::Session { .. }, Err(_)) => self.capture_failed(now_us, out),
        }
    }

    fn activate(
        &mut self,
        now_us: u64,
        epoch: u16,
        fresh: Fresh,
        params: &StreamParams,
        out: &mut Vec<HostCommand>,
    ) {
        let Fresh {
            conn,
            peer,
            granted,
            role,
            viewer,
            device,
            display,
            source,
            negotiated,
            configure,
            bitrate,
            inherited,
        } = fresh;
        if self.conns.get(&conn).is_none_or(|conn| conn.closing) {
            out.push(HostCommand::Detach);
            out.push(HostCommand::Stream(StreamOp::Stop));
            if let Some(old) = inherited {
                self.end_processing(&old, true, out);
            }
            return;
        }
        let was_control = inherited.as_ref().map(Session::control);
        let session = Session {
            id: self.tokens.session_id(),
            token: self.tokens.token(),
            device,
            conn: Some(conn),
            suspended_at_us: None,
            peer,
            granted,
            role,
            viewer,
            started_us: now_us,
            epoch,
            display,
            source,
            negotiated,
            configure,
            scale: Scale::Full,
            bitrate,
            retry: Retry::default(),
            shown: false,
            fitted: inherited.as_ref().and_then(|old| old.fitted),
            virtual_display: inherited.as_ref().and_then(|old| old.virtual_display),
            recheck_at_us: Some(now_us + RECHECK_US),
            input_seq: 0,
        };
        let indicator = IndicatorInfo {
            device_name: session.viewer.device_name.clone(),
            user_name: session.viewer.user_name.clone(),
            role,
        };
        let audio = session.viewer.has(Feature::Audio);
        let message = stream_started(epoch, display, &session.negotiated, params);
        self.session = Some(session);
        self.upload(UploadEvent::Linked(Some(conn)), out);
        self.send_session_started(conn, out);
        send(conn, Msg::StreamStarted(message), out);
        if was_control.is_none() {
            out.push(HostCommand::System(SystemOp::HoldAwake(true)));
        }
        out.push(HostCommand::System(SystemOp::Indicator(Some(indicator))));
        if audio {
            out.push(HostCommand::Audio(true));
        }
        let control = role == Role::Control;
        if was_control != Some(control) {
            out.push(HostCommand::Clipboard(if control {
                ClipboardOp::Watch
            } else {
                ClipboardOp::Unwatch
            }));
        }
        self.status_dirty = true;
    }

    fn start_failed(&mut self, fresh: Fresh, out: &mut Vec<HostCommand>) {
        out.push(HostCommand::Detach);
        let refused = StartRefused {
            reason: Refusal::CaptureFailed.reason().into(),
            busy: None,
            permission: 0,
        };
        send(fresh.conn, Msg::StartRefused(refused), out);
        if let Some(old) = fresh.inherited {
            self.end_processing(&old, true, out);
        }
    }

    pub(super) fn send_session_started(&self, conn: ConnId, out: &mut Vec<HostCommand>) {
        if let Some(session) = self.session.as_ref() {
            let started = SessionStarted {
                session_id: session.id.to_vec().into(),
                resume_token: session.token.to_vec().into(),
                role: session.role.to_wire(),
            };
            send(conn, Msg::SessionStarted(started), out);
        }
    }

    pub(super) fn attach(&self, conn: ConnId, out: &mut Vec<HostCommand>) {
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let audio = session.viewer.has(Feature::Audio);
        out.push(HostCommand::Attach(Attachment {
            conn,
            role: session.role,
            input_seq: session.input_seq,
            fec: session.viewer.has(Feature::Fec),
            audio,
            data_saver: session.configure.data_saver,
            start_bps: session.bitrate,
        }));
        if audio {
            out.push(HostCommand::Audio(true));
        }
    }

    pub(super) fn restart_stream(&mut self, out: &mut Vec<HostCommand>) {
        let Some(session) = self.session.as_ref().filter(|session| session.conn.is_some()) else {
            return;
        };
        let Some(display) = self.pick_display(session.display).cloned() else {
            return;
        };
        let negotiated = negotiate(
            &self.caps,
            &session.viewer.caps,
            target(&session.configure, &session.viewer, &display),
            self.link(&session.viewer),
        )
        .unwrap_or(session.negotiated);
        let epoch = self.take_epoch();
        let Some(session) = self.session.as_mut() else {
            return;
        };
        session.epoch = epoch;
        session.display = display.id;
        session.source = display.pixel_size;
        session.negotiated = negotiated;
        session.shown = false;
        let (scale, bitrate) = (session.scale, session.bitrate);
        self.starting = Some(Starting::Session { epoch });
        out.push(HostCommand::Stream(StreamOp::Stop));
        begin_stream(epoch, display.id, &negotiated, scale, bitrate, out);
    }

    pub(super) fn stream_failed(&mut self, now_us: u64, epoch: u16, out: &mut Vec<HostCommand>) {
        let current = self
            .session
            .as_ref()
            .is_some_and(|session| session.epoch == epoch);
        if current && self.starting.is_none() {
            self.capture_failed(now_us, out);
        }
    }

    fn capture_failed(&mut self, now_us: u64, out: &mut Vec<HostCommand>) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        if session.retry.used {
            self.end_session(Some(EndReason::CaptureLost), out);
        } else {
            session.retry = Retry {
                used: true,
                at_us: Some(now_us + RETRY_US),
            };
            out.push(HostCommand::Stream(StreamOp::Stop));
        }
    }

    pub(super) fn first_frame_sent(&mut self, epoch: u16, out: &mut Vec<HostCommand>) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        if session.epoch != epoch || session.shown {
            return;
        }
        session.shown = true;
        session.retry.used = false;
        self.fit_display(out);
    }

    pub(super) fn rescale(&mut self, scale: Scale, out: &mut Vec<HostCommand>) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        if session.scale != scale {
            session.scale = scale;
            self.restart_stream(out);
        }
    }

    pub(super) fn bitrate(&mut self, bps: u32) {
        if let Some(session) = self.session.as_mut() {
            session.bitrate = bps;
        }
    }
}

fn begin_stream(
    epoch: u16,
    display: u32,
    negotiated: &Negotiated,
    scale: Scale,
    bitrate: u32,
    out: &mut Vec<HostCommand>,
) {
    out.push(HostCommand::Media(MediaSignal::Epoch(EpochInfo {
        epoch,
        full_size: negotiated.pixel_size,
        max_fps: negotiated.fps,
        ltr: negotiated.ltr,
        refine: negotiated.refine,
    })));
    out.push(HostCommand::Stream(StreamOp::Start(StreamRequest {
        epoch,
        display,
        codec: negotiated.codec,
        chroma: negotiated.chroma,
        bit_depth: negotiated.bit_depth,
        pixel_size: scaled(negotiated.pixel_size, scale),
        fps: negotiated.fps,
        bitrate,
        ltr: negotiated.ltr,
    })));
}

pub(super) fn target(configure: &Configure, viewer: &Viewer, display: &DisplayInfo) -> Target {
    let wanted = if configure.max_fps > 0 {
        configure.max_fps
    } else {
        viewer
            .screen
            .map(|screen| screen.refresh_millihz.div_ceil(1_000))
            .filter(|&fps| fps > 0)
            .unwrap_or(DEFAULT_FPS)
    };
    let refresh = display.refresh_millihz.div_ceil(1_000);
    Target {
        pixel_size: display.pixel_size,
        fps: if refresh > 0 { wanted.min(refresh) } else { wanted },
    }
}

pub(super) fn scaled(size: Size, scale: Scale) -> Size {
    let shrink = |side: u32| (u64::from(side) * u64::from(scale.milli()) / 1_000).max(2);
    let even = |side: u64| u32::try_from(side & !1).unwrap_or(u32::MAX);
    Size::new(even(shrink(size.w)), even(shrink(size.h)))
}

fn stream_started(
    epoch: u16,
    display: u32,
    negotiated: &Negotiated,
    params: &StreamParams,
) -> StreamStartedMessage {
    let recovery = if params.ltr && negotiated.ltr {
        Recovery::Ltr
    } else {
        Recovery::Keyframe
    };
    StreamStartedMessage {
        epoch: u32::from(epoch),
        display_id: display,
        codec: params.codec.to_wire(),
        chroma: params.chroma.to_wire(),
        bit_depth: u32::from(params.bit_depth),
        pixel_size: Some(params.pixel_size.into()),
        max_fps: params.fps,
        color: params.color.to_wire(),
        recovery: recovery.into(),
        refine: negotiated.refine,
    }
}
