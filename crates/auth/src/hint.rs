use serde_json::Value;

use crate::{CAPABILITY, Peer};

const GRANT_PORT: &str = "udp:41900";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DenyHint {
    HostTagged { tags: Vec<String>, grant: String },
    OtherOwner(String),
    Unknown,
}

pub fn deny_hint(viewer: Option<&Peer>, host: Option<&Peer>) -> DenyHint {
    match (viewer, host) {
        (Some(viewer), Some(host)) if host.is_tagged() => DenyHint::HostTagged {
            tags: host.tags.clone(),
            grant: grant(viewer, &host.tags),
        },
        (Some(viewer), Some(host)) if host.user != viewer.user => DenyHint::OtherOwner(owner_name(host)),
        _ => DenyHint::Unknown,
    }
}

fn grant(viewer: &Peer, host_tags: &[String]) -> String {
    let sources = if viewer.is_tagged() {
        viewer.tags.clone()
    } else {
        vec![viewer.login_name.clone()]
    };
    format!(
        r#"{{"src":{},"dst":{},"ip":["{GRANT_PORT}"],"app":{{"{CAPABILITY}":[{{"role":"control"}}]}}}}"#,
        Value::from(sources),
        Value::from(host_tags.to_vec()),
    )
}

fn owner_name(host: &Peer) -> String {
    if host.display_name.is_empty() {
        host.login_name.clone()
    } else {
        host.display_name.clone()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::UserId;

    fn alice() -> Peer {
        Peer {
            user: UserId(1001),
            login_name: "alice@example.com".to_owned(),
            display_name: "Alice Example".to_owned(),
            ..Peer::default()
        }
    }

    fn bob() -> Peer {
        Peer {
            user: UserId(2002),
            login_name: "bob@example.com".to_owned(),
            display_name: "Bob Example".to_owned(),
            ..Peer::default()
        }
    }

    fn home_server() -> Peer {
        Peer {
            tags: vec!["tag:server".to_owned(), "tag:home".to_owned()],
            ..alice()
        }
    }

    fn grant_of(hint: &DenyHint) -> Value {
        let DenyHint::HostTagged { grant, .. } = hint else {
            panic!("{hint:?}")
        };
        serde_json::from_str(grant).unwrap()
    }

    #[test]
    fn a_tagged_host_suggests_a_grant_for_this_viewer_and_the_host_tags() {
        let hint = deny_hint(Some(&alice()), Some(&home_server()));

        assert_eq!(
            hint,
            DenyHint::HostTagged {
                tags: vec!["tag:server".to_owned(), "tag:home".to_owned()],
                grant: r#"{"src":["alice@example.com"],"dst":["tag:server","tag:home"],"ip":["udp:41900"],"app":{"minocorp.io/cap/openremote":[{"role":"control"}]}}"#.to_owned(),
            }
        );
    }

    #[test]
    fn the_grant_is_valid_json_even_for_unusual_login_names() {
        let viewer = Peer {
            login_name: "al\"ice\\@example.com".to_owned(),
            ..alice()
        };

        let grant = grant_of(&deny_hint(Some(&viewer), Some(&home_server())));

        assert_eq!(grant["src"], json!(["al\"ice\\@example.com"]));
    }

    #[test]
    fn a_tagged_viewer_is_granted_by_its_tags() {
        let viewer = Peer {
            tags: vec!["tag:kiosk".to_owned()],
            ..alice()
        };

        let grant = grant_of(&deny_hint(Some(&viewer), Some(&home_server())));

        assert_eq!(grant["src"], json!(["tag:kiosk"]));
    }

    #[test]
    fn the_tag_check_comes_before_the_owner_check() {
        let host = Peer {
            tags: vec!["tag:server".to_owned()],
            ..bob()
        };

        assert!(matches!(
            deny_hint(Some(&alice()), Some(&host)),
            DenyHint::HostTagged { .. }
        ));
    }

    #[test]
    fn another_users_host_names_its_owner() {
        assert_eq!(
            deny_hint(Some(&alice()), Some(&bob())),
            DenyHint::OtherOwner("Bob Example".to_owned())
        );
    }

    #[test]
    fn an_owner_without_a_display_name_is_named_by_login() {
        let host = Peer {
            display_name: String::new(),
            ..bob()
        };

        assert_eq!(
            deny_hint(Some(&alice()), Some(&host)),
            DenyHint::OtherOwner("bob@example.com".to_owned())
        );
    }

    #[test]
    fn everything_else_is_unknown() {
        let table = [
            (Some(alice()), Some(alice())),
            (None, Some(home_server())),
            (Some(alice()), None),
            (None, None),
        ];
        for (viewer, host) in table {
            assert_eq!(
                deny_hint(viewer.as_ref(), host.as_ref()),
                DenyHint::Unknown,
                "{viewer:?} {host:?}"
            );
        }
    }
}
