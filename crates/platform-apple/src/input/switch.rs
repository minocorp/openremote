const CJKV_LANGUAGES: [&str; 4] = ["ko", "ja", "zh", "vi"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InputSource {
    pub(crate) id: String,
    pub(crate) cjkv: bool,
    pub(crate) ascii_capable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SwitchKey {
    Toggle,
    Latin,
}

#[derive(Debug, Default)]
pub(crate) struct SourceSwitcher {
    last_cjkv: Option<String>,
    last_latin: Option<String>,
}

impl SourceSwitcher {
    pub(crate) fn plan(&mut self, key: SwitchKey, current: &str, enabled: &[InputSource]) -> Vec<String> {
        let current_is_cjkv = enabled.iter().any(|source| source.id == current && source.cjkv);
        let remembered = if current_is_cjkv {
            &mut self.last_cjkv
        } else {
            &mut self.last_latin
        };
        *remembered = Some(current.to_owned());
        let latin = pick(enabled, self.last_latin.as_deref(), false);
        let wants_cjkv = key == SwitchKey::Toggle && !current_is_cjkv;
        if !wants_cjkv {
            return latin.filter(|latin| latin != current).into_iter().collect();
        }
        match (pick(enabled, self.last_cjkv.as_deref(), true), latin) {
            (Some(cjkv), Some(latin)) => vec![cjkv.clone(), latin, cjkv],
            (Some(cjkv), None) => vec![cjkv],
            (None, _) => Vec::new(),
        }
    }
}

pub(crate) fn is_cjkv(primary_language: &str) -> bool {
    let base = primary_language.split(['-', '_']).next().unwrap_or_default();
    CJKV_LANGUAGES.contains(&base)
}

fn pick(enabled: &[InputSource], remembered: Option<&str>, cjkv: bool) -> Option<String> {
    let remembered = remembered.filter(|id| {
        enabled
            .iter()
            .any(|source| source.id == *id && source.cjkv == cjkv)
    });
    remembered.map(str::to_owned).or_else(|| {
        enabled
            .iter()
            .find(|source| source.cjkv == cjkv && (cjkv || source.ascii_capable))
            .map(|source| source.id.clone())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ABC: &str = "com.apple.keylayout.ABC";
    const RUSSIAN: &str = "com.apple.keylayout.Russian";
    const KOREAN: &str = "com.apple.inputmethod.Korean.2SetKorean";
    const JAPANESE: &str = "com.apple.inputmethod.Kotoeri.RomajiTyping.Japanese";

    fn source(id: &str, cjkv: bool, ascii_capable: bool) -> InputSource {
        InputSource {
            id: id.to_owned(),
            cjkv,
            ascii_capable,
        }
    }

    fn korean_mac() -> Vec<InputSource> {
        vec![
            source(RUSSIAN, false, false),
            source(ABC, false, true),
            source(KOREAN, true, false),
            source(JAPANESE, true, false),
        ]
    }

    #[test]
    fn toggling_from_a_latin_layout_selects_the_first_cjkv_source_by_way_of_the_latin_one() {
        let plan = SourceSwitcher::default().plan(SwitchKey::Toggle, ABC, &korean_mac());
        assert_eq!(plan, [KOREAN, ABC, KOREAN]);
    }

    #[test]
    fn toggling_from_a_cjkv_source_returns_to_the_previous_latin_layout() {
        let mut switcher = SourceSwitcher::default();
        switcher.plan(SwitchKey::Toggle, RUSSIAN, &korean_mac());
        assert_eq!(switcher.plan(SwitchKey::Toggle, KOREAN, &korean_mac()), [RUSSIAN]);
    }

    #[test]
    fn toggling_back_and_forth_remembers_the_cjkv_source_that_was_left() {
        let mut switcher = SourceSwitcher::default();
        switcher.plan(SwitchKey::Toggle, JAPANESE, &korean_mac());
        assert_eq!(
            switcher.plan(SwitchKey::Toggle, ABC, &korean_mac()),
            [JAPANESE, ABC, JAPANESE]
        );
    }

    #[test]
    fn without_a_remembered_layout_the_first_ascii_capable_one_is_chosen() {
        let plan = SourceSwitcher::default().plan(SwitchKey::Toggle, KOREAN, &korean_mac());
        assert_eq!(plan, [ABC]);
    }

    #[test]
    fn a_remembered_source_that_was_disabled_is_skipped() {
        let mut switcher = SourceSwitcher::default();
        switcher.plan(SwitchKey::Toggle, JAPANESE, &korean_mac());
        let without_japanese: Vec<InputSource> = korean_mac()
            .into_iter()
            .filter(|source| source.id != JAPANESE)
            .collect();
        assert_eq!(
            switcher.plan(SwitchKey::Toggle, ABC, &without_japanese),
            [KOREAN, ABC, KOREAN]
        );
    }

    #[test]
    fn the_latin_key_selects_the_latin_layout_and_does_nothing_on_one() {
        let mut switcher = SourceSwitcher::default();
        assert_eq!(switcher.plan(SwitchKey::Latin, KOREAN, &korean_mac()), [ABC]);
        assert_eq!(
            switcher.plan(SwitchKey::Latin, ABC, &korean_mac()),
            Vec::<String>::new()
        );
    }

    #[test]
    fn toggling_without_any_cjkv_source_does_nothing() {
        let latin_only = vec![source(ABC, false, true)];
        assert_eq!(
            SourceSwitcher::default().plan(SwitchKey::Toggle, ABC, &latin_only),
            Vec::<String>::new()
        );
    }

    #[test]
    fn cjkv_is_decided_by_the_primary_language() {
        for language in ["ko", "ja", "zh-Hans", "zh-Hant", "vi", "ko_KR"] {
            assert!(is_cjkv(language), "{language}");
        }
        for language in ["en", "ru", "kok", "", "jam"] {
            assert!(!is_cjkv(language), "{language}");
        }
    }
}
