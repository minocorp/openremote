use std::path::{Path, PathBuf};

use objc2_foundation::{
    NSArray, NSFileManager, NSNumber, NSSearchPathDirectory, NSSearchPathDomainMask, NSString, NSURL,
    NSURLResourceKey, NSURLVolumeAvailableCapacityForImportantUsageKey,
};
use openremote_store::Paths;

use crate::error::AppleError;

#[cfg(target_os = "macos")]
const PRODUCT: Option<&str> = Some("OpenRemote");
#[cfg(target_os = "ios")]
const PRODUCT: Option<&str> = None;
const CACHE: &str = "cache";
const CODEC_CAPS: &str = "codec-caps.json";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplePaths {
    app_data: PathBuf,
    cache: PathBuf,
}

impl ApplePaths {
    pub fn new(application_support: &Path) -> Self {
        let app_data = PRODUCT.map_or_else(
            || application_support.to_path_buf(),
            |product| application_support.join(product),
        );
        Self {
            cache: app_data.join(CACHE),
            app_data,
        }
    }

    pub fn for_current_user() -> Result<Self, AppleError> {
        let base = user_folder(NSSearchPathDirectory::ApplicationSupportDirectory)
            .ok_or(AppleError::Unavailable("Application Support"))?;
        Ok(Self::new(&base))
    }

    pub fn codec_caps_file(&self) -> PathBuf {
        self.cache.join(CODEC_CAPS)
    }
}

#[cfg(target_os = "macos")]
pub fn downloads_folder() -> Option<PathBuf> {
    user_folder(NSSearchPathDirectory::DownloadsDirectory)
}

fn user_folder(directory: NSSearchPathDirectory) -> Option<PathBuf> {
    NSFileManager::defaultManager()
        .URLsForDirectory_inDomains(directory, NSSearchPathDomainMask::UserDomainMask)
        .firstObject()
        .and_then(|url| url.path())
        .map(|path| PathBuf::from(path.to_string()))
}

fn important_capacity_key() -> &'static NSURLResourceKey {
    unsafe { NSURLVolumeAvailableCapacityForImportantUsageKey }
}

fn volume_free_bytes(folder: &Path) -> Option<u64> {
    let url = NSURL::fileURLWithPath_isDirectory(&NSString::from_str(folder.to_str()?), true);
    let key = important_capacity_key();
    let values = url
        .resourceValuesForKeys_error(&NSArray::from_slice(&[key]))
        .ok()?;
    let number = values.objectForKey(key)?.downcast::<NSNumber>().ok()?;
    u64::try_from(number.longLongValue()).ok()
}

impl Paths for ApplePaths {
    fn app_data(&self) -> &Path {
        &self.app_data
    }

    fn cache(&self) -> &Path {
        &self.cache
    }

    fn host_data(&self) -> &Path {
        &self.app_data
    }

    fn free_bytes(&self, folder: &Path) -> Option<u64> {
        volume_free_bytes(folder)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUPPORT: &str = "/Users/alice/Library/Application Support";

    #[test]
    fn viewer_and_host_data_share_one_folder_with_the_cache_inside_it() {
        let paths = ApplePaths::new(Path::new(SUPPORT));
        let root = Path::new(SUPPORT).join("OpenRemote");
        assert_eq!(paths.app_data(), root);
        assert_eq!(paths.host_data(), root);
        assert_eq!(paths.cache(), root.join("cache"));
    }

    #[test]
    fn the_codec_capabilities_are_cached_beside_the_other_caches() {
        let paths = ApplePaths::new(Path::new(SUPPORT));
        assert_eq!(
            paths.codec_caps_file(),
            Path::new(SUPPORT).join("OpenRemote/cache/codec-caps.json")
        );
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn the_current_user_has_a_downloads_folder() {
        assert!(downloads_folder().is_some_and(|folder| folder.ends_with("Downloads")));
    }

    #[test]
    fn an_existing_folder_has_known_free_space_and_a_missing_one_does_not() {
        let folder = tempfile::tempdir().unwrap();
        let paths = ApplePaths::new(Path::new(SUPPORT));
        assert!(paths.free_bytes(folder.path()).is_some_and(|free| free > 0));
        assert_eq!(paths.free_bytes(&folder.path().join("missing")), None);
    }

    #[test]
    fn the_current_user_has_an_application_support_folder() {
        let paths = ApplePaths::for_current_user().unwrap();
        assert!(paths.app_data().ends_with("Application Support/OpenRemote"));
    }
}
