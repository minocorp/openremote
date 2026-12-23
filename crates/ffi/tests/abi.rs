#![allow(clippy::unwrap_used)]

use std::ffi::c_void;
use std::ptr;
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use openremote_app::{Device, Language, Platform, SystemNetwork, WallClock};
use openremote_ffi::{
    OpenRemote, openremote_attach_surface, openremote_detach_surface, openremote_free, openremote_input,
    openremote_new, openremote_resize_surface, openremote_send,
};
use openremote_media::CodecCaps;
use openremote_proto::{Message, ui, wire};
use openremote_store::testing::{DirPaths, MemorySecretStore};
use openremote_testkit::{FakePresenterFactory, tokio_clock};
use tempfile::TempDir;

const WAIT: Duration = Duration::from_secs(10);
const CLOCK_START_US: u64 = 9_000_000_000;
const WALL_CLOCK_US: i64 = 1_797_612_000_000_000;

openremote_ffi::export_platform!(platform);

fn platform() -> Platform {
    static DATA: OnceLock<TempDir> = OnceLock::new();
    let data = DATA.get_or_init(|| tempfile::tempdir().unwrap());
    Platform {
        device: Device {
            name: "Mac mini".to_owned(),
            os: wire::Os::Macos,
            app_version: "1.0.0".to_owned(),
            decode_caps: CodecCaps::default(),
            screen: wire::Screen::default(),
        },
        language: Language::En,
        presenters: Arc::new(FakePresenterFactory::default()),
        audio: None,
        clipboard: None,
        local_api: None,
        network: Arc::new(SystemNetwork),
        clock: tokio_clock(CLOCK_START_US),
        wall_clock: WallClock::new(|| WALL_CLOCK_US),
        paths: Arc::new(DirPaths::new(data.path())),
        secrets: Arc::new(MemorySecretStore::default()),
        biometric: None,
        host: None,
        survey: None,
    }
}

#[derive(Default)]
struct Inbox {
    messages: Mutex<Vec<ui::FromCore>>,
    arrived: Condvar,
}

impl Inbox {
    fn wait_for(&self, wanted: impl Fn(&ui::FromCore) -> bool) -> ui::FromCore {
        let messages = self.messages.lock().unwrap_or_else(PoisonError::into_inner);
        let (messages, _) = self
            .arrived
            .wait_timeout_while(messages, WAIT, |messages| !messages.iter().any(&wanted))
            .unwrap_or_else(PoisonError::into_inner);
        messages.iter().find(|message| wanted(message)).cloned().unwrap()
    }
}

extern "C" fn collect(ctx: *mut c_void, bytes: *const u8, len: usize) {
    let inbox = unsafe { &*ctx.cast::<Inbox>() };
    let message = ui::FromCore::decode(unsafe { std::slice::from_raw_parts(bytes, len) }).unwrap();
    inbox
        .messages
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(message);
    inbox.arrived.notify_all();
}

struct Running {
    inbox: Box<Inbox>,
    core: *mut OpenRemote,
}

impl Running {
    fn start() -> Self {
        let inbox = Box::new(Inbox::default());
        let ctx = ptr::from_ref::<Inbox>(&inbox).cast_mut().cast::<c_void>();
        let core = openremote_new(collect, ctx);
        assert!(!core.is_null());
        Self { inbox, core }
    }

    fn send(&self, intent: &ui::Intent) {
        let bytes = intent.encode_to_vec();
        unsafe { openremote_send(self.core, bytes.as_ptr(), bytes.len()) };
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        unsafe { openremote_free(self.core) };
    }
}

fn is_state(message: &ui::FromCore) -> bool {
    matches!(message.message, Some(ui::from_core::Message::State(_)))
}

#[test]
fn a_new_core_reports_its_first_app_state_through_the_callback() {
    let running = Running::start();

    assert!(is_state(&running.inbox.wait_for(is_state)));
}

#[test]
fn an_intent_crosses_the_boundary_and_its_answer_comes_back() {
    let running = Running::start();
    running.inbox.wait_for(is_state);

    running.send(&ui::Intent {
        intent: Some(ui::intent::Intent::OpenHelp("problem.host_disabled".to_owned())),
    });

    let answer = running
        .inbox
        .wait_for(|message| matches!(message.message, Some(ui::from_core::Message::OpenUrl(_))));
    assert_eq!(
        answer.message,
        Some(ui::from_core::Message::OpenUrl(
            "https://minocorp.io/openremote/help/en/problem/host_disabled".to_owned()
        ))
    );
}

#[test]
fn malformed_bytes_and_null_pointers_are_ignored() {
    let running = Running::start();
    running.inbox.wait_for(is_state);
    let garbage = [0xff_u8, 0xff, 0xff, 0xff];

    unsafe {
        openremote_send(running.core, garbage.as_ptr(), garbage.len());
        openremote_send(running.core, ptr::null(), 16);
        openremote_input(running.core, 7, garbage.as_ptr(), garbage.len());
        openremote_input(running.core, 7, ptr::null(), 16);
        openremote_send(ptr::null_mut(), garbage.as_ptr(), garbage.len());
        openremote_resize_surface(ptr::null_mut(), 7, 800, 600, 2000);
        openremote_detach_surface(ptr::null_mut(), 7);
        openremote_free(ptr::null_mut());
    }

    running.send(&ui::Intent {
        intent: Some(ui::intent::Intent::OpenHelp("problem.host_disabled".to_owned())),
    });
    running
        .inbox
        .wait_for(|message| matches!(message.message, Some(ui::from_core::Message::OpenUrl(_))));
}

#[test]
fn surfaces_for_unknown_sessions_or_a_missing_core_are_refused_with_distinct_codes() {
    let running = Running::start();
    running.inbox.wait_for(is_state);
    let mut layer = 0_u8;
    let surface = ptr::from_mut(&mut layer).cast::<c_void>();

    let unknown = unsafe { openremote_attach_surface(running.core, 42, surface, 800, 600, 2000) };
    let missing = unsafe { openremote_attach_surface(ptr::null_mut(), 42, surface, 800, 600, 2000) };

    assert_ne!(unknown, 0);
    assert_ne!(missing, 0);
    assert_ne!(unknown, missing);
    unsafe {
        openremote_resize_surface(running.core, 42, 1024, 768, 2000);
        openremote_detach_surface(running.core, 42);
    }
}
