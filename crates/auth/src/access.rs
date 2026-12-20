use serde_json::Value;

use crate::{Peer, Role};

pub const CAPABILITY: &str = "minocorp.io/cap/openremote";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Owner,
    Granted(Role),
    Denied,
}

impl Access {
    pub fn role(self) -> Option<Role> {
        match self {
            Self::Owner => Some(Role::Control),
            Self::Granted(role) => Some(role),
            Self::Denied => None,
        }
    }

    pub fn sees_directory(self) -> bool {
        self == Self::Owner
    }
}

pub fn allow(host: &Peer, viewer: Option<&Peer>) -> Access {
    let Some(viewer) = viewer else {
        return Access::Denied;
    };
    if owns(host, viewer) {
        return Access::Owner;
    }
    granted_role(&viewer.grants).map_or(Access::Denied, Access::Granted)
}

fn owns(host: &Peer, viewer: &Peer) -> bool {
    !host.is_tagged() && !viewer.is_tagged() && viewer.user == host.user && !viewer.shared
}

fn granted_role(grants: &[Value]) -> Option<Role> {
    grants.iter().filter_map(role_in).max()
}

fn role_in(grant: &Value) -> Option<Role> {
    match grant.get("role")?.as_str()? {
        "view" => Some(Role::View),
        "control" => Some(Role::Control),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::UserId;

    const ALICE: UserId = UserId(1001);
    const BOB: UserId = UserId(2002);

    fn node(user: UserId) -> Peer {
        Peer {
            user,
            ..Peer::default()
        }
    }

    fn tagged(user: UserId) -> Peer {
        Peer {
            tags: vec!["tag:server".to_owned()],
            ..node(user)
        }
    }

    fn shared(user: UserId) -> Peer {
        Peer {
            shared: true,
            ..node(user)
        }
    }

    fn granted(mut peer: Peer, grants: Vec<Value>) -> Peer {
        peer.grants = grants;
        peer
    }

    #[test]
    fn the_same_untagged_unshared_user_is_the_owner_with_control() {
        let access = allow(&node(ALICE), Some(&node(ALICE)));

        assert_eq!(access, Access::Owner);
        assert_eq!(access.role(), Some(Role::Control));
    }

    #[test]
    fn ownership_needs_both_sides_untagged_the_same_user_and_no_sharing() {
        let table = [
            (node(ALICE), tagged(ALICE), Access::Denied),
            (tagged(ALICE), node(ALICE), Access::Denied),
            (tagged(ALICE), tagged(ALICE), Access::Denied),
            (node(ALICE), shared(ALICE), Access::Denied),
            (node(ALICE), node(BOB), Access::Denied),
        ];
        for (host, viewer, expected) in table {
            assert_eq!(allow(&host, Some(&viewer)), expected, "{host:?} {viewer:?}");
        }
    }

    #[test]
    fn the_capability_value_decides_the_role_when_the_viewer_is_not_the_owner() {
        let table = [
            (vec![json!({"role": "view"})], Access::Granted(Role::View)),
            (vec![json!({"role": "control"})], Access::Granted(Role::Control)),
            (
                vec![json!({"role": "view"}), json!({"role": "control"})],
                Access::Granted(Role::Control),
            ),
            (
                vec![json!({"role": "control"}), json!({"role": "view"})],
                Access::Granted(Role::Control),
            ),
            (
                vec![json!({"role": "view", "note": "extra keys are fine"})],
                Access::Granted(Role::View),
            ),
        ];
        for (grants, expected) in table {
            assert_eq!(
                allow(&node(ALICE), Some(&granted(node(BOB), grants.clone()))),
                expected,
                "{grants:?}"
            );
        }
    }

    #[test]
    fn unknown_capability_values_are_ignored_and_nothing_usable_denies() {
        let table = [
            (
                vec![json!({"role": "admin"}), json!({"role": "view"})],
                Access::Granted(Role::View),
            ),
            (vec![json!({"role": "admin"})], Access::Denied),
            (vec![json!({"role": "Control"})], Access::Denied),
            (vec![json!({"role": 2})], Access::Denied),
            (vec![json!("control")], Access::Denied),
            (vec![json!({})], Access::Denied),
            (vec![json!(null)], Access::Denied),
            (vec![], Access::Denied),
        ];
        for (grants, expected) in table {
            assert_eq!(
                allow(&node(ALICE), Some(&granted(node(BOB), grants.clone()))),
                expected,
                "{grants:?}"
            );
        }
    }

    #[test]
    fn tagged_and_shared_viewers_can_still_enter_through_the_capability() {
        let host = tagged(ALICE);

        assert_eq!(
            allow(
                &host,
                Some(&granted(tagged(ALICE), vec![json!({"role": "control"})]))
            ),
            Access::Granted(Role::Control)
        );
        assert_eq!(
            allow(
                &node(ALICE),
                Some(&granted(shared(ALICE), vec![json!({"role": "view"})]))
            ),
            Access::Granted(Role::View)
        );
    }

    #[test]
    fn the_owner_keeps_control_even_with_a_lower_capability() {
        let viewer = granted(node(ALICE), vec![json!({"role": "view"})]);

        assert_eq!(allow(&node(ALICE), Some(&viewer)), Access::Owner);
    }

    #[test]
    fn a_failed_whois_denies() {
        assert_eq!(allow(&node(ALICE), None), Access::Denied);
    }

    #[test]
    fn only_the_owner_sees_the_device_directory() {
        let table = [
            (Access::Owner, Some(Role::Control), true),
            (Access::Granted(Role::Control), Some(Role::Control), false),
            (Access::Granted(Role::View), Some(Role::View), false),
            (Access::Denied, None, false),
        ];
        for (access, role, directory) in table {
            assert_eq!(access.role(), role, "{access:?}");
            assert_eq!(access.sees_directory(), directory, "{access:?}");
        }
    }

    #[test]
    fn the_capability_name_is_the_project_identifier() {
        assert_eq!(CAPABILITY, "minocorp.io/cap/openremote");
    }
}
