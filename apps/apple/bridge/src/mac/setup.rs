use openremote_host::SetupSteps;
use openremote_media::{CallError, PermissionKind};
use openremote_platform_apple::{SettingsPane, open_settings, permissions};
use openremote_proto::ipc::SetupStep;

#[derive(Debug, Clone, Copy)]
pub(crate) struct MacSetup;

impl SetupSteps for MacSetup {
    fn run(&mut self, step: SetupStep) -> Result<(), CallError> {
        match step {
            SetupStep::ScreenPermission => ask(PermissionKind::Screen, SettingsPane::ScreenRecording),
            SetupStep::InputPermission => ask(PermissionKind::Input, SettingsPane::Accessibility),
            SetupStep::RemoteDesktopPermission => Ok(open_settings(SettingsPane::RemoteDesktop)?),
            SetupStep::Unspecified
            | SetupStep::Service
            | SetupStep::TailscaleUnattended
            | SetupStep::PortalConsent
            | SetupStep::VirtualMonitor => Err(CallError::Unsupported),
        }
    }
}

fn ask(kind: PermissionKind, pane: SettingsPane) -> Result<(), CallError> {
    if permissions::request(kind) {
        Ok(())
    } else {
        Ok(open_settings(pane)?)
    }
}
