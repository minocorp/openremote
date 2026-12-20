use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr};

use openremote_proto::wire;
use openremote_tailnet::{CapMap, Os, PeerStatus, Route, StableNodeId, Status, UserId, UserProfile};

pub(crate) const ME: i64 = 1001;
pub(crate) const SOMEONE_ELSE: i64 = 2002;

pub(crate) fn peer(id: &str, name: &str, last_octet: u8) -> PeerStatus {
    PeerStatus {
        id: StableNodeId(id.to_owned()),
        host_name: name.to_owned(),
        dns_name: format!("{id}.example.ts.net."),
        os: Os::MacOs,
        user: UserId(ME),
        addresses: vec![IpAddr::V4(Ipv4Addr::new(100, 64, 0, last_octet))],
        online: true,
        last_seen_unix_s: None,
        tags: Vec::new(),
        shared: false,
        cap_map: CapMap::default(),
        route: Some(Route::Direct),
    }
}

pub(crate) fn status(peers: Vec<PeerStatus>) -> Status {
    let mut me = peer("self", "MacBook Air", 1);
    me.dns_name = "self.example.ts.net.".to_owned();
    let users = BTreeMap::from([
        (
            UserId(ME),
            UserProfile {
                id: UserId(ME),
                login_name: "alice@example.com".to_owned(),
                display_name: "Alice".to_owned(),
            },
        ),
        (
            UserId(SOMEONE_ELSE),
            UserProfile {
                id: UserId(SOMEONE_ELSE),
                login_name: "bob@example.com".to_owned(),
                display_name: "Bob".to_owned(),
            },
        ),
    ]);
    Status {
        self_node: me,
        peers,
        users,
    }
}

pub(crate) fn welcome(name: &str) -> wire::Welcome {
    wire::Welcome {
        host_name: name.to_owned(),
        host_os: wire::Os::Macos.into(),
        ..wire::Welcome::default()
    }
}
