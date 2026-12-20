use std::{
    ffi::{CStr, c_void},
    ptr::NonNull,
};

pub(crate) fn loaded(name: &CStr) -> Option<NonNull<c_void>> {
    NonNull::new(unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) })
}

pub(crate) fn in_library(path: &CStr, name: &CStr) -> Option<NonNull<c_void>> {
    let library = NonNull::new(unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL) })?;
    NonNull::new(unsafe { libc::dlsym(library.as_ptr(), name.as_ptr()) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbols_of_loaded_libraries_are_found() {
        assert!(loaded(c"CFRelease").is_some());
        assert!(loaded(c"OpenRemoteNoSuchSymbol").is_none());
    }

    #[test]
    fn a_missing_library_has_no_symbols() {
        assert!(
            in_library(
                c"/System/Library/Frameworks/OpenRemoteNoSuch.framework/OpenRemoteNoSuch",
                c"main"
            )
            .is_none()
        );
    }
}
