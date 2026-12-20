use openremote_text::{Language, text};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Words(pub(crate) Language);

impl Words {
    pub(crate) fn get(self, key: &str) -> String {
        text(self.0, key).map_or_else(|| key.to_owned(), str::to_owned)
    }

    pub(crate) fn language(self) -> Language {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_keys_read_the_design_strings_and_unknown_keys_show_themselves() {
        assert_eq!(Words(Language::En).get("home.title"), "Computers");
        assert_eq!(Words(Language::Ko).get("common.close"), "닫기");
        assert_eq!(Words(Language::En).get("no.such.key"), "no.such.key");
    }
}
