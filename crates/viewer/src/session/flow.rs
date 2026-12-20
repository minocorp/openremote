use bytes::Bytes;
use openremote_auth::{Fingerprint, approval_code};
use openremote_media::{HostCondition, Role};
use openremote_proto::{known, wire};

use super::{CursorUpdate, LinkId, Phase, Resume, Session, SessionAction, SignFailure, Update, role};
use crate::host::IdentitySource;
use crate::link::ConnectFailure;
use crate::problem::{self, EndCause, Problem, Refusal, Rejection, session_notice, unexpected};
use crate::stream::{Playback, PlaybackEvent};
use crate::transfer::{Abilities, TransferEvent, Transfers};
use crate::version::outdated_side;

pub(super) const RESUME_WINDOW_US: u64 = 30_000_000;
const RESUME_DELAYS_US: [u64; 5] = [250_000, 500_000, 1_000_000, 2_000_000, 4_000_000];
const RATE_LIMIT_RETRY_US: u64 = 1_000_000;
const RATE_LIMIT_RETRIES: u32 = 3;

impl Session {
    pub(super) fn connected(&mut self, fingerprint: Option<Fingerprint>, out: &mut Vec<SessionAction>) {
        let resuming = self.resume.is_some();
        let bundle = self.take_over.is_some() && !self.record.biometric_required && !resuming;
        let Some(link) = self.link.as_mut() else {
            return;
        };
        link.open = true;
        link.fingerprint = fingerprint;
        let mut hello = self.viewer.hello(wire::Purpose::Session);
        hello.prepare_display_id = self.record.last_display;
        if resuming {
            hello.resume_token = self.resume_token.clone();
        }
        self.send(wire::client_message::Msg::Hello(hello), out);
        if bundle {
            self.send_start(out);
        }
    }

    pub(super) fn send_start(&mut self, out: &mut Vec<SessionAction>) {
        let take_over = self.take_over.unwrap_or(false);
        let configure = self.configure.for_start();
        let Some(link) = self.link.as_mut().filter(|link| link.open) else {
            return;
        };
        link.start_sent = true;
        let start = wire::Start {
            configure: Some(configure),
            take_over,
            biometric_signature: link.signature.clone(),
            start_bitrate_bps: self.record.last_bitrate_bps,
        };
        self.send(wire::client_message::Msg::Start(start), out);
    }

    pub(super) fn begin_start(&mut self, out: &mut Vec<SessionAction>) {
        let Some((id, welcome)) = self
            .link
            .as_ref()
            .and_then(|link| Some((link.id, link.welcome.as_deref()?)))
        else {
            return;
        };
        if !welcome.biometric_required {
            self.send_start(out);
        } else if self.viewer.biometric_public_key.is_none() {
            self.end(EndCause::Problem(Problem::BiometricUnsupported), out);
        } else if welcome.biometric_approved {
            self.authenticate(id, out);
        } else {
            self.send_start(out);
        }
    }

    fn authenticate(&mut self, link: LinkId, out: &mut Vec<SessionAction>) {
        self.set_phase(Phase::Authenticating, out);
        out.push(SessionAction::Sign { link });
    }

    pub(super) fn connect_failed(
        &mut self,
        now_us: u64,
        failure: ConnectFailure,
        out: &mut Vec<SessionAction>,
    ) {
        self.link = None;
        match failure {
            ConnectFailure::AlpnMismatch => {
                self.checking_version = true;
                out.push(SessionAction::CheckVersion { pin: self.record.pin });
            }
            ConnectFailure::PinRejected => self.fail(Problem::HostKeyChanged, out),
            _ if self.phase == Phase::Reconnecting => self.resume_failed(now_us),
            ConnectFailure::TimedOut => self.fail(Problem::HostOffline, out),
            ConnectFailure::Other(id) => self.fail(unexpected(&id), out),
        }
    }

    pub(super) fn version_checked(&mut self, info: Option<&wire::VersionInfo>, out: &mut Vec<SessionAction>) {
        if !std::mem::take(&mut self.checking_version) {
            return;
        }
        let problem = info.map_or_else(
            || unexpected("version-info"),
            |info| Problem::UpdateRequired(outdated_side(info, &self.viewer.app_version)),
        );
        self.fail(problem, out);
    }

    pub(super) fn disconnected(&mut self, now_us: u64, out: &mut Vec<SessionAction>) {
        self.close_link(out);
        match self.phase {
            Phase::Preconnecting | Phase::Ready => self.idle(None, out),
            Phase::Starting => self.end(EndCause::Problem(Problem::ConnectionLost), out),
            Phase::Authenticating | Phase::AwaitingApproval { .. } | Phase::AwaitingTakeOver { .. } => {
                self.take_over = Some(false);
                self.set_phase(Phase::Starting, out);
                self.connect(out);
            }
            Phase::Streaming => {
                self.stop_streaming(out);
                self.resume = Some(Resume {
                    since_us: now_us,
                    attempt: 0,
                    next_us: Some(now_us + RESUME_DELAYS_US[0]),
                });
                self.set_phase(Phase::Reconnecting, out);
            }
            Phase::Reconnecting => self.resume_failed(now_us),
            Phase::Idle { .. } | Phase::Ended(_) => {}
        }
    }

    fn resume_failed(&mut self, now_us: u64) {
        if let Some(resume) = self.resume.as_mut() {
            resume.attempt += 1;
            let delay = RESUME_DELAYS_US
                .get(resume.attempt)
                .copied()
                .unwrap_or(RESUME_DELAYS_US[RESUME_DELAYS_US.len() - 1]);
            resume.next_us = Some(now_us + delay);
        }
    }

    pub(super) fn resume_timer(&mut self, now_us: u64, out: &mut Vec<SessionAction>) {
        let Some(resume) = self.resume else {
            return;
        };
        if resume.since_us + RESUME_WINDOW_US <= now_us {
            self.end(EndCause::Problem(Problem::ConnectionLost), out);
        } else if resume.next_us.is_some_and(|next| next <= now_us) {
            self.resume = Some(Resume {
                next_us: None,
                ..resume
            });
            self.connect(out);
        }
    }

    pub(super) fn control(
        &mut self,
        now_us: u64,
        message: wire::server_message::Msg,
        out: &mut Vec<SessionAction>,
    ) {
        use wire::server_message::Msg;
        match message {
            Msg::Welcome(welcome) => self.welcome(welcome, out),
            Msg::Reject(reject) => self.reject(now_us, reject.reason, out),
            Msg::SessionStarted(started) => self.session_started(now_us, started, out),
            Msg::StartRefused(refused) => self.start_refused(&refused, out),
            Msg::StreamStarted(started) => self.stream_started(now_us, started, out),
            Msg::ApprovalDecided(decided) => self.approval_decided(decided.outcome, out),
            Msg::FileOfferAnswer(answer) => {
                self.route_transfers(now_us, TransferEvent::OfferAnswered(answer), out);
            }
            Msg::Ended(ended) => self.ended(&ended, out),
            Msg::Directory(directory) => {
                if self.directory_due.take().is_some() {
                    out.push(SessionAction::Update(Update::Directory(Some(directory))));
                }
            }
            Msg::Presence(_) => {}
        }
    }

    fn welcome(&mut self, welcome: wire::Welcome, out: &mut Vec<SessionAction>) {
        if self.identity == IdentitySource::DirectoryOrQr && welcome.stable_node_id != self.record.node_id {
            self.fail(Problem::HostKeyChanged, out);
            return;
        }
        let Some(link) = self.link.as_mut() else {
            return;
        };
        if self.record.pin.is_none() {
            self.record.pin = link.fingerprint;
        }
        link.resumed = welcome.resumed && self.resume.is_some();
        let resumed = link.resumed;
        link.welcome = Some(Box::new(welcome.clone()));
        self.record.remember_welcome(&welcome);
        self.input.set_prefs(self.record.keyboard_for(self.viewer.os));
        self.remember(out);
        out.push(SessionAction::Update(Update::Welcome(Box::new(welcome))));
        match self.phase {
            Phase::Preconnecting => self.set_phase(Phase::Ready, out),
            Phase::Starting if self.link.as_ref().is_some_and(|link| !link.start_sent) => {
                self.begin_start(out);
            }
            Phase::Reconnecting if resumed => {
                self.resume = None;
                self.set_phase(Phase::Streaming, out);
            }
            Phase::Reconnecting => {
                self.resume = None;
                self.take_over = Some(false);
                self.set_phase(Phase::Starting, out);
                self.begin_start(out);
            }
            _ => {}
        }
    }

    fn reject(&mut self, now_us: u64, reason: i32, out: &mut Vec<SessionAction>) {
        match problem::rejection(reason) {
            Rejection::RateLimited if self.phase == Phase::Reconnecting => {
                self.close_link(out);
                self.resume_failed(now_us);
            }
            Rejection::RateLimited if self.rate_limited < RATE_LIMIT_RETRIES => {
                self.rate_limited += 1;
                self.close_link(out);
                self.retry_at = Some(now_us + RATE_LIMIT_RETRY_US);
            }
            Rejection::RateLimited => self.fail(unexpected("rate-limited"), out),
            Rejection::Problem(problem) => self.fail(problem, out),
        }
    }

    fn session_started(&mut self, now_us: u64, started: wire::SessionStarted, out: &mut Vec<SessionAction>) {
        let Some(link) = self.link.as_ref() else {
            return;
        };
        let id = link.id;
        let resumed = link.resumed;
        let features = link
            .welcome
            .as_ref()
            .map_or_default(|welcome| welcome.features.clone());
        let role = role(started.role);
        self.resume_token = started.resume_token;
        self.take_over = None;
        self.rate_limited = 0;
        if !resumed {
            self.input.restart();
            self.transfers = Transfers::default();
        }
        let control = role == Role::Control && !self.view_only;
        self.input.set_enabled(control);
        out.push(SessionAction::OpenInput { link: id });
        if !resumed || self.playback.is_none() {
            self.playback = Some(Playback::new(self.viewer.shares(&features, wire::Feature::Audio)));
            if let Some(route) = self.path {
                self.play(now_us, PlaybackEvent::Path(route), out);
            }
        }
        let abilities = Abilities {
            control,
            rich: self.viewer.shares(&features, wire::Feature::ClipboardRich),
            files: self.viewer.shares(&features, wire::Feature::Files),
        };
        self.route_transfers(now_us, TransferEvent::Enable(abilities), out);
        self.set_phase(Phase::Streaming, out);
        out.push(SessionAction::Update(Update::Started { role }));
    }

    fn start_refused(&mut self, refused: &wire::StartRefused, out: &mut Vec<SessionAction>) {
        if !matches!(self.phase, Phase::Starting | Phase::Authenticating) {
            return;
        }
        match problem::refusal(refused) {
            Refusal::TakeOver(busy) => self.set_phase(Phase::AwaitingTakeOver { busy }, out),
            Refusal::Authenticate => {
                self.record.biometric_required = true;
                self.remember(out);
                match (self.viewer.biometric_public_key.is_some(), self.link_id()) {
                    (true, Some(link)) => self.authenticate(link, out),
                    _ => self.fail(Problem::BiometricUnsupported, out),
                }
            }
            Refusal::AwaitApproval => match &self.viewer.biometric_public_key {
                Some(key) => {
                    let code = approval_code(&self.record.node_id, key);
                    self.set_phase(Phase::AwaitingApproval { code }, out);
                }
                None => self.fail(Problem::BiometricUnsupported, out),
            },
            Refusal::Problem(problem) => self.fail(problem, out),
        }
    }

    fn approval_decided(&mut self, outcome: i32, out: &mut Vec<SessionAction>) {
        if !matches!(self.phase, Phase::AwaitingApproval { .. }) {
            return;
        }
        match (problem::approval(outcome), self.link_id()) {
            (None, Some(link)) => self.authenticate(link, out),
            (Some(problem), _) => self.fail(problem, out),
            (None, None) => {}
        }
    }

    pub(super) fn signed(&mut self, result: Result<Bytes, SignFailure>, out: &mut Vec<SessionAction>) {
        if self.phase != Phase::Authenticating {
            return;
        }
        match result {
            Ok(signature) => {
                if let Some(link) = self.link.as_mut() {
                    link.signature = signature;
                }
                self.set_phase(Phase::Starting, out);
                self.send_start(out);
            }
            Err(SignFailure::Canceled) => self.end(EndCause::quiet(), out),
            Err(SignFailure::Unavailable) => self.fail(Problem::BiometricUnsupported, out),
            Err(SignFailure::Failed) => self.fail(Problem::BiometricInvalid, out),
        }
    }

    fn stream_started(&mut self, now_us: u64, started: wire::StreamStarted, out: &mut Vec<SessionAction>) {
        let size = started.pixel_size.map_or_default(openremote_media::Size::from);
        self.input.set_stream(started.display_id, size);
        if self.record.last_display != started.display_id {
            self.record.last_display = started.display_id;
            self.remember(out);
        }
        self.play(now_us, PlaybackEvent::StreamStarted(started), out);
        out.push(SessionAction::Update(Update::Stream(started)));
    }

    fn ended(&mut self, ended: &wire::Ended, out: &mut Vec<SessionAction>) {
        match wire::EndReason::try_from(ended.reason) {
            Ok(wire::EndReason::RoleChanged) => {
                self.stop_streaming(out);
                self.resume = None;
                self.take_over = Some(false);
                self.set_phase(Phase::Starting, out);
                self.connect(out);
            }
            Ok(reason) if reason != wire::EndReason::Unspecified => {
                let cause = EndCause::Reason {
                    reason,
                    by_device: ended.by_device.clone(),
                };
                self.end(cause, out);
            }
            _ => self.end(
                EndCause::Problem(unexpected(&format!("ended-{}", ended.reason))),
                out,
            ),
        }
    }

    pub(super) fn host_event(
        &mut self,
        now_us: u64,
        event: wire::host_event::Event,
        out: &mut Vec<SessionAction>,
    ) {
        use wire::host_event::Event;
        match event {
            Event::CursorShape(shape) => {
                out.push(SessionAction::Update(Update::Cursor(CursorUpdate::Shape(shape))));
            }
            Event::CursorSet(set) => out.push(SessionAction::Update(Update::Cursor(CursorUpdate::Set {
                id: set.id,
                visible: set.visible,
            }))),
            Event::FrameDirty(dirty) => self.play(now_us, PlaybackEvent::FrameDirty(dirty), out),
            Event::DisplaysChanged(changed) => {
                out.push(SessionAction::Update(Update::Displays(changed.displays)));
            }
            Event::ClipboardOffer(offer) => {
                self.route_transfers(now_us, TransferEvent::HostOffer(offer), out);
            }
            Event::ConditionsChanged(changed) => {
                let conditions: Vec<HostCondition> = known(&changed.conditions);
                self.record.remember_conditions(&conditions);
                self.remember(out);
                out.push(SessionAction::Update(Update::Notice(session_notice(&conditions))));
            }
            Event::BitrateSettled(settled) => {
                if settled.bps > 0 && settled.bps != self.record.last_bitrate_bps {
                    self.record.last_bitrate_bps = settled.bps;
                    self.remember(out);
                }
            }
        }
    }
}
