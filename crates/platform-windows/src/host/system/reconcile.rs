use openremote_media::IndicatorInfo;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum IndicatorChange {
    Keep,
    Show(IndicatorInfo),
    Hide,
}

pub(crate) fn reconcile(
    shown: Option<&IndicatorInfo>,
    wanted: Option<&IndicatorInfo>,
    desktop_switched: bool,
) -> IndicatorChange {
    match wanted {
        None if shown.is_some() => IndicatorChange::Hide,
        None => IndicatorChange::Keep,
        Some(wanted) if shown == Some(wanted) && !desktop_switched => IndicatorChange::Keep,
        Some(wanted) => IndicatorChange::Show(wanted.clone()),
    }
}

#[cfg(test)]
mod tests {
    use openremote_media::Role;

    use super::*;

    fn info(user: &str, role: Role) -> IndicatorInfo {
        IndicatorInfo {
            device_name: "Mac mini".to_owned(),
            user_name: user.to_owned(),
            role,
        }
    }

    #[test]
    fn the_indicator_is_recreated_only_when_it_must_change_or_move_desktop() {
        let alice = info("alice", Role::View);
        let alice_in_control = info("alice", Role::Control);
        let cases = [
            (None, None, false, IndicatorChange::Keep),
            (None, None, true, IndicatorChange::Keep),
            (Some(&alice), None, false, IndicatorChange::Hide),
            (Some(&alice), None, true, IndicatorChange::Hide),
            (None, Some(&alice), false, IndicatorChange::Show(alice.clone())),
            (Some(&alice), Some(&alice), false, IndicatorChange::Keep),
            (
                Some(&alice),
                Some(&alice),
                true,
                IndicatorChange::Show(alice.clone()),
            ),
            (
                Some(&alice),
                Some(&alice_in_control),
                false,
                IndicatorChange::Show(alice_in_control.clone()),
            ),
        ];
        for (shown, wanted, switched, change) in cases {
            assert_eq!(
                reconcile(shown, wanted, switched),
                change,
                "{shown:?} {wanted:?} {switched}"
            );
        }
    }
}
