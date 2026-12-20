use openremote_media::{IndicatorInfo, IndicatorText};
use openremote_proto::{WireEnum, ipc::CurrentSession};
use openremote_text::{Language, session_activity, text};

pub(crate) fn indicator_text(language: Language) -> IndicatorText {
    IndicatorText::new(
        move |info| session_activity(language, &session(info)),
        word(language, "host.end"),
    )
}

pub(crate) fn word(language: Language, key: &str) -> String {
    text(language, key).map_or_else(|| key.to_owned(), str::to_owned)
}

fn session(info: &IndicatorInfo) -> CurrentSession {
    CurrentSession {
        device_name: info.device_name.clone(),
        user_name: info.user_name.clone(),
        role: info.role.to_wire(),
        ..CurrentSession::default()
    }
}

#[cfg(test)]
mod tests {
    use openremote_media::Role;

    use super::*;

    fn visit(user_name: &str, device_name: &str, role: Role) -> IndicatorInfo {
        IndicatorInfo {
            device_name: device_name.to_owned(),
            user_name: user_name.to_owned(),
            role,
        }
    }

    #[test]
    fn the_indicator_says_whether_the_screen_is_viewed_or_controlled() {
        let cases = [
            (Language::En, Role::View, "Viewed from alice@example.com’s iPad"),
            (
                Language::En,
                Role::Control,
                "Controlled from alice@example.com’s iPad",
            ),
            (Language::Ko, Role::View, "alice@example.com의 iPad에서 보는 중"),
            (
                Language::Ko,
                Role::Control,
                "alice@example.com의 iPad에서 조작 중",
            ),
        ];
        for (language, role, expected) in cases {
            assert_eq!(
                indicator_text(language).title(&visit("alice@example.com", "iPad", role)),
                expected,
                "{language:?} {role:?}"
            );
        }
    }

    #[test]
    fn the_indicator_leaves_the_person_out_when_the_device_already_names_them() {
        let cases = [
            (
                Language::En,
                "Alice Kim",
                "Alice’s iPad",
                "Viewed from Alice’s iPad",
            ),
            (
                Language::Ko,
                "Alice Kim",
                "Alice’s iPad",
                "Alice’s iPad에서 보는 중",
            ),
            (Language::En, "", "iPad", "Viewed from iPad"),
            (
                Language::Ko,
                "민수",
                "민수의 Mac mini",
                "민수의 Mac mini에서 보는 중",
            ),
        ];
        for (language, user, device, expected) in cases {
            assert_eq!(
                indicator_text(language).title(&visit(user, device, Role::View)),
                expected,
                "{language:?} {user} {device}"
            );
        }
    }

    #[test]
    fn the_indicator_offers_to_disconnect() {
        assert_eq!(indicator_text(Language::En).end(), "Disconnect");
        assert_eq!(indicator_text(Language::Ko).end(), "끊기");
    }

    #[test]
    fn a_word_without_strings_falls_back_to_its_key() {
        assert_eq!(word(Language::En, "host.no_such_word"), "host.no_such_word");
    }
}
