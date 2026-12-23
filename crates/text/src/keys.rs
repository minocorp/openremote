use openremote_proto::{ipc, ui, wire};

type Kind = ui::problem::Problem;

pub fn problem_key(problem: &Kind) -> &'static str {
    match problem {
        Kind::TailscaleNotInstalled(()) => "problem.tailscale_not_installed",
        Kind::TailscaleStopped(()) => "problem.tailscale_stopped",
        Kind::TailscaleNeedsLogin(()) => "problem.tailscale_needs_login",
        Kind::HostOffline(_) => "problem.host_offline",
        Kind::UnattendedRequired(()) => "problem.unattended_required",
        Kind::NotAllowed(hint) => match hint.hint {
            Some(ui::deny_hint::Hint::HostTagged(_)) => "problem.not_allowed.host_tagged",
            Some(ui::deny_hint::Hint::OtherOwner(_)) => "problem.not_allowed.other_owner",
            Some(ui::deny_hint::Hint::Unknown(())) | None => "problem.not_allowed.unknown",
        },
        Kind::HostDisabled(()) => "problem.host_disabled",
        Kind::HostKeyChanged(()) => "problem.host_key_changed",
        Kind::UpdateRequired(side) if *side == i32::from(ui::Side::Host) => "problem.update_required.host",
        Kind::UpdateRequired(_) => "problem.update_required.viewer",
        Kind::HostBusy(_) => "problem.host_busy",
        Kind::BiometricUnsupported(()) => "problem.biometric_unsupported",
        Kind::BiometricInvalid(()) => "problem.biometric_invalid",
        Kind::ApprovalDenied(()) => "problem.approval_denied",
        Kind::ApprovalExpired(()) => "problem.approval_expired",
        Kind::PermissionMissing(kind) if *kind == i32::from(wire::PermissionKind::Input) => {
            "problem.permission_missing.input"
        }
        Kind::PermissionMissing(_) => "problem.permission_missing.screen",
        Kind::LockedUnviewable(()) => "problem.locked_unviewable",
        Kind::HostNeedsConsent(()) => "problem.host_needs_consent",
        Kind::CaptureFailed(()) => "problem.capture_failed",
        Kind::NoUsableCodec(()) => "problem.no_usable_codec",
        Kind::Relayed(()) => "problem.relayed",
        Kind::ConnectionLost(()) => "problem.connection_lost",
        Kind::HostNotManageable(()) => "problem.host_not_manageable",
        Kind::Unexpected(_) => "problem.unexpected",
        Kind::PairingCodeInvalid(()) => "problem.pairing_code_invalid",
        Kind::NameNotFound(()) => "problem.name_not_found",
        Kind::HostUnreachable(()) => "problem.host_unreachable",
        Kind::PairingKeyMismatch(()) => "problem.pairing_key_mismatch",
    }
}

pub(crate) fn end_key(reason: wire::EndReason) -> Option<&'static str> {
    match reason {
        wire::EndReason::TakenOver => Some("end.taken_over"),
        wire::EndReason::HostEnded => Some("end.host_ended"),
        wire::EndReason::HostDisabled => Some("end.host_disabled"),
        wire::EndReason::AccessRevoked => Some("end.access_revoked"),
        wire::EndReason::CaptureLost => Some("end.capture_lost"),
        wire::EndReason::HostShuttingDown => Some("end.host_shutting_down"),
        wire::EndReason::ViewerLeft | wire::EndReason::RoleChanged | wire::EndReason::Unspecified => None,
    }
}

pub(crate) fn deny_hint_key(hint: Option<&ui::DenyHint>) -> &'static str {
    match hint.and_then(|hint| hint.hint.as_ref()) {
        Some(ui::deny_hint::Hint::HostTagged(_)) => "deny_hint.host_tagged.short",
        Some(ui::deny_hint::Hint::OtherOwner(_)) => "deny_hint.other_owner.short",
        Some(ui::deny_hint::Hint::Unknown(())) | None => "deny_hint.unknown.short",
    }
}

pub(crate) fn setup_step_key(step: ipc::SetupStep) -> &'static str {
    match step {
        ipc::SetupStep::ScreenPermission => "setup_step.screen_permission",
        ipc::SetupStep::InputPermission => "setup_step.input_permission",
        ipc::SetupStep::RemoteDesktopPermission => "setup_step.remote_desktop_permission",
        ipc::SetupStep::TailscaleUnattended => "setup_step.tailscale_unattended",
        ipc::SetupStep::PortalConsent => "setup_step.portal_consent",
        ipc::SetupStep::VirtualMonitor => "setup_step.virtual_monitor",
        ipc::SetupStep::Service | ipc::SetupStep::Unspecified => "setup_step.service",
    }
}

pub(crate) fn setup_step_fields(access: ui::InputAccess) -> (&'static str, &'static str) {
    match access {
        ui::InputAccess::Unspecified => ("title", "sentence"),
        ui::InputAccess::DeviceControl => ("title_device_control", "sentence_device_control"),
        ui::InputAccess::Override => ("title_override", "sentence_override"),
        ui::InputAccess::OverrideLimited => ("title_override", "sentence_override_limited"),
    }
}

pub(crate) fn readiness_key(host: &ipc::HostStatus) -> Option<&'static str> {
    if !host.enabled {
        return None;
    }
    match host.readiness() {
        ipc::Readiness::WaitingForTailnet => Some("readiness.waiting_for_tailnet"),
        ipc::Readiness::NeedsSetup => Some("readiness.needs_setup"),
        ipc::Readiness::ViewOnly => Some("readiness.view_only"),
        ipc::Readiness::Ready => Some("readiness.ready"),
        ipc::Readiness::Unsupported => Some("readiness.unsupported"),
        ipc::Readiness::Unspecified => None,
    }
}

pub(crate) fn file_refusal_key(refusal: wire::FileRefusal) -> Option<&'static str> {
    match refusal {
        wire::FileRefusal::NotAllowed => Some("file_refusal.not_allowed.title"),
        wire::FileRefusal::NoSpace => Some("file_refusal.no_space.title"),
        wire::FileRefusal::InvalidName => Some("file_refusal.invalid_name.title"),
        wire::FileRefusal::Unavailable => Some("file_refusal.unavailable.title"),
        wire::FileRefusal::Unspecified => None,
    }
}

pub(crate) fn os_key(os: wire::Os) -> Option<&'static str> {
    match os {
        wire::Os::Macos => Some("os.macos"),
        wire::Os::Ios => Some("os.ios"),
        wire::Os::Ipados => Some("os.ipados"),
        wire::Os::Windows => Some("os.windows"),
        wire::Os::Linux => Some("os.linux"),
        wire::Os::Unspecified => None,
    }
}

pub(crate) fn path_key(path: ui::Path) -> Option<&'static str> {
    match path {
        ui::Path::Direct => Some("path.direct"),
        ui::Path::PeerRelay => Some("path.peer_relay"),
        ui::Path::Derp => Some("path.derp"),
        ui::Path::Unspecified => None,
    }
}

pub(crate) fn online_key(path: ui::Path) -> Option<&'static str> {
    match path {
        ui::Path::Direct => Some("machine.status.online.direct"),
        ui::Path::PeerRelay => Some("machine.status.online.peer_relay"),
        ui::Path::Derp => Some("machine.status.online.derp"),
        ui::Path::Unspecified => None,
    }
}

pub(crate) fn codec_key(codec: wire::Codec) -> Option<&'static str> {
    match codec {
        wire::Codec::H264 => Some("codec.h264"),
        wire::Codec::Hevc => Some("codec.hevc"),
        wire::Codec::Unspecified => None,
    }
}
