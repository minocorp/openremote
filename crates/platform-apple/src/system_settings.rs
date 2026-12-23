use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSProcessInfo, NSString, NSURL};

use crate::error::AppleError;

const PRIVACY: &str = "x-apple.systempreferences:com.apple.preference.security?";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsPane {
    ScreenRecording,
    Accessibility,
    RemoteDesktop,
}

impl SettingsPane {
    const fn anchor(self) -> &'static str {
        match self {
            Self::ScreenRecording => "Privacy_ScreenCapture",
            Self::Accessibility => "Privacy_Accessibility",
            Self::RemoteDesktop => "Privacy_RemoteDesktop",
        }
    }

    fn link(self) -> String {
        format!("{PRIVACY}{}", self.anchor())
    }
}

pub fn open_settings(pane: SettingsPane) -> Result<(), AppleError> {
    let url = NSURL::URLWithString(&NSString::from_str(&pane.link()))
        .ok_or(AppleError::Unavailable("System Settings link"))?;
    if NSWorkspace::sharedWorkspace().openURL(&url) {
        Ok(())
    } else {
        Err(AppleError::Unavailable("System Settings"))
    }
}

pub fn os_version() -> (u32, u32) {
    let version = NSProcessInfo::processInfo().operatingSystemVersion();
    let part = |number| u32::try_from(number).unwrap_or_default();
    (part(version.majorVersion), part(version.minorVersion))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_macos_has_a_version() {
        assert!(os_version() >= (15, 0), "{:?}", os_version());
    }

    #[test]
    fn each_pane_opens_its_privacy_anchor() {
        let cases = [
            (SettingsPane::ScreenRecording, "Privacy_ScreenCapture"),
            (SettingsPane::Accessibility, "Privacy_Accessibility"),
            (SettingsPane::RemoteDesktop, "Privacy_RemoteDesktop"),
        ];
        for (pane, anchor) in cases {
            assert_eq!(
                pane.link(),
                format!("x-apple.systempreferences:com.apple.preference.security?{anchor}")
            );
            assert!(NSURL::URLWithString(&NSString::from_str(&pane.link())).is_some());
        }
    }
}
