use std::io::Write;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use openremote_media::{
    CallError, ClipboardBackend, ClipboardData, ClipboardFormat, ClipboardProvider, ClipboardSink,
    DisplayBackend, DisplayInfo, DisplayMode, HostInput, InputBackend, MouseButton, PointerAt, ScrollPhase,
    ScrollUnit, Size,
};

use super::clipboard::WlrootsClipboard;
use super::compositor::Compositor;
use super::input::WlrootsInput;
use super::outputs::{WaylandOutputs, WlrootsDisplays};
use crate::display_id::display_id;

const WAIT: Duration = Duration::from_secs(10);

fn until<T>(mut probe: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + WAIT;
    loop {
        if let Some(found) = probe() {
            return found;
        }
        assert!(Instant::now() < deadline, "the compositor did not react in time");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn mode(w: u32, h: u32) -> DisplayMode {
    DisplayMode {
        pixel_size: Size::new(w, h),
        scale_milli: 1000,
        refresh_millihz: 60_000,
    }
}

struct Spawned(Child);

impl Drop for Spawned {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Formats(Mutex<Sender<Vec<ClipboardFormat>>>);

impl ClipboardSink for Formats {
    fn changed(&self, formats: Vec<ClipboardFormat>) {
        let _ = self.0.lock().map(|sender| sender.send(formats));
    }
}

struct Counting(Arc<Mutex<u32>>);

impl ClipboardProvider for Counting {
    fn provide(&self, format: ClipboardFormat) -> Result<ClipboardData, CallError> {
        assert_eq!(format, ClipboardFormat::Text);
        *self.0.lock().expect("the counter is not poisoned") += 1;
        Ok(ClipboardData::Text("promised text".to_owned()))
    }
}

fn watched(clipboard: &mut WlrootsClipboard) -> Receiver<Vec<ClipboardFormat>> {
    let (sender, receiver) = mpsc::channel();
    clipboard
        .watch(Box::new(Formats(Mutex::new(sender))))
        .expect("watching must start");
    receiver
}

fn copy_with_wl_copy(text: &str) {
    let mut child = Command::new("wl-copy")
        .stdin(Stdio::piped())
        .spawn()
        .expect("wl-copy must be installed");
    child
        .stdin
        .take()
        .expect("stdin is piped")
        .write_all(text.as_bytes())
        .expect("wl-copy accepts text");
    child.wait().expect("wl-copy finishes after forking");
}

fn paste_with_wl_paste() -> String {
    let output = Command::new("wl-paste")
        .arg("--no-newline")
        .output()
        .expect("wl-paste must be installed");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn first_display() -> DisplayInfo {
    let outputs = WaylandOutputs::open().expect("a compositor is running");
    until(|| outputs.current().into_iter().next())
}

#[test]
#[ignore = "needs a wlroots compositor (headless sway)"]
fn the_output_listing_names_every_output_with_its_connector_id() {
    let first = first_display();
    assert_eq!(first.id, display_id(&first.name));
    assert!(first.pixel_size.w > 0 && first.logical_size.h > 0);
    assert!(first.is_primary);
}

#[test]
#[ignore = "needs a wlroots compositor (headless sway)"]
fn a_mode_change_by_the_compositor_reaches_the_watcher_and_restore_undoes_it() {
    let mut displays = WlrootsDisplays::open().expect("a compositor is running");
    let original = until(|| displays.displays().into_iter().next());
    let (sender, receiver) = mpsc::channel();
    displays.watch(Box::new(Changes(Mutex::new(sender))));
    let before = displays.snapshot();
    assert!(!before.0.is_empty());
    let compositor = Compositor::from_env().expect("sway is running");
    compositor
        .set_mode(&original.name, mode(1024, 768))
        .expect("sway accepts the mode");
    let changed = receiver.recv_timeout(WAIT).expect("the watcher is told");
    assert!(
        changed
            .iter()
            .any(|display| display.pixel_size == Size::new(1024, 768))
    );
    displays.restore(&before).expect("the layout is restored");
    until(|| {
        displays
            .displays()
            .iter()
            .any(|display| display.pixel_size == original.pixel_size)
            .then_some(())
    });
}

struct Changes(Mutex<Sender<Vec<DisplayInfo>>>);

impl openremote_media::DisplaySink for Changes {
    fn changed(&self, displays: Vec<DisplayInfo>) {
        let _ = self.0.lock().map(|sender| sender.send(displays));
    }
}

#[test]
#[ignore = "needs a wlroots compositor (headless sway)"]
fn setting_the_current_mode_succeeds() {
    let mut displays = WlrootsDisplays::open().expect("a compositor is running");
    let current = until(|| displays.displays().into_iter().next());
    let same = DisplayMode {
        pixel_size: current.pixel_size,
        scale_milli: current.scale_milli,
        refresh_millihz: current.refresh_millihz,
    };
    assert_eq!(displays.set_mode(current.id, same), Ok(()));
    assert_eq!(displays.set_mode(1, same), Err(CallError::NotFound));
}

#[test]
#[ignore = "needs a wlroots compositor (headless sway)"]
fn a_virtual_display_is_created_resized_and_destroyed_through_sway() {
    let mut displays = WlrootsDisplays::open().expect("a compositor is running");
    let id = displays
        .create_virtual(mode(1600, 900))
        .expect("sway creates the output");
    let created = displays
        .displays()
        .into_iter()
        .find(|display| display.id == id)
        .expect("the output is listed");
    assert!(created.is_virtual);
    assert_eq!(created.pixel_size, Size::new(1600, 900));
    displays
        .resize_virtual(id, mode(800, 600))
        .expect("sway resizes the output");
    assert!(
        displays
            .displays()
            .iter()
            .any(|display| display.id == id && display.pixel_size == Size::new(800, 600))
    );
    displays.destroy_virtual(id);
    until(|| {
        displays
            .displays()
            .iter()
            .all(|display| display.id != id)
            .then_some(())
    });
}

fn wev_events(spawned: &mut Spawned) -> Receiver<String> {
    use std::io::{BufRead, BufReader};
    let stdout = spawned.0.stdout.take().expect("stdout is piped");
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if sender.send(line).is_err() {
                return;
            }
        }
    });
    receiver
}

fn wait_for_line(events: &Receiver<String>, needle: &str) -> String {
    let deadline = Instant::now() + WAIT;
    let mut seen = Vec::new();
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match events.recv_timeout(remaining) {
            Ok(line) if line.contains(needle) => return line,
            Ok(line) => seen.push(line),
            Err(error) => panic!("no wev line contained {needle:?} ({error}); saw {seen:#?}"),
        }
    }
}

#[test]
#[ignore = "needs a wlroots compositor (headless sway) and wev"]
fn virtual_input_reaches_a_focused_wayland_client() {
    let displays = WlrootsDisplays::open().expect("a compositor is running");
    let display = until(|| displays.displays().into_iter().next());
    let mut input = WlrootsInput::open(displays.shared()).expect("virtual input is offered");
    let mut wev = Spawned(
        Command::new("stdbuf")
            .args(["-oL", "wev"])
            .stdout(Stdio::piped())
            .spawn()
            .expect("wev must be installed"),
    );
    let events = wev_events(&mut wev);
    wait_for_line(&events, "xdg_surface] configure");
    wait_for_line(&events, "wl_keyboard] enter");
    let at = PointerAt {
        display: display.id,
        x: 32768,
        y: 32768,
    };
    let corner = PointerAt { x: 0, y: 0, ..at };
    input
        .inject(&HostInput::PointerMove(corner))
        .expect("the pointer moves");
    input
        .inject(&HostInput::PointerMove(at))
        .expect("the pointer moves");
    wait_for_line(&events, "x, y: 640.000000, 360.000000");
    input
        .inject(&HostInput::Button {
            button: MouseButton::Left,
            down: true,
            at,
        })
        .expect("the button goes down");
    wait_for_line(&events, "wl_pointer] button: serial");
    input.release_all();
    input
        .inject(&HostInput::Scroll {
            dx: 0,
            dy: 2,
            unit: ScrollUnit::Line,
            phase: ScrollPhase::None,
            at,
        })
        .expect("the wheel turns");
    wait_for_line(&events, "wl_pointer] axis");
    input
        .inject(&HostInput::Key {
            usage: openremote_media::keymap::key(0x04),
            down: true,
        })
        .expect("the key goes down");
    wait_for_line(&events, "utf8: 'a'");
    input
        .inject(&HostInput::Key {
            usage: openremote_media::keymap::key(0x04),
            down: false,
        })
        .expect("the key goes up");
    input.type_text("é한😀").expect("text is typed");
    wait_for_line(&events, "utf8: '한'");
    wait_for_line(&events, "utf8: '😀'");
    input
        .inject(&HostInput::Key {
            usage: openremote_media::keymap::key(0x05),
            down: true,
        })
        .expect("the key goes down");
    wait_for_line(&events, "utf8: 'b'");
    input.release_all();
}

#[test]
#[ignore = "needs a wlroots compositor (headless sway)"]
fn input_to_an_unknown_display_is_not_found() {
    let displays = WlrootsDisplays::open().expect("a compositor is running");
    until(|| displays.displays().into_iter().next());
    let mut input = WlrootsInput::open(displays.shared()).expect("virtual input is offered");
    let at = PointerAt {
        display: 1,
        x: 0,
        y: 0,
    };
    assert_eq!(
        input.inject(&HostInput::PointerMove(at)),
        Err(CallError::NotFound)
    );
    assert_eq!(input.secure_attention(), Err(CallError::Unsupported));
}

#[test]
#[ignore = "needs a wlroots compositor (headless sway) and wl-clipboard"]
fn a_copy_by_another_client_is_announced_and_can_be_read() {
    let mut clipboard = WlrootsClipboard::open().expect("data control is offered");
    let changes = watched(&mut clipboard);
    copy_with_wl_copy("hello from alice");
    let formats = changes.recv_timeout(WAIT).expect("the copy is announced");
    assert!(formats.contains(&ClipboardFormat::Text));
    assert_eq!(
        clipboard.read(ClipboardFormat::Text),
        Ok(ClipboardData::Text("hello from alice".to_owned()))
    );
    assert_eq!(clipboard.read(ClipboardFormat::Png), Err(CallError::NotFound));
}

#[test]
#[ignore = "needs a wlroots compositor (headless sway) and wl-clipboard"]
fn a_promise_is_rendered_only_when_another_client_pastes_and_is_not_announced_back() {
    let mut clipboard = WlrootsClipboard::open().expect("data control is offered");
    let changes = watched(&mut clipboard);
    let rendered = Arc::new(Mutex::new(0u32));
    clipboard
        .promise(
            &[ClipboardFormat::Text],
            Box::new(Counting(Arc::clone(&rendered))),
        )
        .expect("the promise is published");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(*rendered.lock().expect("the counter is not poisoned"), 0);
    assert!(changes.try_recv().is_err());
    assert_eq!(paste_with_wl_paste(), "promised text");
    assert_eq!(*rendered.lock().expect("the counter is not poisoned"), 1);
}

#[test]
#[ignore = "needs a wlroots compositor (headless sway) and wl-clipboard"]
fn written_items_can_be_pasted_by_another_client() {
    let mut clipboard = WlrootsClipboard::open().expect("data control is offered");
    clipboard
        .write(&[ClipboardData::Text("written text".to_owned())])
        .expect("the items are published");
    assert_eq!(paste_with_wl_paste(), "written text");
}
