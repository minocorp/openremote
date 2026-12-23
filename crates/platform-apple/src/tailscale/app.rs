use objc2_app_kit::NSWorkspace;
use objc2_foundation::NSString;

const BUNDLES: [&str; 2] = ["io.tailscale.ipn.macsys", "io.tailscale.ipn.macos"];

pub fn tailscale_app_url() -> Option<String> {
    BUNDLES.into_iter().find_map(app_url)
}

fn app_url(bundle: &str) -> Option<String> {
    NSWorkspace::sharedWorkspace()
        .URLForApplicationWithBundleIdentifier(&NSString::from_str(bundle))?
        .absoluteString()
        .map(|url| url.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_installed_app_is_found_as_a_file_url() {
        let finder = app_url("com.apple.finder").unwrap();
        assert!(finder.starts_with("file://"), "{finder}");
        assert!(finder.ends_with(".app/"), "{finder}");
    }

    #[test]
    fn an_app_that_is_not_installed_is_not_found() {
        assert_eq!(app_url("openremote.test.missing"), None);
    }
}
