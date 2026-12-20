use std::ptr::NonNull;

use objc2_core_foundation::{CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType, Type};

pub(crate) type Dictionary = CFRetained<CFDictionary<CFString, CFType>>;

pub(crate) fn dictionary(pairs: &[(&CFString, &CFType)]) -> Dictionary {
    let keys: Vec<&CFString> = pairs.iter().map(|(key, _)| *key).collect();
    let values: Vec<&CFType> = pairs.iter().map(|(_, value)| *value).collect();
    CFDictionary::from_slices(&keys, &values)
}

pub(crate) fn int(value: i64) -> CFRetained<CFNumber> {
    CFNumber::new_i64(value)
}

#[cfg(target_os = "macos")]
pub(crate) fn float(value: f64) -> CFRetained<CFNumber> {
    CFNumber::new_f64(value)
}

pub(crate) fn boolean(value: bool) -> &'static CFBoolean {
    CFBoolean::new(value)
}

pub(crate) fn take_created<T: Type>(created: *mut T) -> Option<CFRetained<T>> {
    NonNull::new(created).map(|created| unsafe { CFRetained::from_raw(created) })
}
