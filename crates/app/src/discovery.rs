use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr};

use openremote_auth::{Peer, UserId};
use openremote_proto::wire;
use openremote_tailnet::{Os, PeerStatus, Route, Status};
use openremote_viewer::KnownHosts;

pub(crate) const PORT: u16 = 41_900;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Candidate {
    pub(crate) name: String,
    pub(crate) os: wire::Os,
    pub(crate) address: Option<SocketAddr>,
    pub(crate) online: bool,
    pub(crate) last_seen_unix_s: Option<i64>,
    pub(crate) route: Option<Route>,
    pub(crate) owner: Peer,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Tailnet {
    pub(crate) me: Option<Peer>,
    pub(crate) peers: BTreeMap<String, Candidate>,
}

impl Tailnet {
    pub(crate) fn from_status(status: &Status) -> Self {
        let peers = status
            .peers
            .iter()
            .filter(|peer| peer.id != status.self_node.id)
            .filter_map(|peer| {
                let os = host_os(peer.os)?;
                Some((
                    peer.id.0.clone(),
                    Candidate {
                        name: peer.host_name.clone(),
                        os,
                        address: address(peer),
                        online: peer.online,
                        last_seen_unix_s: peer.last_seen_unix_s,
                        route: peer.route,
                        owner: owner(peer, status),
                    },
                ))
            })
            .collect();
        Self {
            me: Some(owner(&status.self_node, status)),
            peers,
        }
    }

    pub(crate) fn from_roster(hosts: &KnownHosts, directory: &[wire::DirectoryEntry]) -> Self {
        let remembered = hosts.hosts.values().filter_map(|record| {
            let address = record.address?;
            Some((
                record.node_id.clone(),
                Candidate {
                    name: record.name.clone(),
                    os: record.host_os(),
                    address: Some(SocketAddr::new(address, PORT)),
                    online: true,
                    last_seen_unix_s: None,
                    route: None,
                    owner: Peer::default(),
                },
            ))
        });
        let listed = directory.iter().filter_map(|entry| {
            let os = wire::Os::try_from(entry.os).ok().filter(|&os| desktop(os))?;
            let addresses: Vec<IpAddr> = entry
                .addresses
                .iter()
                .filter_map(|address| address.parse().ok())
                .collect();
            let address = tailscale_address(&addresses)?;
            (!entry.stable_node_id.is_empty()).then(|| {
                (
                    entry.stable_node_id.clone(),
                    Candidate {
                        name: entry.name.clone(),
                        os,
                        address: Some(SocketAddr::new(address, PORT)),
                        online: entry.online,
                        last_seen_unix_s: None,
                        route: None,
                        owner: Peer::default(),
                    },
                )
            })
        });
        Self {
            me: None,
            peers: remembered.chain(listed).collect(),
        }
    }

    pub(crate) fn online(&self, node: &str) -> bool {
        self.peers.get(node).is_some_and(|peer| peer.online)
    }
}

pub(crate) fn is_tailscale(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => {
            let [first, second, ..] = v4.octets();
            first == 100 && second & 0xc0 == 0x40
        }
        IpAddr::V6(v6) => v6.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0],
    }
}

pub(crate) fn tailscale_address(addresses: &[IpAddr]) -> Option<IpAddr> {
    addresses
        .iter()
        .copied()
        .filter(|&address| is_tailscale(address))
        .min_by_key(IpAddr::is_ipv6)
}

fn desktop(os: wire::Os) -> bool {
    matches!(os, wire::Os::Macos | wire::Os::Windows | wire::Os::Linux)
}

fn host_os(os: Os) -> Option<wire::Os> {
    match os {
        Os::MacOs => Some(wire::Os::Macos),
        Os::Windows => Some(wire::Os::Windows),
        Os::Linux => Some(wire::Os::Linux),
        Os::Ios | Os::Other => None,
    }
}

fn address(peer: &PeerStatus) -> Option<SocketAddr> {
    peer.addresses
        .iter()
        .find(|address| address.is_ipv4())
        .or_else(|| peer.addresses.first())
        .map(|&address| SocketAddr::new(address, PORT))
}

fn owner(peer: &PeerStatus, status: &Status) -> Peer {
    let profile = status.users.get(&peer.user);
    Peer {
        user: UserId(peer.user.0),
        login_name: profile.map_or_default(|profile| profile.login_name.clone()),
        display_name: profile.map_or_default(|profile| profile.display_name.clone()),
        tags: peer.tags.clone(),
        shared: peer.shared,
        grants: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv6Addr};

    use super::*;
    use crate::fixtures::{SOMEONE_ELSE, peer, status};

    #[test]
    fn only_other_computers_that_can_host_are_candidates() {
        let mut phone = peer("node-phone", "iPhone", 5);
        phone.os = Os::Ios;
        let mut printer = peer("node-printer", "printer", 6);
        printer.os = Os::Other;
        let mut pc = peer("node-pc", "Desk PC", 3);
        pc.os = Os::Windows;
        let mut me_again = peer("self", "MacBook Air", 1);
        me_again.online = false;
        let tailnet = Tailnet::from_status(&status(vec![
            peer("node-mini", "Mac mini", 2),
            pc,
            phone,
            printer,
            me_again,
        ]));
        let found: Vec<(&str, wire::Os)> = tailnet
            .peers
            .iter()
            .map(|(id, candidate)| (id.as_str(), candidate.os))
            .collect();
        assert_eq!(
            found,
            [("node-mini", wire::Os::Macos), ("node-pc", wire::Os::Windows)]
        );
    }

    #[test]
    fn a_candidate_is_reached_on_its_first_ipv4_address_at_the_openremote_port() {
        let v6 = IpAddr::V6(Ipv6Addr::new(0xfd7a, 0x115c, 0xa1e0, 0, 0, 0, 0, 2));
        let mut both = peer("node-mini", "Mac mini", 2);
        both.addresses.insert(0, v6);
        let mut v6_only = peer("node-pc", "Desk PC", 3);
        v6_only.addresses = vec![v6];
        let mut none = peer("node-nas", "NAS", 4);
        none.addresses.clear();
        let tailnet = Tailnet::from_status(&status(vec![both, v6_only, none]));
        let address = |id: &str| tailnet.peers[id].address;
        assert_eq!(address("node-mini"), Some("100.64.0.2:41900".parse().unwrap()));
        assert_eq!(address("node-pc"), Some(SocketAddr::new(v6, PORT)));
        assert_eq!(address("node-nas"), None);
    }

    #[test]
    fn owners_carry_the_login_from_the_user_table_and_my_own_node_is_me() {
        let mut theirs = peer("node-pc", "Desk PC", 3);
        theirs.user = openremote_tailnet::UserId(SOMEONE_ELSE);
        theirs.shared = true;
        let mut tagged = peer("node-nas", "NAS", 4);
        tagged.tags = vec!["tag:server".to_owned()];
        let tailnet = Tailnet::from_status(&status(vec![theirs, tagged]));
        assert_eq!(
            tailnet.me.as_ref().map(|me| me.login_name.as_str()),
            Some("alice@example.com")
        );
        let owner = &tailnet.peers["node-pc"].owner;
        assert_eq!(
            (
                owner.login_name.as_str(),
                owner.display_name.as_str(),
                owner.shared
            ),
            ("bob@example.com", "Bob", true)
        );
        assert_eq!(tailnet.peers["node-nas"].owner.tags, ["tag:server"]);
    }

    #[test]
    fn tailscale_addresses_are_the_cgnat_range_and_the_tailscale_ula() {
        let table = [
            ("100.64.0.0", true),
            ("100.100.100.100", true),
            ("100.127.255.255", true),
            ("100.63.255.255", false),
            ("100.128.0.0", false),
            ("10.0.0.1", false),
            ("fd7a:115c:a1e0::1", true),
            ("fd7a:115c:a1e0:ffff::1", true),
            ("fd7a:115c:a1e1::1", false),
            ("::ffff:100.64.0.1", false),
        ];
        for (address, expected) in table {
            assert_eq!(is_tailscale(address.parse().unwrap()), expected, "{address}");
        }
    }

    #[test]
    fn the_preferred_tailscale_address_is_the_first_ipv4_then_the_first_ipv6() {
        let parse = |list: &[&str]| -> Vec<IpAddr> { list.iter().map(|a| a.parse().unwrap()).collect() };
        let pick = |list: &[&str]| tailscale_address(&parse(list)).map(|address| address.to_string());
        assert_eq!(
            pick(&["fd7a:115c:a1e0::2", "100.64.0.2", "100.64.0.3"]).as_deref(),
            Some("100.64.0.2")
        );
        assert_eq!(
            pick(&["192.168.1.2", "fd7a:115c:a1e0::2", "fd7a:115c:a1e0::3"]).as_deref(),
            Some("fd7a:115c:a1e0::2")
        );
        assert_eq!(pick(&["192.168.1.2"]), None);
    }

    #[test]
    fn without_a_local_api_the_candidates_are_remembered_hosts_and_directory_entries() {
        let mut hosts = KnownHosts::default();
        let mut mini = openremote_viewer::HostRecord::new("nMINI");
        mini.name = "Mac mini".to_owned();
        mini.os = wire::Os::Macos.into();
        mini.address = Some("100.64.0.2".parse().unwrap());
        hosts.remember(mini);
        hosts.remember(openremote_viewer::HostRecord::new("nNOWHERE"));
        let entry = |id: &str, os: wire::Os, addresses: &[&str], online: bool| wire::DirectoryEntry {
            stable_node_id: id.to_owned(),
            name: format!("{id} name"),
            os: os.into(),
            addresses: addresses.iter().map(|&address| address.to_owned()).collect(),
            online,
        };
        let directory = [
            entry("nMINI", wire::Os::Macos, &["100.64.0.20"], false),
            entry(
                "nPC",
                wire::Os::Windows,
                &["fd7a:115c:a1e0::3", "100.64.0.3"],
                true,
            ),
            entry("nPHONE", wire::Os::Ios, &["100.64.0.4"], true),
            entry("nODD", wire::Os::Linux, &["192.168.1.5", "garbage"], true),
            entry("", wire::Os::Linux, &["100.64.0.6"], true),
        ];
        let roster = Tailnet::from_roster(&hosts, &directory);
        let found: Vec<(&str, Option<SocketAddr>, bool, wire::Os)> = roster
            .peers
            .iter()
            .map(|(id, candidate)| (id.as_str(), candidate.address, candidate.online, candidate.os))
            .collect();
        assert_eq!(
            found,
            [
                (
                    "nMINI",
                    Some("100.64.0.20:41900".parse().unwrap()),
                    false,
                    wire::Os::Macos
                ),
                (
                    "nPC",
                    Some("100.64.0.3:41900".parse().unwrap()),
                    true,
                    wire::Os::Windows
                ),
            ]
        );
        assert_eq!(roster.me, None);
        let alone = Tailnet::from_roster(&hosts, &[]);
        assert!(alone.online("nMINI"));
        assert_eq!(alone.peers["nMINI"].name, "Mac mini");
    }

    #[test]
    fn online_is_false_for_offline_and_unknown_computers() {
        let mut off = peer("node-pc", "Desk PC", 3);
        off.online = false;
        let tailnet = Tailnet::from_status(&status(vec![peer("node-mini", "Mac mini", 2), off]));
        assert!(tailnet.online("node-mini"));
        assert!(!tailnet.online("node-pc"));
        assert!(!tailnet.online("node-gone"));
    }
}
