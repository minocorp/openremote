use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

use openremote_media::{Point, PointerAt, Size};
use reis::PendingRequestResult;
use reis::eis;
use reis::handshake::EisHandshaker;
use reis::request::{DeviceCapability, EisRequest, EisRequestConverter};
use rustix::event::{PollFd, PollFlags, poll};
use rustix::fs::{MemfdFlags, memfd_create};

use super::*;
use crate::scroll::V120_PER_LINE;

const KEYMAP: &str = r#"xkb_keymap {
  xkb_keycodes "test" { minimum = 8; maximum = 255; <AC01> = 38; <LFSH> = 50; };
  xkb_types "test" {
    virtual_modifiers NumLock;
    type "ONE_LEVEL" { modifiers = none; map[none] = Level1; };
    type "TWO_LEVEL" { modifiers = Shift; map[Shift] = Level2; };
  };
  xkb_compat "test" { interpret Shift_L { action = SetMods(modifiers = Shift); }; };
  xkb_symbols "test" {
    key <AC01> { type = "TWO_LEVEL", [ a, A ] };
    key <LFSH> { type = "ONE_LEVEL", [ Shift_L ] };
    modifier_map Shift { <LFSH> };
  };
};
"#;

const KEY_A: u32 = 30;
const KEY_LEFT_SHIFT: u32 = 42;
const PATIENCE: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Copy, PartialEq)]
enum Seen {
    Emulating,
    Motion(f32, f32),
    Button(u32, bool),
    Smooth(f32, f32),
    Discrete(i32, i32),
    Stop(bool, bool),
    Key(u32, bool),
}

fn keymap_file() -> (OwnedFd, u32) {
    let fd = memfd_create("openremote-test-keymap", MemfdFlags::CLOEXEC).unwrap();
    let mut bytes = KEYMAP.as_bytes().to_vec();
    bytes.push(0);
    rustix::io::write(&fd, &bytes).unwrap();
    (fd, u32::try_from(bytes.len()).unwrap())
}

fn serve(socket: UnixStream, region: (u32, u32, u32, u32), mapping_id: &'static str) -> Receiver<Seen> {
    let (seen, receiver) = mpsc::channel();
    thread::spawn(move || {
        let context = eis::Context::new(socket).unwrap();
        let mut handshaker = EisHandshaker::new(&context, 0);
        let response = 'handshake: loop {
            assert!(wait_for_requests(&context));
            while let Some(PendingRequestResult::Request(request)) = context.pending_request() {
                if let Some(response) = handshaker.handle_request(request).unwrap() {
                    break 'handshake response;
                }
            }
        };
        let mut converter = EisRequestConverter::new(&context, response, 0);
        let connection = converter.handle().clone();
        let _seat = connection.add_seat(
            Some("seat0"),
            DeviceCapability::PointerAbsolute
                | DeviceCapability::Button
                | DeviceCapability::Scroll
                | DeviceCapability::Keyboard,
        );
        connection.flush().unwrap();
        let mut devices = Vec::new();
        loop {
            if !wait_for_requests(&context) {
                return;
            }
            while let Some(PendingRequestResult::Request(request)) = context.pending_request() {
                converter.handle_request(request).unwrap();
            }
            while let Some(request) = converter.next_request() {
                match request {
                    EisRequest::Bind(bind) => {
                        let pointer = bind.seat.add_device(
                            Some("pointer"),
                            eis::device::DeviceType::Virtual,
                            DeviceCapability::PointerAbsolute
                                | DeviceCapability::Button
                                | DeviceCapability::Scroll,
                            |device| {
                                let (x, y, w, h) = region;
                                device.device().region_mapping_id(mapping_id);
                                device.device().region(x, y, w, h, 1.0);
                            },
                        );
                        pointer.resumed();
                        let (fd, size) = keymap_file();
                        let keyboard = bind.seat.add_device(
                            Some("keyboard"),
                            eis::device::DeviceType::Virtual,
                            DeviceCapability::Keyboard.into(),
                            |device| {
                                let keyboard = device.interface::<eis::Keyboard>().unwrap();
                                keyboard.keymap(eis::keyboard::KeymapType::Xkb, size, fd.as_fd());
                            },
                        );
                        keyboard.resumed();
                        devices.push((pointer, keyboard, fd));
                    }
                    EisRequest::DeviceStartEmulating(_) => seen.send(Seen::Emulating).unwrap(),
                    EisRequest::PointerMotionAbsolute(motion) => {
                        seen.send(Seen::Motion(motion.dx_absolute, motion.dy_absolute))
                            .unwrap();
                    }
                    EisRequest::Button(button) => seen
                        .send(Seen::Button(
                            button.button,
                            button.state == eis::button::ButtonState::Press,
                        ))
                        .unwrap(),
                    EisRequest::ScrollDelta(delta) => seen.send(Seen::Smooth(delta.dx, delta.dy)).unwrap(),
                    EisRequest::ScrollDiscrete(delta) => seen
                        .send(Seen::Discrete(delta.discrete_dx, delta.discrete_dy))
                        .unwrap(),
                    EisRequest::ScrollStop(stop) => seen.send(Seen::Stop(stop.x, stop.y)).unwrap(),
                    EisRequest::KeyboardKey(key) => seen
                        .send(Seen::Key(key.key, key.state == eis::keyboard::KeyState::Press))
                        .unwrap(),
                    _ => {}
                }
            }
            let _ = connection.flush();
        }
    });
    receiver
}

fn wait_for_requests(context: &eis::Context) -> bool {
    poll(&mut [PollFd::new(context, PollFlags::IN)], None).unwrap();
    context.read().is_ok()
}

fn display(id: u32, origin: (i32, i32), logical: (u32, u32)) -> DisplayInfo {
    DisplayInfo {
        id,
        name: format!("DP-{id}"),
        pixel_size: Size {
            w: logical.0 * 2,
            h: logical.1 * 2,
        },
        logical_size: Size {
            w: logical.0,
            h: logical.1,
        },
        scale_milli: 2000,
        refresh_millihz: 60_000,
        origin: Point {
            x: origin.0,
            y: origin.1,
        },
        is_primary: id == 1,
        is_virtual: false,
    }
}

fn connected(region: (u32, u32, u32, u32), streams: Vec<Area>) -> (Arc<Link>, Receiver<Seen>) {
    let (client, server) = UnixStream::pair().unwrap();
    let receiver = serve(server, region, "monitor-1");
    let link = Link::start(streams, OwnedFd::from(client)).unwrap();
    link.wait_until(|state| state.table.typing().is_some() && state.table.button().is_some())
        .unwrap();
    (link, receiver)
}

fn next(receiver: &Receiver<Seen>) -> Seen {
    receiver.recv_timeout(PATIENCE).unwrap()
}

fn at(x: u16, y: u16) -> PointerAt {
    PointerAt { display: 2, x, y }
}

#[test]
fn a_display_region_is_the_logical_rectangle_of_the_display() {
    let displays = [
        display(1, (0, 0), (1920, 1080)),
        display(2, (1920, -120), (1280, 720)),
    ];
    assert_eq!(
        display_region(&displays, 2),
        Some(Region {
            x: 1920,
            y: -120,
            w: 1280,
            h: 720
        })
    );
    assert_eq!(display_region(&displays, 3), None);
}

#[test]
fn every_resumed_device_starts_emulating() {
    let (_link, seen) = connected((1920, 0, 1280, 720), Vec::new());
    assert_eq!(next(&seen), Seen::Emulating);
    assert_eq!(next(&seen), Seen::Emulating);
}

#[test]
fn a_click_moves_to_the_absolute_position_inside_the_display_and_then_presses() {
    let (link, seen) = connected((1920, 0, 1280, 720), Vec::new());
    let displays = [display(2, (1920, 0), (1280, 720))];
    link.deliver(
        &displays,
        &[
            Emit::Move(at(65535, 0)),
            Emit::Button {
                code: 0x110,
                down: true,
            },
        ],
    )
    .unwrap();
    assert_eq!(next(&seen), Seen::Emulating);
    assert_eq!(next(&seen), Seen::Emulating);
    assert_eq!(next(&seen), Seen::Motion(1920.0 + 1279.0, 0.0));
    assert_eq!(next(&seen), Seen::Button(0x110, true));
}

#[test]
fn a_display_whose_region_has_another_size_is_found_through_the_mapping_id() {
    let streams = vec![Area {
        rect: Region {
            x: 1920,
            y: 0,
            w: 2560,
            h: 1440,
        },
        mapping_id: Some("monitor-1".to_owned()),
    }];
    let (link, seen) = connected((1920, 0, 1280, 720), streams);
    let displays = [display(2, (1920, 0), (2560, 1440))];
    link.deliver(&displays, &[Emit::Move(at(65535, 65535))]).unwrap();
    assert_eq!(next(&seen), Seen::Emulating);
    assert_eq!(next(&seen), Seen::Emulating);
    assert_eq!(next(&seen), Seen::Motion(1920.0 + 1279.0, 719.0));
}

#[test]
fn a_move_to_an_unknown_display_is_not_found() {
    let (link, _seen) = connected((1920, 0, 1280, 720), Vec::new());
    let displays = [display(9, (0, 0), (1280, 720))];
    assert_eq!(
        link.deliver(&displays, &[Emit::Move(at(0, 0))]),
        Err(CallError::NotFound)
    );
}

#[test]
fn wheel_smooth_and_stopping_scrolls_reach_the_server() {
    let (link, seen) = connected((0, 0, 1280, 720), Vec::new());
    let displays = [display(2, (0, 0), (1280, 720))];
    link.deliver(
        &displays,
        &[
            Emit::Scroll(Motion::Discrete {
                x: 0,
                y: -V120_PER_LINE,
            }),
            Emit::Scroll(Motion::Smooth { x: 1.5, y: -3.0 }),
            Emit::ScrollStop,
        ],
    )
    .unwrap();
    assert_eq!(next(&seen), Seen::Emulating);
    assert_eq!(next(&seen), Seen::Emulating);
    assert_eq!(next(&seen), Seen::Discrete(0, -120));
    assert_eq!(next(&seen), Seen::Smooth(1.5, -3.0));
    assert_eq!(next(&seen), Seen::Stop(true, true));
}

#[test]
fn keys_arrive_as_evdev_codes() {
    let (link, seen) = connected((0, 0, 1280, 720), Vec::new());
    link.deliver(
        &[],
        &[
            Emit::Key {
                code: KEY_A,
                down: true,
            },
            Emit::Key {
                code: KEY_A,
                down: false,
            },
        ],
    )
    .unwrap();
    assert_eq!(next(&seen), Seen::Emulating);
    assert_eq!(next(&seen), Seen::Emulating);
    assert_eq!(next(&seen), Seen::Key(KEY_A, true));
    assert_eq!(next(&seen), Seen::Key(KEY_A, false));
}

#[test]
fn typed_text_holds_shift_for_upper_case_letters() {
    let (link, seen) = connected((0, 0, 1280, 720), Vec::new());
    link.type_text("aA").unwrap();
    assert_eq!(next(&seen), Seen::Emulating);
    assert_eq!(next(&seen), Seen::Emulating);
    let typed: Vec<Seen> = (0..6).map(|_| next(&seen)).collect();
    assert_eq!(
        typed,
        vec![
            Seen::Key(KEY_A, true),
            Seen::Key(KEY_A, false),
            Seen::Key(KEY_LEFT_SHIFT, true),
            Seen::Key(KEY_A, true),
            Seen::Key(KEY_A, false),
            Seen::Key(KEY_LEFT_SHIFT, false),
        ]
    );
}

#[test]
fn text_with_a_character_missing_from_the_keymap_types_nothing() {
    let (link, seen) = connected((0, 0, 1280, 720), Vec::new());
    assert_eq!(link.type_text("a\u{d55c}"), Err(CallError::Unsupported));
    link.deliver(
        &[],
        &[Emit::Key {
            code: KEY_A,
            down: true,
        }],
    )
    .unwrap();
    assert_eq!(next(&seen), Seen::Emulating);
    assert_eq!(next(&seen), Seen::Emulating);
    assert_eq!(next(&seen), Seen::Key(KEY_A, true));
}
