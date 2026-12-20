use std::ptr;

use objc2_core_foundation::{CFData, CFString, CFType};
use objc2_security::{
    SecItemAdd, SecItemCopyMatching, SecItemDelete, SecItemUpdate, kSecAttrAccessGroup, kSecAttrAccessible,
    kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly, kSecAttrAccount, kSecAttrService, kSecClass,
    kSecClassGenericPassword, kSecMatchLimit, kSecMatchLimitOne, kSecReturnData,
    kSecUseDataProtectionKeychain, kSecValueData,
};
use openremote_store::{SecretStore, StoreError};

use crate::{cf, error::AppleError};

const SERVICE: &str = "io.minocorp.openremote";
const ITEM_NOT_FOUND: i32 = -25_300;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Done,
    Missing,
    Failed(i32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Keychain {
    DataProtection {
        access_group: String,
    },
    #[cfg(target_os = "macos")]
    Login,
}

impl Keychain {
    #[cfg(target_os = "macos")]
    fn for_this_process(access_group: String) -> Self {
        Self::choose(access_group, &entitlement::keychain_access_groups())
    }

    #[cfg(target_os = "ios")]
    const fn for_this_process(access_group: String) -> Self {
        Self::DataProtection { access_group }
    }

    #[cfg(target_os = "macos")]
    fn choose(access_group: String, entitled: &[String]) -> Self {
        if entitled.contains(&access_group) {
            Self::DataProtection { access_group }
        } else {
            Self::Login
        }
    }

    #[cfg_attr(target_os = "ios", expect(clippy::unnecessary_wraps))]
    fn access_group(&self) -> Option<&str> {
        match self {
            Self::DataProtection { access_group } => Some(access_group),
            #[cfg(target_os = "macos")]
            Self::Login => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeychainSecretStore {
    keychain: Keychain,
}

impl KeychainSecretStore {
    pub fn new(access_group: impl Into<String>) -> Self {
        let keychain = Keychain::for_this_process(access_group.into());
        tracing::info!(
            data_protection = keychain.access_group().is_some(),
            "keychain chosen"
        );
        Self { keychain }
    }

    fn with_query<R>(
        &self,
        name: &str,
        extra: &[(&CFString, &CFType)],
        run: impl FnOnce(&cf::Dictionary) -> R,
    ) -> R {
        let service = CFString::from_static_str(SERVICE);
        let account = CFString::from_str(name);
        let group = self.keychain.access_group().map(CFString::from_str);
        let mut pairs: Vec<(&CFString, &CFType)> = unsafe {
            vec![
                (kSecClass, kSecClassGenericPassword),
                (kSecAttrService, &service),
                (kSecAttrAccount, &account),
            ]
        };
        if let Some(group) = &group {
            let shared: [(&CFString, &CFType); 2] = unsafe {
                [
                    (kSecAttrAccessGroup, group),
                    (kSecUseDataProtectionKeychain, cf::boolean(true)),
                ]
            };
            pairs.extend(shared);
        }
        pairs.extend_from_slice(extra);
        run(&cf::dictionary(&pairs))
    }

    fn add(&self, name: &str, data: &CFData) -> i32 {
        let mut extra: Vec<(&CFString, &CFType)> = vec![(unsafe { kSecValueData }, data)];
        if self.keychain.access_group().is_some() {
            let accessible: (&CFString, &CFType) = unsafe {
                (
                    kSecAttrAccessible,
                    kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
                )
            };
            extra.push(accessible);
        }
        self.with_query(name, &extra, |query| unsafe {
            SecItemAdd(query.as_opaque(), ptr::null_mut())
        })
    }
}

impl SecretStore for KeychainSecretStore {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, StoreError> {
        let extra: [(&CFString, &CFType); 2] = unsafe {
            [
                (kSecReturnData, cf::boolean(true)),
                (kSecMatchLimit, kSecMatchLimitOne),
            ]
        };
        let mut found: *const CFType = ptr::null();
        let status = self.with_query(name, &extra, |query| unsafe {
            SecItemCopyMatching(query.as_opaque(), &raw mut found)
        });
        let found = cf::take_created(found.cast_mut());
        match outcome(status) {
            Outcome::Done => Ok(found
                .and_then(|value| value.downcast::<CFData>().ok())
                .map(|data| data.to_vec())),
            Outcome::Missing => Ok(None),
            Outcome::Failed(status) => Err(failure("SecItemCopyMatching", status)),
        }
    }

    fn put(&self, name: &str, secret: &[u8]) -> Result<(), StoreError> {
        let data = CFData::from_bytes(secret);
        let update = cf::dictionary(&[(unsafe { kSecValueData }, &data)]);
        let status = self.with_query(name, &[], |query| unsafe {
            SecItemUpdate(query.as_opaque(), update.as_opaque())
        });
        match outcome(status) {
            Outcome::Done => return Ok(()),
            Outcome::Missing => {}
            Outcome::Failed(status) => return Err(failure("SecItemUpdate", status)),
        }
        let status = self.add(name, &data);
        match outcome(status) {
            Outcome::Done => Ok(()),
            Outcome::Missing | Outcome::Failed(_) => Err(failure("SecItemAdd", status)),
        }
    }

    fn delete(&self, name: &str) -> Result<(), StoreError> {
        let status = self.with_query(name, &[], |query| unsafe { SecItemDelete(query.as_opaque()) });
        match outcome(status) {
            Outcome::Done | Outcome::Missing => Ok(()),
            Outcome::Failed(status) => Err(failure("SecItemDelete", status)),
        }
    }
}

const fn outcome(status: i32) -> Outcome {
    match status {
        0 => Outcome::Done,
        ITEM_NOT_FOUND => Outcome::Missing,
        other => Outcome::Failed(other),
    }
}

fn failure(call: &'static str, status: i32) -> StoreError {
    StoreError::Secret(Box::new(AppleError::Os { call, status }))
}

#[cfg(target_os = "macos")]
mod entitlement {
    use std::ptr;

    use objc2_core_foundation::{CFArray, CFRetained, CFString, CFType};
    use objc2_security::SecTask;

    const KEYCHAIN_ACCESS_GROUPS: &str = "keychain-access-groups";

    pub(super) fn keychain_access_groups() -> Vec<String> {
        let Some(task) = (unsafe { SecTask::from_self(None) }) else {
            return Vec::new();
        };
        let name = CFString::from_static_str(KEYCHAIN_ACCESS_GROUPS);
        let Some(array) = unsafe { task.value_for_entitlement(&name, ptr::null_mut()) }
            .and_then(|value| value.downcast::<CFArray>().ok())
        else {
            return Vec::new();
        };
        let array: CFRetained<CFArray<CFType>> = unsafe { CFRetained::cast_unchecked(array) };
        array
            .iter()
            .filter_map(|value| value.downcast::<CFString>().ok())
            .map(|group| group.to_string())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GROUP: &str = "ABCDE12345.io.minocorp.openremote";

    #[test]
    fn a_missing_item_is_not_an_error() {
        assert_eq!(outcome(0), Outcome::Done);
        assert_eq!(outcome(-25_300), Outcome::Missing);
        assert_eq!(outcome(-34_018), Outcome::Failed(-34_018));
    }

    #[test]
    fn keychain_failures_name_the_call_and_status() {
        let error = failure("SecItemAdd", -34_018);
        let source = std::error::Error::source(&error).unwrap().to_string();
        assert_eq!(source, "SecItemAdd failed with status -34018");
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn the_shared_keychain_is_used_only_when_the_process_is_entitled_to_its_group() {
        let entitled = |groups: &[&str]| groups.iter().map(|group| (*group).to_owned()).collect::<Vec<_>>();
        let cases = [
            (
                entitled(&[GROUP]),
                Keychain::DataProtection {
                    access_group: GROUP.to_owned(),
                },
            ),
            (
                entitled(&["ZZZZZ99999.example.other", GROUP]),
                Keychain::DataProtection {
                    access_group: GROUP.to_owned(),
                },
            ),
            (entitled(&[]), Keychain::Login),
            (entitled(&["ZZZZZ99999.io.minocorp.openremote"]), Keychain::Login),
        ];
        for (groups, expected) in cases {
            assert_eq!(
                Keychain::choose(GROUP.to_owned(), &groups),
                expected,
                "{groups:?}"
            );
        }
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn only_the_shared_keychain_names_an_access_group() {
        let shared = Keychain::DataProtection {
            access_group: GROUP.to_owned(),
        };
        assert_eq!(shared.access_group(), Some(GROUP));
        assert_eq!(Keychain::Login.access_group(), None);
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn an_unsigned_test_binary_has_no_keychain_entitlement_and_uses_the_login_keychain() {
        assert_eq!(entitlement::keychain_access_groups(), Vec::<String>::new());
        assert_eq!(KeychainSecretStore::new(GROUP).keychain, Keychain::Login);
    }

    #[test]
    #[ignore = "writes to the login keychain of the person running the tests"]
    fn a_secret_round_trips_and_disappears_when_deleted() {
        let store = KeychainSecretStore::new(GROUP);
        store.put("test-secret", b"first").unwrap();
        store.put("test-secret", b"second").unwrap();
        assert_eq!(store.get("test-secret").unwrap(), Some(b"second".to_vec()));
        store.delete("test-secret").unwrap();
        assert_eq!(store.get("test-secret").unwrap(), None);
        store.delete("test-secret").unwrap();
    }
}
