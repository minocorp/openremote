use crate::Peer;

pub fn can_take_over(current: &Peer, requester: &Peer) -> bool {
    !current.is_tagged() && !requester.is_tagged() && current.user == requester.user
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::UserId;

    fn node(user: i64) -> Peer {
        Peer {
            user: UserId(user),
            ..Peer::default()
        }
    }

    fn tagged(user: i64) -> Peer {
        Peer {
            tags: vec!["tag:kiosk".to_owned()],
            ..node(user)
        }
    }

    #[test]
    fn only_the_same_tailscale_user_on_untagged_devices_may_take_over() {
        let table = [
            (node(1), node(1), true),
            (node(1), node(2), false),
            (node(1), tagged(1), false),
            (tagged(1), node(1), false),
            (tagged(1), tagged(1), false),
        ];
        for (current, requester, expected) in table {
            assert_eq!(
                can_take_over(&current, &requester),
                expected,
                "{current:?} {requester:?}"
            );
        }
    }

    #[test]
    fn a_shared_device_of_the_same_user_may_take_over() {
        let requester = Peer {
            shared: true,
            ..node(1)
        };

        assert!(can_take_over(&node(1), &requester));
    }
}
