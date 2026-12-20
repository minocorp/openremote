use serde_json::Value;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UserId(pub i64);

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Peer {
    pub user: UserId,
    pub login_name: String,
    pub display_name: String,
    pub tags: Vec<String>,
    pub shared: bool,
    pub grants: Vec<Value>,
}

impl Peer {
    pub fn is_tagged(&self) -> bool {
        !self.tags.is_empty()
    }
}
