use openremote_proto::wire::{Directory, DirectoryEntry, Os};
use openremote_tailnet::{Os as PeerOs, Status};

pub(crate) fn directory(status: &Status) -> Directory {
    Directory {
        entries: status
            .peers
            .iter()
            .filter_map(|peer| {
                Some(DirectoryEntry {
                    stable_node_id: peer.id.0.clone(),
                    name: peer.host_name.clone(),
                    os: i32::from(desktop_os(peer.os)?),
                    addresses: peer.addresses.iter().map(ToString::to_string).collect(),
                    online: peer.online,
                })
            })
            .collect(),
    }
}

const fn desktop_os(os: PeerOs) -> Option<Os> {
    match os {
        PeerOs::MacOs => Some(Os::Macos),
        PeerOs::Windows => Some(Os::Windows),
        PeerOs::Linux => Some(Os::Linux),
        PeerOs::Ios | PeerOs::Other => None,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::net::IpAddr;

    use openremote_tailnet::{CapMap, PeerStatus, StableNodeId, UserId};

    use super::*;

    fn peer(id: &str, name: &str, os: PeerOs, online: bool) -> PeerStatus {
        PeerStatus {
            id: StableNodeId(id.to_owned()),
            host_name: name.to_owned(),
            dns_name: format!("{id}.example-tailnet.ts.net."),
            os,
            user: UserId(1),
            addresses: vec![
                "100.64.0.9".parse::<IpAddr>().unwrap(),
                "fd7a:115c:a1e0::9".parse().unwrap(),
            ],
            online,
            last_seen_unix_s: None,
            tags: Vec::new(),
            shared: false,
            cap_map: CapMap::default(),
            route: None,
        }
    }

    #[test]
    fn the_directory_lists_desktop_peers_with_their_addresses_and_online_state() {
        let status = Status {
            self_node: peer("nSELF", "Mac mini", PeerOs::MacOs, true),
            peers: vec![
                peer("nPC", "Gaming PC", PeerOs::Windows, false),
                peer("nPHONE", "iPhone", PeerOs::Ios, true),
                peer("nSERVER", "Home server", PeerOs::Linux, true),
                peer("nTV", "Television", PeerOs::Other, true),
                peer("nBOOK", "MacBook", PeerOs::MacOs, true),
            ],
            users: BTreeMap::new(),
        };
        let listed = directory(&status);
        let names: Vec<(&str, i32, bool)> = listed
            .entries
            .iter()
            .map(|entry| (entry.name.as_str(), entry.os, entry.online))
            .collect();
        assert_eq!(
            names,
            [
                ("Gaming PC", i32::from(Os::Windows), false),
                ("Home server", i32::from(Os::Linux), true),
                ("MacBook", i32::from(Os::Macos), true)
            ]
        );
        assert_eq!(listed.entries[0].stable_node_id, "nPC");
        assert_eq!(listed.entries[0].addresses, ["100.64.0.9", "fd7a:115c:a1e0::9"]);
    }
}
