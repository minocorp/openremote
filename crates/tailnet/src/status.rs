use std::collections::BTreeMap;
use std::net::IpAddr;

use serde::{Deserialize, Deserializer};

use crate::rfc3339::unix_seconds;
use crate::types::nullable;
use crate::{BackendState, CapMap, StableNodeId, TailnetError, UserId};

#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    pub self_node: PeerStatus,
    pub peers: Vec<PeerStatus>,
    pub users: BTreeMap<UserId, UserProfile>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(from = "RawPeerStatus")]
pub struct PeerStatus {
    pub id: StableNodeId,
    pub host_name: String,
    pub dns_name: String,
    pub os: Os,
    pub user: UserId,
    pub addresses: Vec<IpAddr>,
    pub online: bool,
    pub last_seen_unix_s: Option<i64>,
    pub tags: Vec<String>,
    pub shared: bool,
    pub cap_map: CapMap,
    pub route: Option<Route>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct UserProfile {
    #[serde(rename = "ID", default)]
    pub id: UserId,
    #[serde(rename = "LoginName", default)]
    pub login_name: String,
    #[serde(rename = "DisplayName", default)]
    pub display_name: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Deserialize)]
#[serde(from = "String")]
pub enum Os {
    MacOs,
    Ios,
    Windows,
    Linux,
    #[default]
    Other,
}

impl From<String> for Os {
    fn from(name: String) -> Self {
        match name.as_str() {
            "macOS" => Self::MacOs,
            "iOS" => Self::Ios,
            "windows" => Self::Windows,
            "linux" => Self::Linux,
            _ => Self::Other,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Route {
    Direct,
    PeerRelay,
    Derp,
}

#[derive(Deserialize)]
pub(crate) struct RawStatus {
    #[serde(rename = "BackendState")]
    backend_state: BackendState,
    #[serde(rename = "Self", default)]
    self_node: Option<PeerStatus>,
    #[serde(rename = "Peer", default, deserialize_with = "nullable")]
    peers: BTreeMap<String, PeerStatus>,
    #[serde(rename = "User", default, deserialize_with = "nullable")]
    users: BTreeMap<UserId, UserProfile>,
}

impl RawStatus {
    pub(crate) fn into_running(self) -> Result<Status, TailnetError> {
        match self.backend_state {
            BackendState::Running => {}
            BackendState::NeedsLogin | BackendState::NeedsMachineAuth => {
                return Err(TailnetError::NeedsLogin);
            }
            other => return Err(TailnetError::NotRunning(other)),
        }
        let self_node = self
            .self_node
            .ok_or_else(|| TailnetError::malformed("a running status without Self"))?;
        Ok(Status {
            self_node,
            peers: self.peers.into_values().collect(),
            users: self.users,
        })
    }
}

#[derive(Deserialize)]
struct RawPeerStatus {
    #[serde(rename = "ID", default)]
    id: StableNodeId,
    #[serde(rename = "HostName", default)]
    host_name: String,
    #[serde(rename = "DNSName", default)]
    dns_name: String,
    #[serde(rename = "OS", default)]
    os: Os,
    #[serde(rename = "UserID", default)]
    user: UserId,
    #[serde(rename = "AltSharerUserID", default)]
    sharer: UserId,
    #[serde(rename = "TailscaleIPs", default, deserialize_with = "nullable")]
    addresses: Vec<IpAddr>,
    #[serde(rename = "Online", default)]
    online: bool,
    #[serde(rename = "LastSeen", default, deserialize_with = "instant")]
    last_seen: Option<i64>,
    #[serde(rename = "Tags", default, deserialize_with = "nullable")]
    tags: Vec<String>,
    #[serde(rename = "ShareeNode", default)]
    sharee_node: bool,
    #[serde(rename = "CapMap", default)]
    cap_map: CapMap,
    #[serde(rename = "CurAddr", default)]
    cur_addr: String,
    #[serde(rename = "PeerRelay", default)]
    peer_relay: String,
    #[serde(rename = "Relay", default)]
    relay: String,
}

impl From<RawPeerStatus> for PeerStatus {
    fn from(raw: RawPeerStatus) -> Self {
        Self {
            route: route(&raw.cur_addr, &raw.peer_relay, &raw.relay),
            last_seen_unix_s: raw.last_seen.filter(|_| !raw.online),
            shared: raw.sharer != UserId::default() || raw.sharee_node,
            id: raw.id,
            host_name: raw.host_name,
            dns_name: raw.dns_name,
            os: raw.os,
            user: raw.user,
            addresses: raw.addresses,
            online: raw.online,
            tags: raw.tags,
            cap_map: raw.cap_map,
        }
    }
}

fn instant<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<i64>, D::Error> {
    let text = Option::<String>::deserialize(deserializer)?;
    Ok(text
        .as_deref()
        .and_then(unix_seconds)
        .filter(|&seconds| seconds > 0))
}

fn route(cur_addr: &str, peer_relay: &str, relay: &str) -> Option<Route> {
    [
        (cur_addr, Route::Direct),
        (peer_relay, Route::PeerRelay),
        (relay, Route::Derp),
    ]
    .into_iter()
    .find(|(address, _)| !address.is_empty())
    .map(|(_, route)| route)
}
