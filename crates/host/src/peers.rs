use openremote_auth::{CAPABILITY, Peer, UserId};
use openremote_tailnet::{Status, WhoIs};

use crate::machine::SelfNode;

pub(crate) fn viewer_peer(whois: &WhoIs) -> Peer {
    Peer {
        user: UserId(whois.node.user.0),
        login_name: whois.user.login_name.clone(),
        display_name: whois.user.display_name.clone(),
        tags: whois.node.tags.clone(),
        shared: whois.node.shared,
        grants: whois.cap_map.get(CAPABILITY).to_vec(),
    }
}

pub(crate) fn self_node(status: &Status) -> Option<SelfNode> {
    let node = &status.self_node;
    if node.addresses.is_empty() {
        return None;
    }
    let profile = status.users.get(&node.user);
    Some(SelfNode {
        id: node.id.0.clone(),
        peer: Peer {
            user: UserId(node.user.0),
            login_name: profile.map_or_default(|profile| profile.login_name.clone()),
            display_name: profile.map_or_default(|profile| profile.display_name.clone()),
            tags: node.tags.clone(),
            shared: false,
            grants: Vec::new(),
        },
        addresses: node.addresses.clone(),
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use openremote_tailnet::{
        CapMap, Node, Os, PeerStatus, StableNodeId, UserId as TailnetUser, UserProfile,
    };
    use serde_json::json;

    use super::*;

    fn profile(id: i64, login: &str, name: &str) -> UserProfile {
        UserProfile {
            id: TailnetUser(id),
            login_name: login.to_owned(),
            display_name: name.to_owned(),
        }
    }

    #[test]
    fn a_whois_answer_becomes_a_peer_with_only_openremote_grants() {
        let mut caps = BTreeMap::new();
        caps.insert(CAPABILITY.to_owned(), vec![json!({"role": "control"})]);
        caps.insert("example.com/cap/other".to_owned(), vec![json!({"x": 1})]);
        let whois = WhoIs {
            node: Node {
                id: StableNodeId("nVIEWER".to_owned()),
                user: TailnetUser(7),
                tags: vec!["tag:kiosk".to_owned()],
                shared: true,
            },
            user: profile(7, "alice@example.com", "Alice"),
            cap_map: CapMap(caps),
        };
        let peer = viewer_peer(&whois);
        assert_eq!(peer.user, UserId(7));
        assert_eq!(
            (peer.login_name.as_str(), peer.display_name.as_str()),
            ("alice@example.com", "Alice")
        );
        assert_eq!(peer.tags, ["tag:kiosk"]);
        assert!(peer.shared);
        assert_eq!(peer.grants, [json!({"role": "control"})]);
    }

    #[test]
    fn the_self_node_needs_an_address_and_takes_its_owner_from_the_user_table() {
        let mut status = Status {
            self_node: PeerStatus {
                id: StableNodeId("nHOST".to_owned()),
                host_name: "Mac mini".to_owned(),
                dns_name: "mac-mini.example-tailnet.ts.net.".to_owned(),
                os: Os::MacOs,
                user: TailnetUser(3),
                addresses: Vec::new(),
                online: true,
                last_seen_unix_s: None,
                tags: Vec::new(),
                shared: false,
                cap_map: CapMap::default(),
                route: None,
            },
            peers: Vec::new(),
            users: BTreeMap::from([(TailnetUser(3), profile(3, "alice@example.com", "Alice"))]),
        };
        assert_eq!(self_node(&status), None);
        status.self_node.addresses = vec!["100.64.0.2".parse().unwrap()];
        let node = self_node(&status).unwrap();
        assert_eq!(node.id, "nHOST");
        assert_eq!(node.peer.user, UserId(3));
        assert_eq!(node.peer.login_name, "alice@example.com");
        assert_eq!(
            node.addresses,
            ["100.64.0.2".parse::<std::net::IpAddr>().unwrap()]
        );
    }
}
