use std::{
    fmt,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use openremote_media::{CallError, IndicatorInfo, IndicatorText, SystemBackend, SystemSink, SystemState};
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    System::{
        Power::{ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState},
        RemoteDesktop::{
            NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
        },
        Shutdown::LockWorkStation,
    },
    UI::WindowsAndMessaging::{KillTimer, SetTimer, WM_APP, WM_TIMER, WM_WTSSESSION_CHANGE},
};

use crate::{
    error::{OsContext, WindowsError},
    host::{
        system::{
            indicator,
            reconcile::{IndicatorChange, reconcile},
            state::{Tracker, system_state},
        },
        visibility::CaptureVisibility,
    },
    win::{
        desktop::{input_desktop_name, is_default_desktop},
        window::{WindowHandler, WindowStyle, WindowThread},
    },
};

const WATCH: u32 = WM_APP;
const AWAKE: u32 = WM_APP + 1;
const INDICATOR: u32 = WM_APP + 2;
const POLL_TIMER: usize = 1;
const POLL_EVERY_MS: u32 = 250;

#[derive(Debug)]
pub struct WindowsSystemBackend {
    shared: Arc<Shared>,
    monitor: WindowThread,
}

impl WindowsSystemBackend {
    pub(crate) fn new(visibility: CaptureVisibility, text: IndicatorText) -> Result<Self, WindowsError> {
        let shared = Arc::new(Shared {
            visibility,
            sink: SinkSlot::default(),
            wanted: Mutex::new(None),
        });
        let monitor = WindowThread::spawn("openremote-system", WindowStyle::HIDDEN, {
            let shared = Arc::clone(&shared);
            move || Ok(Monitor::new(shared, text))
        })?;
        Ok(Self { shared, monitor })
    }
}

impl SystemBackend for WindowsSystemBackend {
    fn state(&self) -> SystemState {
        let desktop = input_desktop_name();
        system_state(
            is_secure(desktop.as_deref()),
            self.shared.visibility.blind_to_secure_desktop(),
        )
    }

    fn watch(&mut self, sink: Box<dyn SystemSink>) {
        self.shared.sink.replace(Arc::from(sink));
        self.monitor.post(WATCH, 0, 0);
    }

    fn lock_screen(&mut self) -> Result<(), CallError> {
        unsafe { LockWorkStation() }
            .os("LockWorkStation")
            .map_err(CallError::from)
    }

    fn hold_awake(&mut self, on: bool) {
        self.monitor.post(AWAKE, usize::from(on), 0);
    }

    fn set_indicator(&mut self, indicator: Option<IndicatorInfo>) {
        *self.shared.wanted() = indicator;
        self.monitor.post(INDICATOR, 0, 0);
    }
}

#[derive(Debug)]
struct Shared {
    visibility: CaptureVisibility,
    sink: SinkSlot,
    wanted: Mutex<Option<IndicatorInfo>>,
}

impl Shared {
    fn wanted(&self) -> MutexGuard<'_, Option<IndicatorInfo>> {
        self.wanted.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Clone, Default)]
pub(super) struct SinkSlot(Arc<Mutex<Option<Arc<dyn SystemSink>>>>);

impl SinkSlot {
    fn replace(&self, sink: Arc<dyn SystemSink>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(sink);
    }

    pub(super) fn current(&self) -> Option<Arc<dyn SystemSink>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl fmt::Debug for SinkSlot {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SinkSlot")
            .field("watching", &self.current().is_some())
            .finish()
    }
}

struct Shown {
    info: IndicatorInfo,
    _window: WindowThread,
}

struct Monitor {
    shared: Arc<Shared>,
    text: IndicatorText,
    tracker: Tracker,
    indicator: Option<Shown>,
    indicator_failing: bool,
}

impl Monitor {
    fn new(shared: Arc<Shared>, text: IndicatorText) -> Self {
        Self {
            shared,
            text,
            tracker: Tracker::default(),
            indicator: None,
            indicator_failing: false,
        }
    }

    fn poll(&mut self) {
        let desktop = input_desktop_name();
        let secure = is_secure(desktop.as_deref());
        let blind = self.shared.visibility.blind_to_secure_desktop();
        let observation = self.tracker.observe(desktop, secure, blind);
        if let (Some(state), Some(sink)) = (observation.report, self.shared.sink.current()) {
            sink.changed(state);
        }
        self.follow_indicator(observation.desktop_switched);
    }

    fn follow_indicator(&mut self, desktop_switched: bool) {
        let wanted = self.shared.wanted().clone();
        let shown = self.indicator.as_ref().map(|shown| &shown.info);
        match reconcile(shown, wanted.as_ref(), desktop_switched) {
            IndicatorChange::Keep => {}
            IndicatorChange::Hide => self.indicator = None,
            IndicatorChange::Show(info) => {
                self.indicator = None;
                self.indicator = self.show(info);
            }
        }
    }

    fn show(&mut self, info: IndicatorInfo) -> Option<Shown> {
        let shown = indicator::show(&self.text.title(&info), self.text.end(), self.shared.sink.clone());
        match shown {
            Ok(window) => {
                self.indicator_failing = false;
                Some(Shown {
                    info,
                    _window: window,
                })
            }
            Err(error) => {
                if !self.indicator_failing {
                    tracing::warn!(%error, "the connection indicator could not be shown; retrying");
                }
                self.indicator_failing = true;
                None
            }
        }
    }
}

impl WindowHandler for Monitor {
    fn created(&mut self, hwnd: HWND) -> Result<(), WindowsError> {
        if unsafe { SetTimer(Some(hwnd), POLL_TIMER, POLL_EVERY_MS, None) } == 0 {
            return Err(WindowsError::Unavailable("the desktop poll timer"));
        }
        if let Err(error) = unsafe { WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) }
            .os("WTSRegisterSessionNotification")
        {
            tracing::warn!(%error, "session notifications are unavailable; polling alone follows the desktop");
        }
        Ok(())
    }

    fn message(&mut self, _hwnd: HWND, message: u32, wparam: WPARAM, _lparam: LPARAM) -> Option<LRESULT> {
        match message {
            WM_TIMER | WM_WTSSESSION_CHANGE | INDICATOR => self.poll(),
            WATCH => {
                self.tracker.forget_report();
                self.poll();
            }
            AWAKE => hold_awake(wparam.0 != 0),
            _ => return None,
        }
        Some(LRESULT(0))
    }

    fn destroying(&mut self, hwnd: HWND) {
        unsafe {
            KillTimer(Some(hwnd), POLL_TIMER).ok();
            WTSUnRegisterSessionNotification(hwnd).ok();
        }
        self.indicator = None;
        hold_awake(false);
    }
}

fn is_secure(desktop: Option<&str>) -> bool {
    desktop.is_none_or(|name| !is_default_desktop(name))
}

fn hold_awake(on: bool) {
    let flags = if on {
        ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED
    } else {
        ES_CONTINUOUS
    };
    if unsafe { SetThreadExecutionState(flags) }.0 == 0 {
        tracing::warn!(on, "SetThreadExecutionState failed");
    }
}
