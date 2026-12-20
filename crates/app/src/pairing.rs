use std::net::IpAddr;

use openremote_auth::Fingerprint;

use crate::discovery::is_tailscale;

const SCHEME: &str = "openremote";
const HOST: &str = "pair";
const PARAMS: [&str; 4] = ["n", "id", "a", "k"];
const NAME_LIMIT: usize = 253;
const LABEL_LIMIT: usize = 63;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PairingLink {
    pub(crate) name: String,
    pub(crate) node_id: String,
    pub(crate) address: IpAddr,
    pub(crate) key: Fingerprint,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum LinkError {
    #[error("not an openremote://pair link")]
    NotPairing,
    #[error("the query is not well formed")]
    Malformed,
    #[error("the {0} parameter is missing")]
    Missing(&'static str),
    #[error("the {0} parameter appears more than once")]
    Repeated(&'static str),
    #[error("the computer name is empty or has control characters")]
    Name,
    #[error("the node id is not a stable node id")]
    NodeId,
    #[error("the address is not a Tailscale address")]
    Address,
    #[error("the key is not an unpadded base64url SHA-256")]
    Key,
}

pub(crate) fn parse_link(text: &str) -> Result<PairingLink, LinkError> {
    let [name, node_id, address, key] = params(query(text.trim())?)?;
    let name = name.ok_or(LinkError::Missing("n"))?;
    let node_id = node_id.ok_or(LinkError::Missing("id"))?;
    let address = address.ok_or(LinkError::Missing("a"))?;
    let key = key.ok_or(LinkError::Missing("k"))?;
    Ok(PairingLink {
        name: computer_name(&name)?,
        node_id: stable_node_id(node_id)?,
        address: address
            .parse()
            .ok()
            .filter(|&address| is_tailscale(address))
            .ok_or(LinkError::Address)?,
        key: key.parse().map_err(|_| LinkError::Key)?,
    })
}

pub(crate) fn machine_name(text: &str) -> Option<String> {
    let trimmed = text.trim();
    let name = trimmed.strip_suffix('.').unwrap_or(trimmed).to_ascii_lowercase();
    let valid = !name.is_empty() && name.len() <= NAME_LIMIT && name.split('.').all(dns_label);
    valid.then_some(name)
}

fn dns_label(label: &str) -> bool {
    (1..=LABEL_LIMIT).contains(&label.len())
        && label
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        && !label.starts_with('-')
        && !label.ends_with('-')
}

fn query(link: &str) -> Result<&str, LinkError> {
    let (scheme, rest) = link.split_once("://").ok_or(LinkError::NotPairing)?;
    let (host, query) = rest.split_once('?').ok_or(LinkError::NotPairing)?;
    if !scheme.eq_ignore_ascii_case(SCHEME) || !host.eq_ignore_ascii_case(HOST) {
        return Err(LinkError::NotPairing);
    }
    if query.contains('#') {
        return Err(LinkError::Malformed);
    }
    Ok(query)
}

fn params(query: &str) -> Result<[Option<String>; 4], LinkError> {
    let mut found: [Option<String>; 4] = Default::default();
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').ok_or(LinkError::Malformed)?;
        let value = decode(value)?;
        if let Some(index) = PARAMS.iter().position(|param| *param == key)
            && found[index].replace(value).is_some()
        {
            return Err(LinkError::Repeated(PARAMS[index]));
        }
    }
    Ok(found)
}

fn decode(text: &str) -> Result<String, LinkError> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&byte, tail)) = rest.split_first() {
        rest = tail;
        if byte == b'%' {
            let (hex, tail) = rest.split_at_checked(2).ok_or(LinkError::Malformed)?;
            bytes.push(hex_byte(hex).ok_or(LinkError::Malformed)?);
            rest = tail;
        } else if byte.is_ascii_graphic() {
            bytes.push(byte);
        } else {
            return Err(LinkError::Malformed);
        }
    }
    String::from_utf8(bytes).map_err(|_| LinkError::Malformed)
}

fn hex_byte(hex: &[u8]) -> Option<u8> {
    let digit = |byte: u8| char::from(byte).to_digit(16);
    let [high, low] = hex else {
        return None;
    };
    u8::try_from(digit(*high)? * 16 + digit(*low)?).ok()
}

fn computer_name(name: &str) -> Result<String, LinkError> {
    let name = name.trim();
    if name.is_empty() || name.chars().any(char::is_control) {
        return Err(LinkError::Name);
    }
    Ok(name.to_owned())
}

fn stable_node_id(node_id: String) -> Result<String, LinkError> {
    let allowed = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_';
    if node_id.is_empty() || !node_id.bytes().all(allowed) {
        return Err(LinkError::NodeId);
    }
    Ok(node_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "47DEQpj8HBSa-_TImW-5JCeuQeRkm5NMpJWZG3hSuFU";

    fn link(query: &str) -> String {
        format!("openremote://pair?{query}")
    }

    fn valid() -> String {
        link(&format!("n=Mac%20mini&id=nMACMINI1CNTRL&a=100.64.0.2&k={KEY}"))
    }

    #[test]
    fn a_link_from_a_host_gives_its_name_node_address_and_key() {
        assert_eq!(
            parse_link(&valid()),
            Ok(PairingLink {
                name: "Mac mini".to_owned(),
                node_id: "nMACMINI1CNTRL".to_owned(),
                address: "100.64.0.2".parse().unwrap(),
                key: KEY.parse().unwrap(),
            })
        );
    }

    #[test]
    fn links_that_differ_only_in_harmless_ways_are_accepted() {
        let table = [
            (format!("  {}\n", valid()), "Mac mini", "100.64.0.2"),
            (
                valid().replace("openremote://pair", "OpenRemote://PAIR"),
                "Mac mini",
                "100.64.0.2",
            ),
            (format!("{}&v=2", valid()), "Mac mini", "100.64.0.2"),
            (
                link(&format!(
                    "k={KEY}&a=100.127.255.254&id=n1&n=%ED%95%9C%EA%B8%80%20PC"
                )),
                "한글 PC",
                "100.127.255.254",
            ),
            (
                link(&format!("n=Mac&id=n1&a=fd7a%3A115c%3Aa1e0%3A%3A1&k={KEY}")),
                "Mac",
                "fd7a:115c:a1e0::1",
            ),
            (
                link(&format!("n=Mac%2b%2B&id=n1&a=100.64.0.2&k={KEY}")),
                "Mac++",
                "100.64.0.2",
            ),
        ];
        for (text, name, address) in table {
            let parsed = parse_link(&text).unwrap_or_else(|error| panic!("{text}: {error}"));
            assert_eq!(parsed.name, name, "{text}");
            assert_eq!(parsed.address, address.parse::<IpAddr>().unwrap(), "{text}");
        }
    }

    #[test]
    fn every_broken_link_is_refused_with_its_reason() {
        let with = |n: &str, id: &str, a: &str, k: &str| link(&format!("n={n}&id={id}&a={a}&k={k}"));
        let table = [
            (String::new(), LinkError::NotPairing),
            ("https://example.com/pair?n=Mac".to_owned(), LinkError::NotPairing),
            (
                valid().replace("openremote://", "openremote:"),
                LinkError::NotPairing,
            ),
            (valid().replace("://pair?", "://pair/?"), LinkError::NotPairing),
            (valid().replace("://pair?", "://pairing?"), LinkError::NotPairing),
            ("openremote://pair".to_owned(), LinkError::NotPairing),
            (format!("{}&", valid()), LinkError::Malformed),
            (format!("{}&flag", valid()), LinkError::Malformed),
            (valid().replace("Mac%20mini", "Mac mini"), LinkError::Malformed),
            (valid().replace("Mac%20mini", "Mac%2"), LinkError::Malformed),
            (valid().replace("Mac%20mini", "Mac%+2"), LinkError::Malformed),
            (valid().replace("Mac%20mini", "Mac%zz"), LinkError::Malformed),
            (valid().replace("Mac%20mini", "%FF%FE"), LinkError::Malformed),
            (format!("{}#top", valid()), LinkError::Malformed),
            (
                link(&format!("id=n1&a=100.64.0.2&k={KEY}")),
                LinkError::Missing("n"),
            ),
            (
                link(&format!("n=Mac&a=100.64.0.2&k={KEY}")),
                LinkError::Missing("id"),
            ),
            (link(&format!("n=Mac&id=n1&k={KEY}")), LinkError::Missing("a")),
            (link("n=Mac&id=n1&a=100.64.0.2"), LinkError::Missing("k")),
            (format!("{}&id=n2", valid()), LinkError::Repeated("id")),
            (with("", "n1", "100.64.0.2", KEY), LinkError::Name),
            (with("%20", "n1", "100.64.0.2", KEY), LinkError::Name),
            (with("Mac%0Amini", "n1", "100.64.0.2", KEY), LinkError::Name),
            (with("Mac", "", "100.64.0.2", KEY), LinkError::NodeId),
            (with("Mac", "n1%2F..", "100.64.0.2", KEY), LinkError::NodeId),
            (with("Mac", "n%201", "100.64.0.2", KEY), LinkError::NodeId),
            (with("Mac", "n1", "192.168.1.2", KEY), LinkError::Address),
            (with("Mac", "n1", "100.128.0.1", KEY), LinkError::Address),
            (with("Mac", "n1", "100.63.255.255", KEY), LinkError::Address),
            (
                with("Mac", "n1", "fd7a%3A115c%3Aa1e1%3A%3A1", KEY),
                LinkError::Address,
            ),
            (
                with("Mac", "n1", "%5Bfd7a%3A115c%3Aa1e0%3A%3A1%5D", KEY),
                LinkError::Address,
            ),
            (with("Mac", "n1", "100.64.0.2%3A41900", KEY), LinkError::Address),
            (with("Mac", "n1", "100.064.0.2", KEY), LinkError::Address),
            (with("Mac", "n1", "mac-mini", KEY), LinkError::Address),
            (with("Mac", "n1", "100.64.0.2", &KEY[1..]), LinkError::Key),
            (
                with("Mac", "n1", "100.64.0.2", &format!("{KEY}=")),
                LinkError::Key,
            ),
            (
                with("Mac", "n1", "100.64.0.2", &KEY.replace('-', "+")),
                LinkError::Key,
            ),
        ];
        for (text, expected) in table {
            assert_eq!(parse_link(&text), Err(expected), "{text}");
        }
    }

    #[test]
    fn the_link_a_host_shows_parses_back() {
        let host_made =
            format!("openremote://pair?n=Mac%20mini%20%26%20co&id=nEXAMPLE1CNTRL&a=100.64.0.1&k={KEY}");
        let parsed = parse_link(&host_made).unwrap();
        assert_eq!(parsed.name, "Mac mini & co");
        assert_eq!(parsed.key.to_string(), KEY);
    }

    #[test]
    fn typed_names_are_dns_names_in_lower_case() {
        let table = [
            ("mac-mini", Some("mac-mini")),
            ("  Mac-Mini \n", Some("mac-mini")),
            (
                "mac-mini.example-tailnet.ts.net.",
                Some("mac-mini.example-tailnet.ts.net"),
            ),
            ("100.64.0.2", Some("100.64.0.2")),
            ("", None),
            (".", None),
            ("mac mini", None),
            ("-mac", None),
            ("mac-", None),
            ("mac..mini", None),
            ("mac-mini..", None),
            ("맥미니", None),
            ("mac_mini", None),
            ("fd7a:115c:a1e0::1", None),
        ];
        for (typed, expected) in table {
            assert_eq!(machine_name(typed).as_deref(), expected, "{typed:?}");
        }
        assert!(machine_name(&"a".repeat(LABEL_LIMIT)).is_some());
        assert!(machine_name(&"a".repeat(LABEL_LIMIT + 1)).is_none());
        let long = vec!["a".repeat(LABEL_LIMIT); 4].join(".");
        assert_eq!(long.len(), 255);
        assert!(machine_name(&long).is_none());
    }
}
