use crate::Language;
use crate::generated::strings::render;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Words(pub(crate) Language);

impl Words {
    pub(crate) fn get(self, key: &str) -> String {
        self.fill(key, &[])
    }

    pub(crate) fn fill(self, key: &str, args: &[(&str, &str)]) -> String {
        let rendered = render(self.0, key, args);
        #[cfg(test)]
        reached::note(self.0, key, rendered.is_some());
        rendered.unwrap_or_else(|| key.to_owned())
    }
}

#[cfg(test)]
pub(crate) mod reached {
    use std::cell::RefCell;
    use std::collections::BTreeSet;

    use crate::Language;

    thread_local! {
        static REACHED: RefCell<BTreeSet<(&'static str, String)>> = RefCell::default();
        static MISSING: RefCell<BTreeSet<String>> = RefCell::default();
    }

    pub(crate) fn note(language: Language, key: &str, found: bool) {
        REACHED.with(|reached| reached.borrow_mut().insert((language.code(), key.to_owned())));
        if !found {
            MISSING.with(|missing| missing.borrow_mut().insert(key.to_owned()));
        }
    }

    pub(crate) fn take(language: Language) -> BTreeSet<String> {
        REACHED.with(|reached| {
            reached
                .borrow()
                .iter()
                .filter(|(code, _)| *code == language.code())
                .map(|(_, key)| key.clone())
                .collect()
        })
    }

    pub(crate) fn missing() -> BTreeSet<String> {
        MISSING.with(|missing| missing.borrow().clone())
    }
}
