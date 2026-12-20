use objc2_foundation::{NSBundle, NSLocale, NSString};

const VERSION_KEY: &str = "CFBundleShortVersionString";
const KEYCHAIN_ACCESS_GROUP_KEY: &str = "OpenRemoteKeychainAccessGroup";

pub fn app_version() -> Option<String> {
    info_string(VERSION_KEY)
}

pub fn keychain_access_group() -> Option<String> {
    info_string(KEYCHAIN_ACCESS_GROUP_KEY)
}

pub fn preferred_languages() -> Vec<String> {
    NSLocale::preferredLanguages()
        .iter()
        .map(|language| language.to_string())
        .collect()
}

fn info_string(key: &str) -> Option<String> {
    NSBundle::mainBundle()
        .objectForInfoDictionaryKey(&NSString::from_str(key))?
        .downcast::<NSString>()
        .ok()
        .map(|value| value.to_string())
        .filter(|value| !value.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_binary_has_no_bundle_version_or_keychain_group() {
        assert_eq!(app_version(), None);
        assert_eq!(keychain_access_group(), None);
    }

    #[test]
    fn the_system_lists_at_least_one_preferred_language() {
        assert!(preferred_languages().iter().any(|language| !language.is_empty()));
    }
}
