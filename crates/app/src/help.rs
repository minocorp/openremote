use openremote_text::has_guide;

const TAILSCALE_DOWNLOAD: &str = "https://tailscale.com/download";
const UNATTENDED: &str = "https://tailscale.com/docs/how-to/run-unattended";
const RELEASES: &str = "https://github.com/minocorp/openremote/releases/latest";
const LICENSE: &str = "https://github.com/minocorp/openremote/blob/main/LICENSE";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Help {
    Url(String),
    Guide(String),
}

pub(crate) fn find(key: &str, tailscale_app_url: Option<&str>) -> Option<Help> {
    let page = match key {
        "problem.tailscale_stopped" | "problem.tailscale_needs_login" => tailscale_app_url,
        "problem.tailscale_not_installed" => Some(TAILSCALE_DOWNLOAD),
        "problem.unattended_required" | "setup_step.tailscale_unattended" => Some(UNATTENDED),
        "problem.update_required.viewer" | "home.install" => Some(RELEASES),
        "settings.licenses" => Some(LICENSE),
        _ => None,
    };
    page.map(|url| Help::Url(url.to_owned()))
        .or_else(|| has_guide(key).then(|| Help::Guide(key.to_owned())))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TAILSCALE: &str = "file:///Applications/Tailscale.app/";

    fn url(value: &str) -> Help {
        Help::Url(value.to_owned())
    }

    fn guide(key: &str) -> Help {
        Help::Guide(key.to_owned())
    }

    #[test]
    fn what_can_be_explained_in_steps_opens_a_guide() {
        for key in ["problem.host_disabled", "problem.relayed", "end.access_revoked"] {
            assert_eq!(find(key, None), Some(guide(key)));
        }
    }

    #[test]
    fn downloads_and_documents_open_their_pages() {
        for (key, page) in [
            ("problem.tailscale_not_installed", TAILSCALE_DOWNLOAD),
            ("problem.unattended_required", UNATTENDED),
            ("setup_step.tailscale_unattended", UNATTENDED),
            ("problem.update_required.viewer", RELEASES),
            ("home.install", RELEASES),
            ("settings.licenses", LICENSE),
        ] {
            assert_eq!(find(key, Some(TAILSCALE)), Some(url(page)), "{key}");
        }
    }

    #[test]
    fn a_tailscale_that_is_off_opens_its_app_or_explains_how_to_turn_it_on() {
        for key in ["problem.tailscale_stopped", "problem.tailscale_needs_login"] {
            assert_eq!(find(key, Some(TAILSCALE)), Some(url(TAILSCALE)));
            assert_eq!(find(key, None), Some(guide(key)));
        }
    }

    #[test]
    fn unknown_keys_open_nothing() {
        for key in ["", "../etc", "Problem.host", "https://example.com"] {
            assert_eq!(find(key, Some(TAILSCALE)), None, "{key}");
        }
    }
}
