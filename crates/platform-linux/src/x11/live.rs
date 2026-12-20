use std::{
    io::Write,
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use openremote_media::{
    Bytes, CallError, ClipboardData, ClipboardFormat, ClipboardProvider, ClipboardSink, DisplayInfo,
    DisplayMode, DisplaySink, HostInput, MouseButton, PointerAt, Rect, ScrollPhase, ScrollUnit, Size,
};
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        xproto::{ConnectionExt as _, CreateWindowAux, EventMask, InputFocus, WindowClass},
    },
};

use super::{
    X11Backends,
    connection::{Session, Window},
    open,
};
use crate::{
    capture::{CaptureEvent, CaptureEvents, Captured},
    display_id::display_id,
    frame::{Pixels, XRGB8888},
    keys,
};

struct Counting(Arc<AtomicUsize>);
impl ClipboardProvider for Counting {
    fn provide(&self, format: ClipboardFormat) -> Result<ClipboardData, CallError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        match format {
            ClipboardFormat::Text => Ok(ClipboardData::Text("lazy".to_owned())),
            ClipboardFormat::Png => Ok(ClipboardData::Png(Bytes::from_static(b"\x89PNG-bytes"))),
            _ => Err(CallError::NotFound),
        }
    }
}

struct Nothing;
impl ClipboardProvider for Nothing {
    fn provide(&self, _: ClipboardFormat) -> Result<ClipboardData, CallError> {
        Err(CallError::NotFound)
    }
}

const PATIENCE: Duration = Duration::from_secs(5);
const QUIET: Duration = Duration::from_millis(400);

fn backends() -> X11Backends {
    open().expect("an X11 server is running")
}

fn first_display(backends: &X11Backends) -> DisplayInfo {
    backends.displays.displays().remove(0)
}

fn at(display: &DisplayInfo, x: u16, y: u16) -> PointerAt {
    PointerAt {
        display: display.id,
        x,
        y,
    }
}

fn client(events: EventMask) -> Session {
    Session::open(events).expect("a second X connection")
}

fn paint(session: &Session, x: i16, y: i16, size: u16, color: u32, events: EventMask) -> Window {
    let window = session.conn.generate_id().unwrap();
    session
        .conn
        .create_window(
            0,
            window,
            session.root,
            x,
            y,
            size,
            size,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &CreateWindowAux::new()
                .background_pixel(color)
                .override_redirect(1)
                .event_mask(events),
        )
        .unwrap();
    session.conn.map_window(window).unwrap();
    session.conn.flush().unwrap();
    window
}

fn sync(session: &Session) {
    session.conn.get_input_focus().unwrap().reply().unwrap();
}

fn eventually(mut holds: impl FnMut() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !holds() {
        assert!(Instant::now() < deadline, "the expected state never came");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn wait_for<T>(session: &Session, mut pick: impl FnMut(Event) -> Option<T>) -> T {
    let deadline = Instant::now() + PATIENCE;
    while Instant::now() < deadline {
        match session.conn.poll_for_event().unwrap() {
            Some(event) => {
                if let Some(found) = pick(event) {
                    return found;
                }
            }
            None => std::thread::sleep(Duration::from_millis(5)),
        }
    }
    panic!("the expected X event never came");
}

fn capture_events() -> (CaptureEvents, mpsc::Receiver<CaptureEvent>) {
    let (sender, receiver) = mpsc::channel();
    let events: CaptureEvents = Arc::new(move |event| {
        let _ = sender.send(event);
    });
    (events, receiver)
}

fn next_frame(receiver: &mpsc::Receiver<CaptureEvent>) -> Captured {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match receiver.recv_timeout(left).expect("a frame arrives in time") {
            CaptureEvent::Frame(frame) => return frame,
            CaptureEvent::Stopped => panic!("the capture stopped"),
            CaptureEvent::CursorShape(_) | CaptureEvent::CursorMoved { .. } => {}
        }
    }
}

fn pixel(frame: &Captured, x: usize, y: usize) -> [u8; 3] {
    let Pixels::Memory(memory) = frame.pixels.as_ref() else {
        panic!("X11 frames are in memory");
    };
    let offset = y * memory.stride as usize + x * 4;
    [
        memory.data[offset],
        memory.data[offset + 1],
        memory.data[offset + 2],
    ]
}

fn no_frame_for(receiver: &mpsc::Receiver<CaptureEvent>, duration: Duration) {
    let deadline = Instant::now() + duration;
    while let Ok(event) = receiver.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        assert!(
            !matches!(event, CaptureEvent::Frame(_)),
            "an undamaged screen was captured again"
        );
    }
}

#[test]
#[ignore = "needs an X11 server (run under xvfb-run)"]
fn the_first_frame_comes_without_damage_and_later_frames_only_after_changes() {
    let mut backends = backends();
    let display = first_display(&backends);
    let (events, receiver) = capture_events();
    let _capture = backends.capture.start(display.id, 60, events).unwrap();

    let first = next_frame(&receiver);
    let Pixels::Memory(memory) = first.pixels.as_ref() else {
        panic!("X11 frames are in memory");
    };
    assert_eq!(memory.size, display.pixel_size);
    assert_eq!(memory.fourcc, XRGB8888);
    assert_eq!(memory.data.len(), memory.stride as usize * memory.size.h as usize);
    assert_eq!(
        first.dirty,
        [Rect::new(0, 0, display.pixel_size.w, display.pixel_size.h)]
    );

    no_frame_for(&receiver, QUIET);

    let painter = client(EventMask::NO_EVENT);
    paint(&painter, 100, 50, 80, 0x00ff_0000, EventMask::NO_EVENT);
    let changed = next_frame(&receiver);
    assert!(
        changed
            .dirty
            .iter()
            .all(|rect| rect.right() <= display.pixel_size.w)
    );
    assert!(
        changed
            .dirty
            .iter()
            .any(|rect| rect.intersect(Rect::new(100, 50, 80, 80)).is_some())
    );
    assert_eq!(pixel(&changed, 140, 90), [0x00, 0x00, 0xff]);
}

#[test]
#[ignore = "needs an X11 server (run under xvfb-run)"]
fn capture_reports_the_cursor_shape_and_where_the_pointer_is() {
    let mut backends = backends();
    let display = first_display(&backends);
    let (events, receiver) = capture_events();
    let _capture = backends.capture.start(display.id, 60, events).unwrap();
    backends
        .input
        .inject(&HostInput::PointerMove(at(&display, 0, 0)))
        .unwrap();
    let mut shape = None;
    let mut positions = Vec::new();
    let deadline = Instant::now() + PATIENCE;
    while Instant::now() < deadline && (shape.is_none() || !positions.contains(&(0, 0, true))) {
        match receiver.recv_timeout(Duration::from_millis(50)) {
            Ok(CaptureEvent::CursorShape(found)) => shape = Some(found),
            Ok(CaptureEvent::CursorMoved { x, y, visible }) => positions.push((x, y, visible)),
            _ => {}
        }
    }
    assert_eq!(&shape.expect("a cursor shape").png[1..4], b"PNG");
    assert!(positions.contains(&(0, 0, true)), "{positions:?}");
    backends
        .input
        .inject(&HostInput::PointerMove(at(&display, 65535, 65535)))
        .unwrap();
    let far = (
        i32::try_from(display.pixel_size.w).unwrap() - 1,
        i32::try_from(display.pixel_size.h).unwrap() - 1,
        true,
    );
    let deadline = Instant::now() + PATIENCE;
    let mut last = None;
    while Instant::now() < deadline && last != Some(far) {
        if let Ok(CaptureEvent::CursorMoved { x, y, visible }) =
            receiver.recv_timeout(Duration::from_millis(50))
        {
            last = Some((x, y, visible));
        }
    }
    assert_eq!(last, Some(far));
}

#[test]
#[ignore = "needs an X11 server (run under xvfb-run)"]
fn stopping_the_capture_ends_its_thread_and_a_new_one_can_start() {
    let mut backends = backends();
    let display = first_display(&backends);
    for _ in 0..2 {
        let (events, receiver) = capture_events();
        let mut capture = backends.capture.start(display.id, 5, events).unwrap();
        capture.set_fps(120);
        next_frame(&receiver);
        drop(capture);
    }
    assert!(backends.capture.start(1, 30, capture_events().0).is_err());
    assert_eq!(
        backends.capture.screen(display.id).unwrap().size,
        display.pixel_size
    );
    assert_eq!(backends.capture.screen(1), None);
}

#[test]
#[ignore = "needs an X11 server that is killed while this test waits (start Xvfb by hand, run the test, then kill it)"]
fn the_capture_reports_stopped_when_the_server_goes_away() {
    let mut backends = backends();
    let display = first_display(&backends);
    let (events, receiver) = capture_events();
    let _capture = backends.capture.start(display.id, 30, events).unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if let CaptureEvent::Stopped = receiver
            .recv_timeout(left)
            .expect("the capture noticed the dead server")
        {
            break;
        }
    }
}

#[test]
#[ignore = "needs an X11 server (run under xvfb-run)"]
fn the_pointer_and_buttons_follow_injected_input() {
    let mut backends = backends();
    let display = first_display(&backends);
    let observer = client(EventMask::NO_EVENT);
    let button_one = u16::from(x11rb::protocol::xproto::KeyButMask::BUTTON1);
    let pointer_is = |x: i16, y: i16, button_down: bool| {
        eventually(|| {
            let pointer = observer
                .conn
                .query_pointer(observer.root)
                .unwrap()
                .reply()
                .unwrap();
            (pointer.root_x, pointer.root_y) == (x, y)
                && (u16::from(pointer.mask) & button_one != 0) == button_down
        });
    };
    backends
        .input
        .inject(&HostInput::PointerMove(at(&display, 0, 0)))
        .unwrap();
    pointer_is(0, 0, false);
    backends
        .input
        .inject(&HostInput::PointerMove(at(&display, 65535, 65535)))
        .unwrap();
    pointer_is(
        i16::try_from(display.pixel_size.w).unwrap() - 1,
        i16::try_from(display.pixel_size.h).unwrap() - 1,
        false,
    );
    backends
        .input
        .inject(&HostInput::Button {
            button: MouseButton::Left,
            down: true,
            at: at(&display, 0, 0),
        })
        .unwrap();
    pointer_is(0, 0, true);
    backends.input.release_all();
    pointer_is(0, 0, false);
}

#[test]
#[ignore = "needs an X11 server (run under xvfb-run)"]
fn keys_are_pressed_with_evdev_plus_eight_and_released_by_release_all() {
    let mut backends = backends();
    let observer = client(EventMask::NO_EVENT);
    let usage = openremote_media::keymap::key(0x04);
    let keycode = keys::xkb_keycode(usage).unwrap() as usize;
    assert_eq!(keycode, 38);
    let key_is = |down: bool| {
        eventually(|| {
            let keymap = observer.conn.query_keymap().unwrap().reply().unwrap();
            (keymap.keys[keycode / 8] & (1 << (keycode % 8)) != 0) == down
        });
    };
    key_is(false);
    backends
        .input
        .inject(&HostInput::Key { usage, down: true })
        .unwrap();
    key_is(true);
    backends.input.release_all();
    key_is(false);
}

#[test]
#[ignore = "needs an X11 server (run under xvfb-run)"]
fn wheel_events_scroll_the_window_under_the_pointer_in_the_right_direction() {
    let mut backends = backends();
    let display = first_display(&backends);
    let observer = client(EventMask::NO_EVENT);
    paint(&observer, 0, 0, 200, 0, EventMask::BUTTON_PRESS);
    sync(&observer);
    let scroll = |dx, dy, unit| HostInput::Scroll {
        dx,
        dy,
        unit,
        phase: ScrollPhase::None,
        at: at(&display, 0, 0),
    };
    backends.input.inject(&scroll(0, 2, ScrollUnit::Line)).unwrap();
    backends.input.inject(&scroll(-1, 0, ScrollUnit::Line)).unwrap();
    backends.input.inject(&scroll(0, -15, ScrollUnit::Pixel)).unwrap();
    backends.input.inject(&scroll(0, 7, ScrollUnit::Pixel)).unwrap();
    backends.input.inject(&scroll(0, 8, ScrollUnit::Pixel)).unwrap();
    let mut buttons = Vec::new();
    while buttons.len() < 5 {
        buttons.push(wait_for(&observer, |event| match event {
            Event::ButtonPress(press) => Some(press.detail),
            _ => None,
        }));
    }
    assert_eq!(buttons, [4, 4, 7, 5, 4]);
}

#[test]
#[ignore = "needs an X11 server (run under xvfb-run)"]
fn typed_text_uses_spare_keycodes_and_leaves_the_keyboard_mapping_as_it_was() {
    let mut backends = backends();
    let observer = client(EventMask::NO_EVENT);
    let window = paint(
        &observer,
        0,
        0,
        50,
        0,
        EventMask::KEY_PRESS | EventMask::KEY_RELEASE,
    );
    observer
        .conn
        .set_input_focus(InputFocus::POINTER_ROOT, window, x11rb::CURRENT_TIME)
        .unwrap();
    sync(&observer);
    let setup = observer.conn.setup();
    let (first, count) = (setup.min_keycode, setup.max_keycode - setup.min_keycode + 1);
    let before = observer
        .conn
        .get_keyboard_mapping(first, count)
        .unwrap()
        .reply()
        .unwrap();
    let mut keysyms = Vec::new();
    std::thread::scope(|scope| {
        let typing = scope.spawn(|| backends.input.type_text("a\u{e9}\u{d55c}\u{1f600}a\n").unwrap());
        while keysyms.len() < 6 {
            keysyms.push(wait_for(&observer, |event| match event {
                Event::KeyPress(press) => {
                    let mapping = observer
                        .conn
                        .get_keyboard_mapping(press.detail, 1)
                        .unwrap()
                        .reply()
                        .unwrap();
                    Some(mapping.keysyms[0])
                }
                _ => None,
            }));
        }
        typing.join().unwrap();
    });
    assert_eq!(keysyms, [0x61, 0xe9, 0x0100_d55c, 0x0101_f600, 0x61, 0xff0d]);
    let after = observer
        .conn
        .get_keyboard_mapping(first, count)
        .unwrap()
        .reply()
        .unwrap();
    assert_eq!(after.keysyms, before.keysyms);
}

#[test]
#[ignore = "needs an X11 server (run under xvfb-run)"]
fn the_screen_is_listed_as_one_real_display_with_a_stable_id() {
    let backends = backends();
    let displays = backends.displays.displays();
    assert_eq!(displays.len(), 1);
    let display = &displays[0];
    assert_eq!(display.id, display_id(&display.name));
    assert!(display.is_primary && !display.is_virtual);
    assert_eq!(display.scale_milli, 1000);
    assert_eq!(display.logical_size, display.pixel_size);
    assert_eq!((display.origin.x, display.origin.y), (0, 0));
}

#[test]
#[ignore = "needs an X11 server (run under xvfb-run)"]
fn virtual_displays_are_not_available_on_x11() {
    let mut backends = backends();
    let mode = DisplayMode {
        pixel_size: Size::new(800, 600),
        scale_milli: 1000,
        refresh_millihz: 60_000,
    };
    assert_eq!(
        backends.displays.create_virtual(mode),
        Err(CallError::Unsupported)
    );
    assert_eq!(
        backends.displays.resize_virtual(1, mode),
        Err(CallError::Unsupported)
    );
    backends.displays.destroy_virtual(1);
    assert_eq!(backends.displays.set_mode(1, mode), Err(CallError::NotFound));
}

struct DisplaySignals(Mutex<mpsc::Sender<Vec<DisplayInfo>>>);

impl DisplaySink for DisplaySignals {
    fn changed(&self, displays: Vec<DisplayInfo>) {
        let _ = self.0.lock().unwrap().send(displays);
    }
}

#[test]
#[ignore = "needs an X11 server with several RandR modes (Xorg with the dummy driver, DISPLAY=:77)"]
fn a_mode_change_is_reported_and_the_snapshot_brings_the_old_mode_back() {
    let mut backends = backends();
    let original = first_display(&backends);
    let (sender, receiver) = mpsc::channel();
    backends
        .displays
        .watch(Box::new(DisplaySignals(Mutex::new(sender))));
    let snapshot = backends.displays.snapshot();
    assert!(!snapshot.0.is_empty());

    let smaller = DisplayMode {
        pixel_size: Size::new(1024, 768),
        scale_milli: 1000,
        refresh_millihz: 60_000,
    };
    backends.displays.set_mode(original.id, smaller).unwrap();
    let changed = receiver.recv_timeout(PATIENCE).expect("a change is reported");
    assert_eq!(changed[0].pixel_size, Size::new(1024, 768));
    assert_eq!(first_display(&backends).pixel_size, Size::new(1024, 768));
    assert!(first_display(&backends).refresh_millihz.abs_diff(60_000) < 500);

    backends.displays.restore(&snapshot).unwrap();
    let restored = receiver.recv_timeout(PATIENCE).expect("the restore is reported");
    assert_eq!(restored[0].pixel_size, original.pixel_size);
    assert_eq!(first_display(&backends), original);
}

struct FormatSignals(Mutex<mpsc::Sender<Vec<ClipboardFormat>>>);

impl ClipboardSink for FormatSignals {
    fn changed(&self, formats: Vec<ClipboardFormat>) {
        let _ = self.0.lock().unwrap().send(formats);
    }
}

fn xclip_out(target: &str) -> Vec<u8> {
    let output = Command::new("xclip")
        .args(["-selection", "clipboard", "-o", "-t", target])
        .output()
        .expect("xclip is installed");
    output.stdout
}

fn xclip_in(target: &str, data: &[u8]) {
    let mut child = Command::new("xclip")
        .args(["-selection", "clipboard", "-i", "-t", target])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("xclip is installed");
    child.stdin.take().unwrap().write_all(data).unwrap();
    child.wait().unwrap();
}

#[test]
#[ignore = "needs an X11 server and xclip (run under xvfb-run)"]
fn written_text_and_html_and_files_can_be_pasted_by_other_clients() {
    let mut backends = backends();
    backends
        .clipboard
        .write(&[
            ClipboardData::Text("hello \u{d55c}\u{ae00}".to_owned()),
            ClipboardData::Html("<b>hi</b>".to_owned()),
            ClipboardData::Files(vec!["/tmp/a b.txt".into()]),
        ])
        .unwrap();
    assert_eq!(xclip_out("UTF8_STRING"), "hello \u{d55c}\u{ae00}".as_bytes());
    assert_eq!(
        xclip_out("text/plain;charset=utf-8"),
        "hello \u{d55c}\u{ae00}".as_bytes()
    );
    assert_eq!(xclip_out("text/html"), b"<b>hi</b>");
    assert_eq!(xclip_out("text/uri-list"), b"file:///tmp/a%20b.txt\r\n");
    let targets = String::from_utf8(xclip_out("TARGETS")).unwrap();
    for wanted in ["TARGETS", "UTF8_STRING", "STRING", "text/html", "text/uri-list"] {
        assert!(targets.lines().any(|line| line == wanted), "{targets}");
    }
    assert!(!targets.contains("image/png"));
}

#[test]
#[ignore = "needs an X11 server and xclip (run under xvfb-run)"]
fn promised_data_is_only_provided_when_a_client_pastes() {
    let calls = Arc::new(AtomicUsize::new(0));
    let mut backends = backends();
    backends
        .clipboard
        .promise(
            &[ClipboardFormat::Text, ClipboardFormat::Png],
            Box::new(Counting(Arc::clone(&calls))),
        )
        .unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    let targets = String::from_utf8(xclip_out("TARGETS")).unwrap();
    assert!(targets.contains("image/png") && targets.contains("UTF8_STRING"));
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert_eq!(xclip_out("UTF8_STRING"), b"lazy");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(xclip_out("image/png"), b"\x89PNG-bytes");
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(xclip_out("text/html"), b"");
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[test]
#[ignore = "needs an X11 server and xclip (run under xvfb-run)"]
fn big_clipboard_contents_travel_in_chunks_in_both_directions() {
    let mut backends = backends();
    let big: String = (0..400_000)
        .map(|index| char::from(b'a' + u8::try_from(index % 26).unwrap()))
        .chain("\u{d55c}".chars())
        .collect();
    let image: Vec<u8> = (0..9_000_000u32)
        .map(|index| u8::try_from(index % 251).unwrap())
        .collect();
    backends
        .clipboard
        .write(&[
            ClipboardData::Text(big.clone()),
            ClipboardData::Png(Bytes::from(image.clone())),
        ])
        .unwrap();
    assert_eq!(xclip_out("UTF8_STRING"), big.as_bytes());
    assert_eq!(xclip_out("image/png"), image);

    xclip_in("image/png", &image);
    assert_eq!(
        backends.clipboard.read(ClipboardFormat::Png).unwrap(),
        ClipboardData::Png(Bytes::from(image))
    );
    xclip_in("UTF8_STRING", big.as_bytes());
    assert_eq!(
        backends.clipboard.read(ClipboardFormat::Text).unwrap(),
        ClipboardData::Text(big)
    );
}

#[test]
#[ignore = "needs an X11 server and xclip (run under xvfb-run)"]
fn reading_gets_what_another_client_owns_and_fails_for_what_it_does_not_offer() {
    let mut backends = backends();
    xclip_in("text/html", b"<p>owned elsewhere</p>");
    assert_eq!(
        backends.clipboard.read(ClipboardFormat::Html).unwrap(),
        ClipboardData::Html("<p>owned elsewhere</p>".to_owned())
    );
    assert_eq!(
        backends.clipboard.read(ClipboardFormat::Png),
        Err(CallError::NotFound)
    );
    xclip_in(
        "text/uri-list",
        b"file:///srv/one.txt\nfile:///srv/two%20words.txt\n",
    );
    assert_eq!(
        backends.clipboard.read(ClipboardFormat::Files).unwrap(),
        ClipboardData::Files(vec!["/srv/one.txt".into(), "/srv/two words.txt".into()])
    );
}

#[test]
#[ignore = "needs an X11 server and xclip (run under xvfb-run)"]
fn watching_reports_other_clients_but_not_ourselves_and_unwatch_silences_it() {
    let mut backends = backends();
    let (sender, receiver) = mpsc::channel();
    backends
        .clipboard
        .watch(Box::new(FormatSignals(Mutex::new(sender))))
        .unwrap();
    std::thread::sleep(Duration::from_millis(100));

    xclip_in("text/html", b"<i>x</i>");
    assert_eq!(receiver.recv_timeout(PATIENCE).unwrap(), [ClipboardFormat::Html]);

    backends
        .clipboard
        .write(&[ClipboardData::Text("ours".to_owned())])
        .unwrap();
    assert!(
        receiver.recv_timeout(QUIET).is_err(),
        "our own write was reported"
    );

    xclip_in("UTF8_STRING", b"theirs");
    assert_eq!(receiver.recv_timeout(PATIENCE).unwrap(), [ClipboardFormat::Text]);

    backends.clipboard.unwatch();
    xclip_in("image/png", b"png");
    assert!(
        receiver.recv_timeout(QUIET).is_err(),
        "unwatch did not stop the notifications"
    );
}

#[test]
#[ignore = "needs an X11 server and xclip (run under xvfb-run)"]
fn a_clipboard_that_cannot_be_offered_is_refused() {
    let mut backends = backends();
    assert!(backends.clipboard.write(&[]).is_err());
    assert!(backends.clipboard.promise(&[], Box::new(Nothing)).is_err());
    backends
        .clipboard
        .promise(&[ClipboardFormat::Text], Box::new(Nothing))
        .unwrap();
    assert_eq!(xclip_out("UTF8_STRING"), b"");
}
