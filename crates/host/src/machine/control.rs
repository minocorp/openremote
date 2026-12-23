use openremote_auth::{ApprovalAction, ApprovalEvent, ApprovalOutcome, DeviceRequest, Fingerprint};
use openremote_media::{ClipboardFormat, SystemState};
use openremote_proto::ipc::{
    ApprovalRequest, ApprovedDevice, CurrentSession, FailedReason, HostSettings, HostStatus,
    UnsupportedReason,
};
use openremote_proto::wire::{
    ApprovalDecided, ClipboardOffer, ConditionsChanged, EndReason, Feature, FileList, HostEvent, host_event,
    server_message::Msg,
};
use openremote_proto::{WireEnum, known, to_wire};

use super::admission::send;
use super::conn::Viewer;
use super::{ClipboardOp, ConnId, HostCommand, HostMachine, Pull, Save};
use crate::conditions::{conditions, pending_steps, readiness};
use crate::control::{Reply, Request};
use crate::files::{answer_offer, answer_room};
use crate::pairing::pairing_url;
use crate::uploads::{UploadEvent, UploadOp};

impl HostMachine {
    pub(super) fn control(
        &mut self,
        now_us: u64,
        ticket: u64,
        request: Request,
        unix_s: u64,
        out: &mut Vec<HostCommand>,
    ) {
        let reply = match request {
            Request::Subscribe => Reply::Status(Box::new(self.status(now_us))),
            Request::SetEnabled(enabled) => {
                self.set_enabled(enabled, out);
                Reply::Done
            }
            Request::SetHostSettings(settings) => {
                self.config.require_biometric = settings.require_biometric;
                self.config.lock_on_end = settings.lock_on_end;
                self.save_config(out);
                Reply::Done
            }
            Request::DecideApproval { key, approve } => {
                let event = if approve {
                    ApprovalEvent::Approve {
                        key: Fingerprint(key),
                        approved_unix_s: unix_s,
                    }
                } else {
                    ApprovalEvent::Deny(Fingerprint(key))
                };
                found(self.approval(now_us, event, out))
            }
            Request::RemoveApprovedDevice { key } => {
                let key = Fingerprint(key);
                let removed = self.approval(now_us, ApprovalEvent::Remove(key), out);
                if removed && self.config.require_biometric {
                    self.revoke(key, out);
                }
                found(removed)
            }
            Request::EndSession => {
                let active = self.session.is_some();
                self.end_session(Some(EndReason::HostEnded), out);
                found(active)
            }
            Request::RunSetupStep(step) => {
                out.push(HostCommand::RunSetup { ticket, step });
                return;
            }
            Request::GetDiagnostics => {
                out.push(HostCommand::Diagnostics { ticket });
                return;
            }
        };
        out.push(HostCommand::Reply { ticket, reply });
    }

    fn set_enabled(&mut self, enabled: bool, out: &mut Vec<HostCommand>) {
        if self.config.enabled == enabled {
            return;
        }
        self.config.enabled = enabled;
        self.save_config(out);
        if !enabled {
            self.end_session(Some(EndReason::HostDisabled), out);
            let open: Vec<ConnId> = self.conns.keys().copied().collect();
            for conn in open {
                self.close(conn, out);
            }
        }
        self.keep_resident(out);
    }

    fn save_config(&mut self, out: &mut Vec<HostCommand>) {
        out.push(HostCommand::Save(Save::Config(self.config.clone())));
        self.status_dirty = true;
    }

    pub(super) fn request_approval(&mut self, now_us: u64, viewer: &Viewer, out: &mut Vec<HostCommand>) {
        let Some(host_node_id) = self.tailnet.as_ref().map(|node| node.id.clone()) else {
            return;
        };
        self.approval_os
            .insert(Fingerprint::of(&viewer.biometric_key), viewer.os);
        let request = DeviceRequest {
            host_node_id,
            public_key: viewer.biometric_key.clone(),
            device_name: viewer.device_name.clone(),
            user_name: viewer.user_name.clone(),
        };
        self.approval(now_us, ApprovalEvent::Requested(request), out);
    }

    pub(super) fn approval(&mut self, now_us: u64, event: ApprovalEvent, out: &mut Vec<HostCommand>) -> bool {
        let mut actions = Vec::new();
        self.approvals.handle(now_us, event, &mut actions);
        let mut found = true;
        for action in actions {
            match action {
                ApprovalAction::Opened(_) => self.status_dirty = true,
                ApprovalAction::SaveApproved => {
                    out.push(HostCommand::Save(Save::Approved(
                        self.approvals.approved().clone(),
                    )));
                    self.status_dirty = true;
                }
                ApprovalAction::Closed { key, outcome } => self.approval_closed(key, outcome, out),
                ApprovalAction::NotFound(_) => found = false,
            }
        }
        found
    }

    fn approval_closed(&mut self, key: Fingerprint, outcome: ApprovalOutcome, out: &mut Vec<HostCommand>) {
        self.approval_os.remove(&key);
        self.status_dirty = true;
        let outcome = match outcome {
            ApprovalOutcome::Approved => openremote_proto::wire::ApprovalOutcome::Approved,
            ApprovalOutcome::Denied => openremote_proto::wire::ApprovalOutcome::Denied,
            ApprovalOutcome::Expired => openremote_proto::wire::ApprovalOutcome::Expired,
        };
        let waiting: Vec<ConnId> = self
            .conns
            .iter()
            .filter(|(_, conn)| !conn.closing && conn.viewer.as_ref().is_some_and(|viewer| viewer.holds(key)))
            .map(|(&id, _)| id)
            .collect();
        for conn in waiting {
            let decided = ApprovalDecided {
                outcome: outcome.into(),
            };
            send(conn, Msg::ApprovalDecided(decided), out);
        }
    }

    pub(super) fn system(&mut self, state: &SystemState, out: &mut Vec<HostCommand>) {
        let next = conditions(state);
        if next == self.conditions {
            return;
        }
        self.conditions = next;
        self.status_dirty = true;
        if self
            .session
            .as_ref()
            .is_some_and(|session| session.conn.is_some())
        {
            out.push(HostCommand::Event(HostEvent {
                event: Some(host_event::Event::ConditionsChanged(ConditionsChanged {
                    conditions: to_wire(&self.conditions),
                })),
            }));
        }
    }

    pub(super) fn clipboard_changed(&mut self, formats: &[ClipboardFormat], out: &mut Vec<HostCommand>) {
        let Some(session) = self
            .session
            .as_ref()
            .filter(|session| session.conn.is_some() && session.control())
        else {
            return;
        };
        let formats = offered(formats, &session.viewer);
        if formats.is_empty() {
            return;
        }
        let offer_id = self.next_offer;
        self.next_offer += 1;
        out.push(HostCommand::Event(HostEvent {
            event: Some(host_event::Event::ClipboardOffer(ClipboardOffer {
                offer_id,
                formats: to_wire(&formats),
            })),
        }));
        self.host_offer = Some((offer_id, formats));
    }

    pub(super) fn viewer_clipboard(
        &self,
        conn_id: ConnId,
        offer: &ClipboardOffer,
        out: &mut Vec<HostCommand>,
    ) {
        let Some(session) = self
            .session
            .as_ref()
            .filter(|session| session.conn == Some(conn_id) && session.control())
        else {
            return;
        };
        let formats = offered(&known(&offer.formats), &session.viewer);
        if !formats.is_empty() {
            out.push(HostCommand::Clipboard(ClipboardOp::Promise {
                conn: conn_id,
                offer_id: offer.offer_id,
                formats,
            }));
        }
    }

    pub(super) fn pull(&self, conn_id: ConnId, ticket: u64, pull: Pull, out: &mut Vec<HostCommand>) {
        let controls = self
            .session
            .as_ref()
            .is_some_and(|session| session.conn == Some(conn_id) && session.control());
        let offer = self.host_offer.as_ref();
        let allowed = controls
            && match pull {
                Pull::Clipboard { offer_id, format } => {
                    offer.is_some_and(|(id, formats)| *id == offer_id && formats.contains(&format))
                }
                Pull::File { transfer_id } => offer.is_some_and(|(id, formats)| {
                    *id == transfer_id && formats.contains(&ClipboardFormat::Files)
                }),
            };
        out.push(HostCommand::Serve { ticket, allowed });
    }

    pub(super) fn file_offer(&mut self, conn_id: ConnId, files: FileList, out: &mut Vec<HostCommand>) {
        let role = self
            .session
            .as_ref()
            .filter(|session| session.conn == Some(conn_id))
            .map_or(openremote_media::Role::View, |session| session.role);
        let answer = answer_offer(role, self.downloads.is_some(), &files);
        match self.downloads.clone().filter(|_| answer.accepted) {
            Some(folder) => {
                out.push(HostCommand::Upload(UploadOp::Measure {
                    transfer_id: files.transfer_id,
                    folder,
                }));
                self.offers.push((conn_id, files));
            }
            None => send(conn_id, Msg::FileOfferAnswer(answer), out),
        }
    }

    pub(super) fn downloads_measured(
        &mut self,
        transfer_id: u64,
        free_bytes: Option<u64>,
        out: &mut Vec<HostCommand>,
    ) {
        let Some(at) = self
            .offers
            .iter()
            .position(|(_, files)| files.transfer_id == transfer_id)
        else {
            return;
        };
        let (conn_id, files) = self.offers.remove(at);
        let answer = answer_room(&files, self.uploads.queued_bytes(), free_bytes);
        let accepted = answer.accepted;
        send(conn_id, Msg::FileOfferAnswer(answer), out);
        if accepted && let Some(folder) = self.downloads.clone() {
            self.upload(UploadEvent::Accepted { files, folder }, out);
        }
    }

    pub(super) fn forget_uploads(&mut self, out: &mut Vec<HostCommand>) {
        self.offers.clear();
        self.upload(UploadEvent::Forget, out);
    }

    pub(super) fn upload(&mut self, event: UploadEvent, out: &mut Vec<HostCommand>) {
        let mut ops = Vec::new();
        self.uploads.handle(event, &mut ops);
        out.extend(ops.into_iter().map(HostCommand::Upload));
    }

    pub(super) fn status(&self, now_us: u64) -> HostStatus {
        let steps = pending_steps(&self.conditions);
        let unsupported = self.unsupported.or_else(|| {
            self.caps
                .encode
                .is_empty()
                .then_some(UnsupportedReason::NoHardwareEncoder)
        });
        let readiness = readiness(self.tailnet.is_some(), unsupported.is_none(), &steps);
        HostStatus {
            enabled: self.config.enabled,
            backend: self.backend.into(),
            readiness: readiness.into(),
            pending_steps: steps.into_iter().map(i32::from).collect(),
            unsupported: unsupported.map_or(0, i32::from),
            conditions: to_wire(&self.conditions),
            current: self.session.as_ref().map(|session| CurrentSession {
                device_name: session.viewer.device_name.clone(),
                user_name: session.viewer.user_name.clone(),
                device_os: session.viewer.os.into(),
                role: session.role.to_wire(),
                elapsed_ms: now_us.saturating_sub(session.started_us) / 1_000,
            }),
            settings: Some(HostSettings {
                require_biometric: self.config.require_biometric,
                lock_on_end: self.config.lock_on_end,
            }),
            approved_devices: self
                .approvals
                .approved()
                .devices()
                .iter()
                .map(|device| ApprovedDevice {
                    key_sha256: device.key().0.to_vec().into(),
                    device_name: device.device_name.clone(),
                    user_name: device.user_name.clone(),
                    approved_unix_s: device.approved_unix_s,
                })
                .collect(),
            approval_requests: self
                .approvals
                .pending()
                .iter()
                .map(|pending| ApprovalRequest {
                    key_sha256: pending.key.0.to_vec().into(),
                    device_name: pending.device_name.clone(),
                    user_name: pending.user_name.clone(),
                    device_os: self
                        .approval_os
                        .get(&pending.key)
                        .copied()
                        .unwrap_or_default()
                        .into(),
                    code: pending.code.clone(),
                })
                .collect(),
            pairing_url: self.tailnet.as_ref().map_or_default(|node| {
                pairing_url(&self.device.name, &node.id, &node.addresses, &self.host_key)
            }),
        }
    }

    pub(super) fn publish(&mut self, now_us: u64, out: &mut Vec<HostCommand>) {
        self.publish_presence(now_us, out);
        if std::mem::take(&mut self.status_dirty) {
            out.push(HostCommand::Status(self.status(now_us)));
        }
    }
}

fn found(found: bool) -> Reply {
    if found {
        Reply::Done
    } else {
        Reply::Failed {
            reason: FailedReason::NotFound,
            detail: String::new(),
        }
    }
}

fn offered(formats: &[ClipboardFormat], viewer: &Viewer) -> Vec<ClipboardFormat> {
    let rich = viewer.has(Feature::ClipboardRich);
    formats
        .iter()
        .copied()
        .filter(|&format| rich || format == ClipboardFormat::Text)
        .collect()
}
