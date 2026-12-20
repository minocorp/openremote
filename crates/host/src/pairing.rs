use std::fmt::Write as _;
use std::net::IpAddr;

use openremote_auth::Fingerprint;

pub(crate) fn pairing_url(name: &str, node_id: &str, addresses: &[IpAddr], host_key: &Fingerprint) -> String {
    let address = addresses
        .iter()
        .find(|address| address.is_ipv4())
        .or_else(|| addresses.first())
        .map_or_default(ToString::to_string);
    format!(
        "openremote://pair?n={}&id={}&a={}&k={host_key}",
        escape(name),
        escape(node_id),
        escape(&address)
    )
}

fn escape(text: &str) -> String {
    text.bytes().fold(String::new(), |mut escaped, byte| {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            escaped.push(char::from(byte));
        } else {
            let _ = write!(escaped, "%{byte:02X}");
        }
        escaped
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pairing_url_carries_name_node_ipv4_address_and_key_fingerprint() {
        let addresses = [
            "fd7a:115c:a1e0::1".parse().unwrap(),
            "100.64.0.1".parse().unwrap(),
        ];
        let key = Fingerprint([0xfb; 32]);
        let url = pairing_url("Mac mini & co", "nEXAMPLE1CNTRL", &addresses, &key);
        assert_eq!(
            url,
            format!("openremote://pair?n=Mac%20mini%20%26%20co&id=nEXAMPLE1CNTRL&a=100.64.0.1&k={key}")
        );
        assert!(!key.to_string().contains(['+', '/', '=']));
    }

    #[test]
    fn an_ipv6_only_host_falls_back_to_its_first_address() {
        let url = pairing_url(
            "Mac mini",
            "n1",
            &["fd7a:115c:a1e0::1".parse().unwrap()],
            &Fingerprint([0; 32]),
        );
        assert!(url.contains("&a=fd7a%3A115c%3Aa1e0%3A%3A1&"), "{url}");
    }
}
