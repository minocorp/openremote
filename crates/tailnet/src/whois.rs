use serde::Deserialize;

use crate::types::nullable;
use crate::{CapMap, StableNodeId, UserId, UserProfile};

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct WhoIs {
    #[serde(rename = "Node")]
    pub node: Node,
    #[serde(rename = "UserProfile")]
    pub user: UserProfile,
    #[serde(rename = "CapMap", default)]
    pub cap_map: CapMap,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(from = "RawNode")]
pub struct Node {
    pub id: StableNodeId,
    pub user: UserId,
    pub tags: Vec<String>,
    pub shared: bool,
}

#[derive(Deserialize)]
struct RawNode {
    #[serde(rename = "StableID", default)]
    id: StableNodeId,
    #[serde(rename = "User", default)]
    user: UserId,
    #[serde(rename = "Sharer", default)]
    sharer: UserId,
    #[serde(rename = "Tags", default, deserialize_with = "nullable")]
    tags: Vec<String>,
    #[serde(rename = "Hostinfo", default, deserialize_with = "nullable")]
    host_info: RawHostinfo,
}

#[derive(Default, Deserialize)]
struct RawHostinfo {
    #[serde(rename = "ShareeNode", default)]
    sharee_node: bool,
}

impl From<RawNode> for Node {
    fn from(raw: RawNode) -> Self {
        Self {
            shared: raw.sharer != UserId::default() || raw.host_info.sharee_node,
            id: raw.id,
            user: raw.user,
            tags: raw.tags,
        }
    }
}
