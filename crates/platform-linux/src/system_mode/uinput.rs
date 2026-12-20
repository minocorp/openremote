use std::io;

use evdev::{
    AbsInfo, AbsoluteAxisCode, AttributeSet, BusType, InputEvent, InputId, KeyCode, RelativeAxisCode,
    UinputAbsSetup, uinput::VirtualDevice,
};
use openremote_media::{CallError, HostInput, InputBackend, InputPolicy};

use super::{
    input::{ABS_MAX, Device, Layout, Report, Translator, typed_text},
    plan::DisplayFacts,
};
use crate::keys::os_repeat_policy;

const VENDOR: u16 = 0x1209;
const KEYBOARD_PRODUCT: u16 = 0x0001;
const TABLET_PRODUCT: u16 = 0x0002;
const FIRST_KEY: u16 = 1;
const END_OF_KEYBOARD_KEYS: u16 = 256;

fn input_id(product: u16) -> InputId {
    InputId::new(BusType::BUS_VIRTUAL, VENDOR, product, 1)
}

fn create_keyboard() -> io::Result<VirtualDevice> {
    let mut keys = AttributeSet::<KeyCode>::new();
    for code in FIRST_KEY..END_OF_KEYBOARD_KEYS {
        keys.insert(KeyCode::new(code));
    }
    VirtualDevice::builder()?
        .name("OpenRemote virtual keyboard")
        .input_id(input_id(KEYBOARD_PRODUCT))
        .with_keys(&keys)?
        .build()
}

fn create_tablet() -> io::Result<VirtualDevice> {
    let mut buttons = AttributeSet::<KeyCode>::new();
    for button in [
        KeyCode::BTN_LEFT,
        KeyCode::BTN_RIGHT,
        KeyCode::BTN_MIDDLE,
        KeyCode::BTN_SIDE,
        KeyCode::BTN_EXTRA,
    ] {
        buttons.insert(button);
    }
    let mut wheels = AttributeSet::<RelativeAxisCode>::new();
    for axis in [
        RelativeAxisCode::REL_WHEEL,
        RelativeAxisCode::REL_HWHEEL,
        RelativeAxisCode::REL_WHEEL_HI_RES,
        RelativeAxisCode::REL_HWHEEL_HI_RES,
    ] {
        wheels.insert(axis);
    }
    let range = AbsInfo::new(0, 0, ABS_MAX, 0, 0, 0);
    VirtualDevice::builder()?
        .name("OpenRemote virtual tablet")
        .input_id(input_id(TABLET_PRODUCT))
        .with_keys(&buttons)?
        .with_relative_axes(&wheels)?
        .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_X, range))?
        .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_Y, range))?
        .build()
}

struct Devices {
    keyboard: VirtualDevice,
    tablet: VirtualDevice,
}

impl Devices {
    fn create() -> io::Result<Self> {
        Ok(Self {
            keyboard: create_keyboard()?,
            tablet: create_tablet()?,
        })
    }

    fn emit(&mut self, report: &Report) -> io::Result<()> {
        let events: Vec<InputEvent> = report
            .events
            .iter()
            .map(|raw| InputEvent::new(raw.kind, raw.code, raw.value))
            .collect();
        match report.device {
            Device::Keyboard => self.keyboard.emit(&events),
            Device::Tablet => self.tablet.emit(&events),
        }
    }
}

pub(crate) struct UinputInput {
    devices: Option<Devices>,
    translator: Translator,
    displays: Box<dyn Fn() -> Vec<DisplayFacts> + Send>,
}

impl std::fmt::Debug for UinputInput {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("UinputInput")
            .field("granted", &self.devices.is_some())
            .finish_non_exhaustive()
    }
}

impl UinputInput {
    pub(crate) fn open(displays: impl Fn() -> Vec<DisplayFacts> + Send + 'static) -> Self {
        let devices = match Devices::create() {
            Ok(devices) => Some(devices),
            Err(error) => {
                tracing::warn!(%error, "the uinput devices cannot be created");
                None
            }
        };
        let mut translator = Translator::default();
        translator.set_layout(Layout::new(&displays()));
        Self {
            devices,
            translator,
            displays: Box::new(displays),
        }
    }

    pub(crate) fn granted(&self) -> bool {
        self.devices.is_some()
    }

    fn emit(&mut self, reports: &[Report]) -> Result<(), CallError> {
        let devices = self.devices.as_mut().ok_or(CallError::PermissionDenied)?;
        for report in reports {
            devices
                .emit(report)
                .map_err(|error| CallError::Failed(format!("writing to uinput failed: {error}")))?;
        }
        Ok(())
    }
}

impl InputBackend for UinputInput {
    fn policy(&self) -> InputPolicy {
        os_repeat_policy()
    }

    fn inject(&mut self, input: &HostInput) -> Result<(), CallError> {
        if self.devices.is_none() {
            return Err(CallError::PermissionDenied);
        }
        if self.translator.wants_layout(input) {
            self.translator.set_layout(Layout::new(&(self.displays)()));
        }
        let reports = self.translator.translate(input)?;
        self.emit(&reports)
    }

    fn type_text(&mut self, text: &str) -> Result<(), CallError> {
        self.emit(&typed_text(text))
    }

    fn release_all(&mut self) {
        let reports = self.translator.release_all();
        if let Err(error) = self.emit(&reports) {
            tracing::warn!(%error, "releasing the held keys failed");
        }
    }

    fn secure_attention(&mut self) -> Result<(), CallError> {
        Err(CallError::Unsupported)
    }
}

impl Drop for UinputInput {
    fn drop(&mut self) {
        InputBackend::release_all(self);
    }
}

#[cfg(test)]
mod tests {
    use openremote_media::{MouseButton, Point, PointerAt, Size, keymap::key};

    use super::*;

    fn headless(width: u32) -> Vec<DisplayFacts> {
        vec![DisplayFacts {
            id: 1,
            name: "Virtual-1".to_owned(),
            size: Size::new(width, 600),
            refresh_millihz: 60_000,
            origin: Point::default(),
            is_primary: true,
            is_virtual: true,
            crtc: 1,
            capturable: true,
        }]
    }

    fn without_devices() -> UinputInput {
        UinputInput {
            devices: None,
            translator: Translator::default(),
            displays: Box::new(|| headless(800)),
        }
    }

    #[test]
    fn the_secure_attention_sequence_is_not_available() {
        assert_eq!(without_devices().secure_attention(), Err(CallError::Unsupported));
    }

    #[test]
    fn input_without_uinput_devices_is_refused_as_missing_permission() {
        let mut input = without_devices();
        assert!(!input.granted());
        assert_eq!(
            input.inject(&HostInput::Key {
                usage: key(0x04),
                down: true
            }),
            Err(CallError::PermissionDenied)
        );
        assert_eq!(input.type_text("a"), Err(CallError::PermissionDenied));
    }

    #[test]
    fn linux_lets_the_os_repeat_keys() {
        assert_eq!(without_devices().policy(), os_repeat_policy());
    }

    #[test]
    #[ignore = "creates uinput devices and needs root with /dev/uinput"]
    fn injected_keys_buttons_and_wheels_arrive_on_the_virtual_devices() {
        use evdev::{Device as Reader, EventSummary};

        let mut input = UinputInput::open(|| headless(1000));
        assert!(input.granted());
        let find = |name: &str| {
            evdev::enumerate()
                .map(|(_, device)| device)
                .find(|device| device.name() == Some(name))
                .unwrap()
        };
        let mut keyboard: Reader = find("OpenRemote virtual keyboard");
        let mut tablet: Reader = find("OpenRemote virtual tablet");
        input
            .inject(&HostInput::Key {
                usage: key(0x04),
                down: true,
            })
            .unwrap();
        input
            .inject(&HostInput::Key {
                usage: key(0x04),
                down: false,
            })
            .unwrap();
        let keys: Vec<_> = keyboard
            .fetch_events()
            .unwrap()
            .filter_map(|event| match event.destructure() {
                EventSummary::Key(_, code, value) => Some((code, value)),
                _ => None,
            })
            .collect();
        assert_eq!(keys, vec![(KeyCode::KEY_A, 1), (KeyCode::KEY_A, 0)]);
        input
            .inject(&HostInput::Button {
                button: MouseButton::Left,
                down: true,
                at: PointerAt {
                    display: 1,
                    x: 65535,
                    y: 0,
                },
            })
            .unwrap();
        input
            .inject(&HostInput::Scroll {
                dx: 0,
                dy: 1,
                unit: openremote_media::ScrollUnit::Line,
                phase: openremote_media::ScrollPhase::None,
                at: PointerAt {
                    display: 1,
                    x: 65535,
                    y: 0,
                },
            })
            .unwrap();
        let events: Vec<_> = tablet
            .fetch_events()
            .unwrap()
            .filter_map(|event| match event.destructure() {
                EventSummary::AbsoluteAxis(_, axis, value) => Some((axis.0, value)),
                EventSummary::Key(_, code, value) => Some((code.0, value)),
                EventSummary::RelativeAxis(_, axis, value) => Some((axis.0, value)),
                _ => None,
            })
            .collect();
        assert!(events.contains(&(AbsoluteAxisCode::ABS_X.0, 65535)));
        assert!(events.contains(&(KeyCode::BTN_LEFT.0, 1)));
        assert!(events.contains(&(RelativeAxisCode::REL_WHEEL.0, 1)));
        input.release_all();
    }
}
