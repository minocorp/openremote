use crate::Language;

const LOCALE_VARIABLES: [&str; 3] = ["LC_ALL", "LC_MESSAGES", "LANG"];
const PRIORITY_LIST: &str = "LANGUAGE";

pub fn preferred_language<'a>(tags: impl IntoIterator<Item = &'a str>) -> Language {
    tags.into_iter()
        .find_map(|tag| Language::from_code(&primary_subtag(tag)))
        .unwrap_or(Language::En)
}

pub fn locale_language(variable: impl Fn(&str) -> Option<String>) -> Language {
    let locale = LOCALE_VARIABLES
        .into_iter()
        .filter_map(&variable)
        .find(|value| !value.is_empty())
        .unwrap_or_default();
    let listed = variable(PRIORITY_LIST).unwrap_or_default();
    let tags: Vec<String> = listed
        .split(':')
        .map(str::to_owned)
        .chain([locale])
        .map(|tag| tag.split(['.', '@']).next().unwrap_or_default().to_owned())
        .collect();
    preferred_language(tags.iter().map(String::as_str))
}

fn primary_subtag(tag: &str) -> String {
    tag.split(['-', '_'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn from_locale(variables: &[(&str, &str)]) -> Language {
        let variables: HashMap<&str, &str> = variables.iter().copied().collect();
        locale_language(|name| variables.get(name).map(|value| (*value).to_owned()))
    }

    #[test]
    fn the_first_preferred_language_with_strings_wins() {
        let cases: [(&[&str], Language); 9] = [
            (&["ko-KR"], Language::Ko),
            (&["en-US"], Language::En),
            (&["ko"], Language::Ko),
            (&["fr-FR", "ko-KR", "en-US"], Language::Ko),
            (&["en-GB", "ko-KR"], Language::En),
            (&["zh-Hans-CN", "ko-KR"], Language::Ko),
            (&["KO-kr"], Language::Ko),
            (&["ko_KR"], Language::Ko),
            (&["kok-IN"], Language::En),
        ];
        for (tags, expected) in cases {
            assert_eq!(preferred_language(tags.iter().copied()), expected, "{tags:?}");
        }
    }

    #[test]
    fn english_is_used_when_no_preferred_language_has_strings() {
        assert_eq!(preferred_language([]), Language::En);
        assert_eq!(preferred_language(["fr-FR", "de-DE", ""]), Language::En);
    }

    #[test]
    fn the_locale_picks_the_language_of_the_strings() {
        let cases: [(&[(&str, &str)], Language); 7] = [
            (&[], Language::En),
            (&[("LANG", "ko_KR.UTF-8")], Language::Ko),
            (&[("LANG", "C.UTF-8")], Language::En),
            (
                &[("LANG", "ko_KR.UTF-8"), ("LC_ALL", "en_US.UTF-8")],
                Language::En,
            ),
            (&[("LC_ALL", ""), ("LC_MESSAGES", "ko_KR.UTF-8")], Language::Ko),
            (&[("LANGUAGE", "fr:ko"), ("LANG", "en_US.UTF-8")], Language::Ko),
            (&[("LANGUAGE", "de_DE"), ("LANG", "ko_KR@euro")], Language::Ko),
        ];
        for (variables, expected) in cases {
            assert_eq!(from_locale(variables), expected, "{variables:?}");
        }
    }
}
