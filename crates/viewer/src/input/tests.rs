use openremote_media::keymap::usage;

use super::*;

const FRAME_US: u64 = 16_666;

fn mapper() -> InputMapper {
    let mut mapper = InputMapper::new(NativeKeys::Windows, KeyboardPrefs::default());
    mapper.set_enabled(true);
    mapper.set_stream(1, Size::new(1920, 1080));
    mapper.set_surface(Some(Size::new(1920, 1080)), 60_000);
    mapper
}

fn at(x: f32, y: f32) -> SurfacePoint {
    SurfacePoint { x, y }
}

fn run(mapper: &mut InputMapper, now_us: u64, input: ShellInput) -> Vec<InputOut> {
    let mut out = Vec::new();
    mapper.handle(now_us, input, &mut out);
    out
}

fn key(code: u32, down: bool) -> ShellInput {
    ShellInput::Key {
        code,
        down,
        repeat: false,
    }
}

fn seqs(out: &[InputOut]) -> Vec<u32> {
    out.iter()
        .filter_map(|item| match item {
            InputOut::Stream(event) => Some(event.seq),
            InputOut::Pointer(pointer) => Some(pointer.seq),
            InputOut::Escape => None,
        })
        .collect()
}

#[test]
fn os_auto_repeat_never_reaches_the_host() {
    let mut mapper = mapper();
    let repeat = ShellInput::Key {
        code: 0x1e,
        down: true,
        repeat: true,
    };
    assert_eq!(run(&mut mapper, 0, repeat), []);
}

#[test]
fn keys_and_pointer_moves_share_one_sequence() {
    let mut mapper = mapper();
    let mut out = run(&mut mapper, 0, key(0x1e, true));
    out.extend(run(&mut mapper, 1, ShellInput::Pointer(at(10.0, 10.0))));
    out.extend(run(&mut mapper, 2, key(0x1e, false)));
    assert_eq!(seqs(&out), [1, 2, 3]);
    assert!(matches!(
        out[1],
        InputOut::Pointer(PointerMove { display: 1, .. })
    ));
    let InputOut::Stream(wire::InputEvent {
        event: Some(wire::input_event::Event::Key(pressed)),
        ..
    }) = &out[0]
    else {
        panic!("{out:?}");
    };
    assert_eq!(pressed.usage, 0x07_0004);
}

#[test]
fn pointer_moves_within_one_refresh_collapse_into_the_latest() {
    let mut mapper = mapper();
    assert_eq!(
        seqs(&run(&mut mapper, 1_000, ShellInput::Pointer(at(0.0, 0.0)))),
        [1]
    );
    assert_eq!(run(&mut mapper, 5_000, ShellInput::Pointer(at(100.0, 0.0))), []);
    assert_eq!(run(&mut mapper, 9_000, ShellInput::Pointer(at(960.0, 540.0))), []);
    assert_eq!(mapper.next_deadline(), Some(1_000 + FRAME_US));
    let mut out = Vec::new();
    mapper.flush(1_000 + FRAME_US - 1, &mut out);
    assert_eq!(out, []);
    mapper.flush(1_000 + FRAME_US, &mut out);
    assert_eq!(
        out,
        [InputOut::Pointer(PointerMove {
            display: 1,
            seq: 2,
            x: 32_768,
            y: 32_768
        })]
    );
    assert_eq!(mapper.next_deadline(), None);
}

#[test]
fn a_click_replaces_the_pending_move_and_carries_its_own_position() {
    let mut mapper = mapper();
    run(&mut mapper, 0, ShellInput::Pointer(at(0.0, 0.0)));
    run(&mut mapper, 1_000, ShellInput::Pointer(at(5.0, 5.0)));
    let click = ShellInput::Button {
        button: MouseButton::Left,
        down: true,
        at: at(1920.0, 1080.0),
    };
    let out = run(&mut mapper, 2_000, click);
    assert_eq!(mapper.next_deadline(), None);
    let InputOut::Stream(wire::InputEvent {
        seq: 2,
        event: Some(wire::input_event::Event::Button(button)),
    }) = &out[0]
    else {
        panic!("{out:?}");
    };
    assert_eq!(
        button.at,
        Some(wire::PointerPosition {
            display: 1,
            x: 65_535,
            y: 65_535
        })
    );
    assert_eq!(button.button, wire::ButtonKind::Left as i32);
}

#[test]
fn fractional_scrolling_adds_up_instead_of_disappearing() {
    let mut mapper = mapper();
    let scroll = |dy| ShellInput::Scroll {
        dx: 0.0,
        dy,
        unit: ScrollUnit::Pixel,
        phase: ScrollPhase::Changed,
        at: at(10.0, 10.0),
    };
    let mut total = 0;
    for _ in 0..4 {
        for item in run(&mut mapper, 0, scroll(0.4)) {
            if let InputOut::Stream(wire::InputEvent {
                event: Some(wire::input_event::Event::Scroll(scroll)),
                ..
            }) = item
            {
                total += scroll.dy;
                assert_eq!(scroll.phase, wire::ScrollPhase::Changed as i32);
            }
        }
    }
    assert_eq!(total, 1);
}

fn scrolled(native: NativeKeys, unit: ScrollUnit, notches: &[f32]) -> Vec<i32> {
    let mut mapper = InputMapper::new(native, KeyboardPrefs::default());
    mapper.set_enabled(true);
    mapper.set_stream(1, Size::new(1920, 1080));
    mapper.set_surface(Some(Size::new(1920, 1080)), 60_000);
    notches
        .iter()
        .flat_map(|&dy| {
            let input = ShellInput::Scroll {
                dx: 0.0,
                dy,
                unit,
                phase: ScrollPhase::Changed,
                at: at(10.0, 10.0),
            };
            run(&mut mapper, 0, input)
        })
        .filter_map(|item| match item {
            InputOut::Stream(wire::InputEvent {
                event: Some(wire::input_event::Event::Scroll(scroll)),
                ..
            }) => Some(scroll.dy),
            _ => None,
        })
        .collect()
}

#[test]
fn line_scrolling_reaches_the_wire_in_120ths_of_a_line_whatever_the_viewer_os_reports() {
    let table: [(NativeKeys, &[f32], &[i32]); 7] = [
        (NativeKeys::Mac, &[1.0], &[120]),
        (NativeKeys::Ipad, &[1.0], &[120]),
        (NativeKeys::Evdev, &[1.0], &[120]),
        (NativeKeys::Windows, &[120.0], &[120]),
        (NativeKeys::Mac, &[-2.0], &[-240]),
        (NativeKeys::Windows, &[-240.0, 40.0], &[-240, 40]),
        (NativeKeys::Mac, &[0.0625, 0.0625, 0.0625, 0.0625], &[7, 8, 7, 8]),
    ];
    for (native, notches, wire) in table {
        assert_eq!(
            scrolled(native, ScrollUnit::Line, notches),
            wire,
            "{native:?} {notches:?}"
        );
    }
}

#[test]
fn pixel_scrolling_is_forwarded_unscaled_on_every_viewer_os() {
    for native in [
        NativeKeys::Mac,
        NativeKeys::Ipad,
        NativeKeys::Evdev,
        NativeKeys::Windows,
    ] {
        assert_eq!(
            scrolled(native, ScrollUnit::Pixel, &[3.0, -12.0]),
            [3, -12],
            "{native:?}"
        );
        assert_eq!(
            scrolled(native, ScrollUnit::Pixel, &[0.75, 0.75]),
            [0, 1],
            "{native:?}"
        );
    }
}

#[test]
fn view_only_sends_nothing_but_the_escape_shortcut_still_works() {
    let mut mapper = mapper();
    mapper.set_enabled(false);
    let mut out = Vec::new();
    for code in [0x1d, 0x38, 0xe05b, 0x01] {
        mapper.handle(0, key(code, true), &mut out);
    }
    mapper.handle(0, ShellInput::Pointer(at(1.0, 1.0)), &mut out);
    assert_eq!(out, [InputOut::Escape]);
}

#[test]
fn the_escape_shortcut_releases_everything_on_the_host() {
    let mut mapper = mapper();
    let mut out = Vec::new();
    for code in [0x1d, 0x38, 0xe05b, 0x01] {
        mapper.handle(0, key(code, true), &mut out);
    }
    assert_eq!(out.len(), 5);
    assert!(matches!(
        &out[3],
        InputOut::Stream(wire::InputEvent {
            seq: 4,
            event: Some(wire::input_event::Event::ReleaseAll(_))
        })
    ));
    assert_eq!(out[4], InputOut::Escape);
}

#[test]
fn losing_focus_releases_everything() {
    let mut mapper = mapper();
    run(&mut mapper, 0, key(0x1d, true));
    let out = run(&mut mapper, 0, ShellInput::ReleaseAll);
    assert!(matches!(
        &out[..],
        [InputOut::Stream(wire::InputEvent {
            seq: 2,
            event: Some(wire::input_event::Event::ReleaseAll(_))
        })]
    ));
    let InputOut::Stream(wire::InputEvent {
        event: Some(wire::input_event::Event::Key(pressed)),
        ..
    }) = &run(&mut mapper, 0, key(0x1e, true))[0]
    else {
        panic!("expected a key");
    };
    assert_eq!(pressed.held_modifiers, 0);
}

#[test]
fn the_host_cursor_moves_only_when_it_has_seen_all_our_input() {
    let mut mapper = mapper();
    run(&mut mapper, 0, key(0x1e, true));
    run(&mut mapper, 0, key(0x1e, false));
    let position = |applied_input_seq, display| CursorPosition {
        display,
        x: 32_768,
        y: 0,
        applied_input_seq,
    };
    assert_eq!(mapper.cursor(&position(1, 1)), None);
    assert_eq!(mapper.cursor(&position(2, 2)), None);
    let moved = mapper.cursor(&position(2, 1)).unwrap();
    assert!((moved.x - 960.0).abs() < 0.1 && moved.y.abs() < 0.1, "{moved:?}");
}

#[test]
fn a_new_session_starts_counting_from_one() {
    let mut mapper = mapper();
    run(&mut mapper, 0, key(0x1e, true));
    mapper.restart();
    assert_eq!(seqs(&run(&mut mapper, 0, key(0x1e, false))), [1]);
}

#[test]
fn text_and_secure_attention_are_stream_events() {
    let mut mapper = mapper();
    let mut out = run(&mut mapper, 0, ShellInput::Text("안녕".into()));
    mapper.secure_attention(&mut out);
    assert!(matches!(
        &out[..],
        [
            InputOut::Stream(wire::InputEvent {
                event: Some(wire::input_event::Event::Text(_)),
                ..
            }),
            InputOut::Stream(wire::InputEvent {
                event: Some(wire::input_event::Event::SecureAttention(_)),
                ..
            })
        ]
    ));
}

#[test]
fn input_without_a_surface_or_stream_is_not_positioned() {
    let mut mapper = InputMapper::new(NativeKeys::Mac, KeyboardPrefs::default());
    mapper.set_enabled(true);
    assert_eq!(run(&mut mapper, 0, ShellInput::Pointer(at(1.0, 1.0))), []);
    assert_eq!(seqs(&run(&mut mapper, 0, key(0x00, true))), [1]);
}

#[test]
fn shell_input_converts_from_the_ui_message() {
    let ui_key = ui::Input {
        input: Some(ui::input::Input::Key(ui::input::Key {
            code: 0x37,
            down: true,
            repeat: false,
        })),
    };
    assert_eq!(ShellInput::try_from(ui_key), Ok(key(0x37, true)));
    let ui_button = ui::Input {
        input: Some(ui::input::Input::Button(ui::input::Button {
            button: wire::ButtonKind::Right as i32,
            down: false,
            at: Some(ui::SurfacePoint { x: 3.0, y: 4.0 }),
        })),
    };
    assert_eq!(
        ShellInput::try_from(ui_button),
        Ok(ShellInput::Button {
            button: MouseButton::Right,
            down: false,
            at: at(3.0, 4.0)
        })
    );
    let no_position = ui::Input {
        input: Some(ui::input::Input::Button(ui::input::Button::default())),
    };
    assert!(ShellInput::try_from(no_position).is_err());
    let release = ui::Input {
        input: Some(ui::input::Input::ReleaseAll(())),
    };
    assert_eq!(ShellInput::try_from(release), Ok(ShellInput::ReleaseAll));
    assert_eq!(
        ShellInput::try_from(ui::Input::default()),
        Err(ConvertError::Missing("input"))
    );
}

#[test]
fn keyboard_prefs_can_change_mid_session() {
    let mut mapper = InputMapper::new(NativeKeys::Mac, KeyboardPrefs::default());
    mapper.set_enabled(true);
    mapper.set_prefs(KeyboardPrefs {
        swap_command_control: true,
        caps_lock_switches_input: false,
    });
    let out = run(&mut mapper, 0, key(0x37, true));
    let InputOut::Stream(wire::InputEvent {
        event: Some(wire::input_event::Event::Key(pressed)),
        ..
    }) = &out[0]
    else {
        panic!("{out:?}");
    };
    assert_eq!(pressed.usage, usage::LEFT_CONTROL);
}
