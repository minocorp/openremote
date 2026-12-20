use std::ffi::c_void;

use dispatch2::DispatchQueue;
use objc2::MainThreadMarker;
use objc2_core_foundation::{CFArray, CFBoolean, CFDictionary, CFRetained, CFString, CFType};

use crate::{
    cf,
    input::switch::{self, InputSource, SourceSwitcher, SwitchKey},
};

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    static kTISPropertyInputSourceID: &'static CFString;
    static kTISPropertyInputSourceCategory: &'static CFString;
    static kTISCategoryKeyboardInputSource: &'static CFString;
    static kTISPropertyInputSourceIsSelectCapable: &'static CFString;
    static kTISPropertyInputSourceIsASCIICapable: &'static CFString;
    static kTISPropertyInputSourceLanguages: &'static CFString;
    fn TISCreateInputSourceList(properties: &CFDictionary, include_all_installed: u8)
    -> *mut CFArray<CFType>;
    fn TISCopyCurrentKeyboardInputSource() -> *mut CFType;
    fn TISSelectInputSource(source: &CFType) -> i32;
    fn TISGetInputSourceProperty(source: &CFType, key: &CFString) -> *const c_void;
}

struct Enabled {
    handles: Vec<CFRetained<CFType>>,
    sources: Vec<InputSource>,
}

pub(crate) fn switch(switcher: &mut SourceSwitcher, key: SwitchKey) {
    on_main(move || switch_now(switcher, key));
}

fn switch_now(switcher: &mut SourceSwitcher, key: SwitchKey) {
    let enabled = enabled_sources();
    let Some(current) = current_source_id() else {
        return;
    };
    for id in switcher.plan(key, &current, &enabled.sources) {
        let handle = enabled
            .sources
            .iter()
            .position(|source| source.id == id)
            .and_then(|index| enabled.handles.get(index));
        if let Some(handle) = handle {
            let status = unsafe { TISSelectInputSource(handle) };
            if status != 0 {
                tracing::warn!(status, "could not select an input source");
            }
        }
    }
}

fn enabled_sources() -> Enabled {
    let filter = unsafe {
        cf::dictionary(&[
            (kTISPropertyInputSourceCategory, kTISCategoryKeyboardInputSource),
            (kTISPropertyInputSourceIsSelectCapable, cf::boolean(true)),
        ])
    };
    let list = cf::take_created(unsafe { TISCreateInputSourceList(filter.as_opaque(), 0) });
    let (handles, sources) = list
        .map_or_else(Vec::new, |list| list.to_vec())
        .into_iter()
        .filter_map(|handle| describe(&handle).map(|source| (handle, source)))
        .unzip();
    Enabled { handles, sources }
}

fn current_source_id() -> Option<String> {
    let current = cf::take_created(unsafe { TISCopyCurrentKeyboardInputSource() })?;
    string_property(&current, unsafe { kTISPropertyInputSourceID })
}

fn describe(handle: &CFType) -> Option<InputSource> {
    let id = string_property(handle, unsafe { kTISPropertyInputSourceID })?;
    let primary_language = property::<CFArray<CFString>>(handle, unsafe { kTISPropertyInputSourceLanguages })
        .and_then(|languages| languages.get(0))
        .map_or_else(String::new, |language| language.to_string());
    let ascii_capable = property::<CFBoolean>(handle, unsafe { kTISPropertyInputSourceIsASCIICapable })
        .is_some_and(CFBoolean::as_bool);
    Some(InputSource {
        id,
        cjkv: switch::is_cjkv(&primary_language),
        ascii_capable,
    })
}

fn string_property(handle: &CFType, key: &CFString) -> Option<String> {
    property::<CFString>(handle, key).map(ToString::to_string)
}

fn property<'a, T>(handle: &'a CFType, key: &CFString) -> Option<&'a T> {
    let value = unsafe { TISGetInputSourceProperty(handle, key) };
    unsafe { value.cast::<T>().as_ref() }
}

fn on_main<F: FnOnce() + Send>(work: F) {
    if MainThreadMarker::new().is_some() {
        work();
    } else {
        DispatchQueue::main().exec_sync(work);
    }
}
