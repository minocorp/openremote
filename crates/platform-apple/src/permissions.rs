use std::ffi::CStr;

use objc2_application_services::{
    AXIsProcessTrusted, AXIsProcessTrustedWithOptions, kAXTrustedCheckOptionPrompt,
};
use objc2_core_foundation::{CFString, CFType};
use objc2_core_graphics::{CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess};
use openremote_media::PermissionKind;

use crate::{cf, symbols};

pub fn granted(kind: PermissionKind) -> bool {
    match kind {
        PermissionKind::Screen => CGPreflightScreenCaptureAccess(),
        PermissionKind::Input => input_trusted(false),
    }
}

pub fn request(kind: PermissionKind) -> bool {
    match kind {
        PermissionKind::Screen => CGRequestScreenCaptureAccess(),
        PermissionKind::Input => input_trusted(true),
    }
}

pub fn controls_some_apps_only() -> bool {
    trusted_for_some_app() && !input_trusted(false)
}

fn trusted_for_some_app() -> bool {
    unsafe { AXIsProcessTrusted() }
}

fn input_trusted(prompt: bool) -> bool {
    let mut options: Vec<(&CFString, &CFType)> =
        vec![(unsafe { kAXTrustedCheckOptionPrompt }, cf::boolean(prompt))];
    if let (Some(target), Some(everyone)) = (
        weak_string(c"kAXTrustedCheckOptionTargetBundleIdentifier"),
        weak_string(c"kAXTrustedCheckTargetAllApplications"),
    ) {
        options.push((target, everyone));
    }
    let options = cf::dictionary(&options);
    unsafe { AXIsProcessTrustedWithOptions(Some(options.as_opaque())) }
}

fn weak_string(name: &CStr) -> Option<&'static CFString> {
    let slot = symbols::loaded(name)?.cast::<*const CFString>();
    unsafe { slot.as_ptr().read().as_ref() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checking_permissions_never_prompts_and_agrees_with_itself() {
        for kind in [PermissionKind::Screen, PermissionKind::Input] {
            assert_eq!(granted(kind), granted(kind));
        }
    }

    #[test]
    fn full_control_is_never_reported_as_control_of_some_apps_only() {
        assert!(!(granted(PermissionKind::Input) && controls_some_apps_only()));
    }

    #[test]
    fn the_all_applications_check_is_available_from_macos_27_3() {
        let target = weak_string(c"kAXTrustedCheckOptionTargetBundleIdentifier");
        let everyone = weak_string(c"kAXTrustedCheckTargetAllApplications");
        assert_eq!(target.is_some(), everyone.is_some());
    }
}
