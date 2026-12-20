const APP_STORE_PROOF: &str = ".tailscale.ipn.macos/sameuserproof-";

pub(crate) fn port(link_target: &str) -> Option<u16> {
    link_target.trim().parse().ok().filter(|port| *port != 0)
}

pub(crate) fn token(contents: &str) -> Option<String> {
    let token = contents.trim();
    (!token.is_empty()).then(|| token.to_owned())
}

pub(crate) fn from_lsof(output: &str) -> Option<(u16, String)> {
    output.lines().find_map(|line| {
        let (_, proof) = line.split_once(APP_STORE_PROOF)?;
        let (port_text, token_text) = proof.split_once('-')?;
        Some((port(port_text)?, token(token_text)?))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ipnport_link_names_the_port() {
        assert_eq!(port("41112"), Some(41112));
        assert_eq!(port("0"), None);
        assert_eq!(port("not-a-port"), None);
        assert_eq!(port("70000"), None);
    }

    #[test]
    fn proof_files_hold_a_token_with_surrounding_whitespace() {
        assert_eq!(token("abc123\n"), Some("abc123".to_owned()));
        assert_eq!(token(" \n"), None);
    }

    #[test]
    fn the_app_store_proof_is_found_in_lsof_field_output() {
        let output = "p123\nn/private/var/folders/xx/T/.tailscale.ipn.macos/other\nf7\nn/Users/alice/Library/Containers/io.tailscale.ipn.macos.network-extension/Data/tmp/.tailscale.ipn.macos/sameuserproof-41112-deadbeef\n";
        assert_eq!(from_lsof(output), Some((41112, "deadbeef".to_owned())));
    }

    #[test]
    fn lsof_output_without_a_proof_finds_nothing() {
        assert_eq!(from_lsof("p123\nn/tmp/other\n"), None);
        assert_eq!(from_lsof("n/x/.tailscale.ipn.macos/sameuserproof-nodash\n"), None);
        assert_eq!(from_lsof(""), None);
    }
}
