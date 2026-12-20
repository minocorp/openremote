use crate::Language;

const HELP: &str = "https://minocorp.io/openremote/help";
const TAILSCALE_DOWNLOAD: &str = "https://tailscale.com/download";
const UNATTENDED: &str = "https://tailscale.com/docs/how-to/run-unattended";

pub(crate) fn url(language: Language, key: &str) -> Option<String> {
    let allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '.';
    if key.is_empty() || !key.chars().all(allowed) {
        return None;
    }
    Some(match key {
        "problem.tailscale_not_installed" => TAILSCALE_DOWNLOAD.to_owned(),
        "problem.unattended_required" | "setup_step.tailscale_unattended" => UNATTENDED.to_owned(),
        _ => format!("{HELP}/{}/{}", language.code(), key.replace('.', "/")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn help_keys_open_a_page_in_the_chosen_language() {
        assert_eq!(
            url(Language::Ko, "problem.host_disabled").as_deref(),
            Some("https://minocorp.io/openremote/help/ko/problem/host_disabled")
        );
        assert_eq!(
            url(Language::En, "end.access_revoked").as_deref(),
            Some("https://minocorp.io/openremote/help/en/end/access_revoked")
        );
    }

    #[test]
    fn tailscale_keys_open_the_tailscale_pages() {
        assert_eq!(
            url(Language::En, "problem.tailscale_not_installed").as_deref(),
            Some(TAILSCALE_DOWNLOAD)
        );
        assert_eq!(
            url(Language::Ko, "problem.unattended_required").as_deref(),
            Some(UNATTENDED)
        );
        assert_eq!(
            url(Language::Ko, "setup_step.tailscale_unattended").as_deref(),
            Some(UNATTENDED)
        );
    }

    #[test]
    fn keys_with_anything_but_lowercase_letters_digits_dots_and_underscores_open_nothing() {
        for key in [
            "",
            "../etc",
            "problem/host",
            "Problem.host",
            "problem.host?x=1",
            "https://example.com",
        ] {
            assert_eq!(url(Language::En, key), None, "{key}");
        }
    }
}
