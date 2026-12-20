use std::mem::size_of;

use openremote_media::MouseButton;
use windows::Win32::UI::{
    Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
        KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, KEYEVENTF_UNICODE, MOUSE_EVENT_FLAGS, MOUSEEVENTF_ABSOLUTE,
        MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN,
        MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
        MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, MOUSEINPUT,
        SendInput, VIRTUAL_KEY,
    },
    WindowsAndMessaging::{XBUTTON1, XBUTTON2},
};

use super::{keys::KeyStroke, pointer::DeskPoint, text::TextStroke, wheel::WheelDeltas};
use crate::error::WindowsError;

pub(super) fn send(inputs: &[INPUT]) -> Result<(), WindowsError> {
    if inputs.is_empty() {
        return Ok(());
    }
    let size = i32::try_from(size_of::<INPUT>()).unwrap_or(i32::MAX);
    let injected = unsafe { SendInput(inputs, size) };
    if usize::try_from(injected).is_ok_and(|injected| injected == inputs.len()) {
        Ok(())
    } else {
        Err(WindowsError::Os {
            call: "SendInput",
            code: windows_core::Error::from_thread().code().0,
        })
    }
}

pub(super) fn key(stroke: KeyStroke, down: bool) -> INPUT {
    let release = if down {
        KEYBD_EVENT_FLAGS(0)
    } else {
        KEYEVENTF_KEYUP
    };
    match stroke {
        KeyStroke::Scan { code, extended } => {
            keyboard(0, code, KEYEVENTF_SCANCODE | extension(extended) | release)
        }
        KeyStroke::Virtual { key, scan, extended } => keyboard(key, scan, extension(extended) | release),
    }
}

pub(super) fn text_unit(unit: u16, down: bool) -> INPUT {
    let release = if down {
        KEYBD_EVENT_FLAGS(0)
    } else {
        KEYEVENTF_KEYUP
    };
    keyboard(0, unit, KEYEVENTF_UNICODE | release)
}

pub(super) fn typed(strokes: &[TextStroke], key_of: impl Fn(u32) -> Option<KeyStroke>) -> Vec<INPUT> {
    strokes
        .iter()
        .filter_map(|stroke| match *stroke {
            TextStroke::Unit(unit) => Some([text_unit(unit, true), text_unit(unit, false)]),
            TextStroke::Key(usage) => key_of(usage).map(|stroke| [key(stroke, true), key(stroke, false)]),
        })
        .flatten()
        .collect()
}

pub(super) fn move_to(point: DeskPoint) -> INPUT {
    mouse(
        point,
        0,
        MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
    )
}

pub(super) fn button(button: MouseButton, down: bool) -> INPUT {
    let (flags, data) = match (button, down) {
        (MouseButton::Left, true) => (MOUSEEVENTF_LEFTDOWN, 0),
        (MouseButton::Left, false) => (MOUSEEVENTF_LEFTUP, 0),
        (MouseButton::Right, true) => (MOUSEEVENTF_RIGHTDOWN, 0),
        (MouseButton::Right, false) => (MOUSEEVENTF_RIGHTUP, 0),
        (MouseButton::Middle, true) => (MOUSEEVENTF_MIDDLEDOWN, 0),
        (MouseButton::Middle, false) => (MOUSEEVENTF_MIDDLEUP, 0),
        (MouseButton::Back, true) => (MOUSEEVENTF_XDOWN, XBUTTON1),
        (MouseButton::Back, false) => (MOUSEEVENTF_XUP, XBUTTON1),
        (MouseButton::Forward, true) => (MOUSEEVENTF_XDOWN, XBUTTON2),
        (MouseButton::Forward, false) => (MOUSEEVENTF_XUP, XBUTTON2),
    };
    mouse(DeskPoint { dx: 0, dy: 0 }, u32::from(data), flags)
}

pub(super) fn wheels(deltas: WheelDeltas) -> Vec<INPUT> {
    [
        (deltas.vertical, MOUSEEVENTF_WHEEL),
        (deltas.horizontal, MOUSEEVENTF_HWHEEL),
    ]
    .into_iter()
    .filter(|(delta, _)| *delta != 0)
    .map(|(delta, flags)| mouse(DeskPoint { dx: 0, dy: 0 }, delta.cast_unsigned(), flags))
    .collect()
}

fn extension(extended: bool) -> KEYBD_EVENT_FLAGS {
    if extended {
        KEYEVENTF_EXTENDEDKEY
    } else {
        KEYBD_EVENT_FLAGS(0)
    }
}

fn keyboard(key: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(key),
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn mouse(point: DeskPoint, data: u32, flags: MOUSE_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: point.dx,
                dy: point.dy,
                mouseData: data,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}
