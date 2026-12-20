use crate::words::Words;

const JOINERS: [char; 3] = ['-', '\'', '\u{2019}'];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Visitor<'a> {
    pub(crate) person: &'a str,
    pub(crate) device: &'a str,
}

impl Visitor<'_> {
    pub(crate) fn device_names_person(self) -> bool {
        let device = self.device.to_lowercase();
        given_name(self.person).is_some_and(|given| {
            spellings(&given)
                .iter()
                .any(|spelling| begins_a_word(&device, spelling))
        })
    }

    pub(crate) fn worth_naming(self) -> bool {
        given_name(self.person).is_some() && !self.device_names_person()
    }

    pub(crate) fn say(
        self,
        words: Words,
        [with_person, device_only]: [&str; 2],
        more: &[(&str, &str)],
    ) -> String {
        let key = if self.worth_naming() {
            with_person
        } else {
            device_only
        };
        let mut args = vec![("user", self.person), ("device", self.device)];
        args.extend_from_slice(more);
        words.fill(key, &args)
    }
}

fn given_name(person: &str) -> Option<String> {
    let first = person.split_whitespace().next()?;
    let given = first.split('@').next().unwrap_or_default();
    (!given.is_empty()).then(|| given.to_lowercase())
}

fn spellings(given: &str) -> Vec<String> {
    let joined: String = given
        .chars()
        .filter(|character| !JOINERS.contains(character))
        .collect();
    [given.to_owned(), joined]
        .into_iter()
        .filter(|spelling| !spelling.is_empty())
        .collect()
}

fn begins_a_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(at, _)| {
        text[..at]
            .chars()
            .next_back()
            .is_none_or(|before| !before.is_alphanumeric())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Language;

    fn visitor<'a>(person: &'a str, device: &'a str) -> Visitor<'a> {
        Visitor { person, device }
    }

    #[test]
    fn a_device_names_its_person_when_a_word_in_it_begins_with_their_given_name() {
        let cases = [
            ("Alice Kim", "Alice’s iPhone", true),
            ("Alice Kim", "Alice's iPhone", true),
            ("Alice Kim", "alices-iphone", true),
            ("alice", "ALICE-PC", true),
            ("Alice", "MacBook of Alice", true),
            ("Alice", "iPad (Alice)", true),
            ("Jean-Luc Picard", "Jean-Luc’s iPad", true),
            ("Jean-Luc Picard", "jeanlucs-ipad", true),
            ("D’Arcy Smith", "darcys-mac", true),
            ("alice@example.com", "alices-iphone", true),
            ("민수", "민수의 iPad", true),
            ("Alice Kim", "iPad", false),
            ("Kim Alice", "Alice’s iPhone", false),
            ("Al", "Galaxy Tab", false),
            ("Bo", "MacBook Pro", false),
            ("김민수", "민수의 iPad", false),
            ("", "iPad", false),
            ("-", "iPad", false),
        ];
        for (person, device, named) in cases {
            assert_eq!(
                visitor(person, device).device_names_person(),
                named,
                "{person} / {device}"
            );
        }
    }

    #[test]
    fn a_person_is_worth_naming_only_when_there_is_one_and_the_device_does_not_name_them() {
        let cases = [
            ("Alice", "iPad", true),
            ("Alice", "Alice’s iPhone", false),
            ("", "iPad", false),
            ("   ", "iPad", false),
        ];
        for (person, device, worth) in cases {
            assert_eq!(
                visitor(person, device).worth_naming(),
                worth,
                "{person:?} / {device}"
            );
        }
    }

    #[test]
    fn the_sentence_leaves_the_person_out_when_the_device_already_names_them() {
        let keys = ["approval.request", "approval.request_from_device"];
        let cases = [
            (Language::En, "Alice", "iPad", "Alice’s iPad wants to connect"),
            (
                Language::En,
                "Alice",
                "Alice’s iPhone",
                "Alice’s iPhone wants to connect",
            ),
            (
                Language::En,
                "alice",
                "alices-iphone",
                "alices-iphone wants to connect",
            ),
            (Language::En, "", "iPad", "iPad wants to connect"),
            (Language::Ko, "민수", "iPad", "민수의 iPad에서 들어오려고 해요"),
            (
                Language::Ko,
                "Alice",
                "Alice’s iPhone",
                "Alice’s iPhone에서 들어오려고 해요",
            ),
            (
                Language::Ko,
                "민수",
                "민수의 iPad",
                "민수의 iPad에서 들어오려고 해요",
            ),
        ];
        for (language, person, device, expected) in cases {
            assert_eq!(visitor(person, device).say(Words(language), keys, &[]), expected);
        }
    }
}
