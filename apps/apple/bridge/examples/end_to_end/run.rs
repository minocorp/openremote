use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use openremote_app::{Core, Device, Language, Platform, WallClock};
use openremote_host::{HostPlatform, Reply, Request, Runtime, SetupSteps};
use openremote_media::{
    Arrangement, CallError, Clock, DisplayBackend, DisplayInfo, DisplayMode, DisplaySink, StreamBackend,
    Surface,
};
use openremote_platform_apple::{
    MacDisplays, MetalPresenterFactory, ScreenStreamBackend, codec_caps, main_screen, monotonic_us,
};
use openremote_proto::ipc::{Backend, Readiness, SetupStep};
use openremote_proto::{ui, wire};
use openremote_store::testing::{DirPaths, MemorySecretStore};
use openremote_testkit::{FakeAudio, FakeClipboard, FakeInput, FakeSystem};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use tokio::time::{Instant, timeout, timeout_at};

use crate::daemon::{Daemon, HOST_NODE, HOST_STATUS, VIEWER_STATUS};
use crate::network::Loopback;
use crate::window::Window;

const WAIT: Duration = Duration::from_secs(30);
const MEASURE: Duration = Duration::from_secs(20);
const CAPS_FILE: &str = "codec-caps.json";

pub(crate) fn main() -> ExitCode {
    let scale_milli = main_screen().scale_milli.max(1_000);
    let Some(window) = Window::open(scale_milli) else {
        return finish(&Err("AppKit needs the main thread".to_owned()));
    };
    let surface = window.surface(scale_milli);
    let (done, finished) = mpsc::channel();
    thread::spawn(move || {
        let _ = done.send(measure(surface));
    });
    let outcome = window
        .run_until(&finished)
        .unwrap_or_else(|| Err("the measurement thread stopped".to_owned()));
    drop(window);
    finish(&outcome)
}

fn finish(outcome: &Result<Report, String>) -> ExitCode {
    let mut out = io::stdout().lock();
    let written = match outcome {
        Ok(report) => report.write(&mut out),
        Err(error) => writeln!(out, "the end-to-end session failed: {error}"),
    };
    if written.is_ok() && outcome.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn measure(surface: Surface) -> Result<Report, String> {
    let runtime = tokio::runtime::Runtime::new().map_err(|error| format!("tokio: {error}"))?;
    runtime.block_on(session(surface))
}

async fn session(surface: Surface) -> Result<Report, String> {
    let host_root = tempfile::tempdir().map_err(|error| format!("temp dir: {error}"))?;
    let viewer_root = tempfile::tempdir().map_err(|error| format!("temp dir: {error}"))?;
    let loopback = Arc::new(Loopback::default());
    let clock = Clock::new(monotonic_us);
    let stream = Box::new(ScreenStreamBackend::new(&host_root.path().join(CAPS_FILE)));
    stream.caps();
    let host = Runtime::start(host_platform(stream, &loopback, &clock, host_root.path()))
        .map_err(|error| format!("the host did not start: {error}"))?;
    if host.request(Request::SetEnabled(true)).await != Reply::Done {
        return Err("the host refused to turn on".to_owned());
    }
    ready(&host).await?;

    let (sender, mut messages) = unbounded_channel();
    let core = Core::new(
        viewer_platform(&loopback, &clock, viewer_root.path())?,
        move |message| {
            let _ = sender.send(message);
        },
    )
    .map_err(|error| format!("the viewer did not start: {error}"))?;
    send(
        &core,
        ui::intent::Intent::Visibility(ui::Visibility {
            home_visible: true,
            app_active: true,
        }),
    );
    state_until(&mut messages, "the viewer never found the host", |state| {
        state
            .machines
            .iter()
            .any(|machine| machine.id == HOST_NODE && machine.primary_action.is_some())
    })
    .await?;
    send(&core, ui::intent::Intent::Connect(HOST_NODE.to_owned()));
    let opened = state_until(&mut messages, "no session opened", |state| {
        !state.sessions.is_empty()
    })
    .await?;
    let id = opened.sessions[0].id;
    core.attach_surface(id, surface)
        .map_err(|error| format!("the window was not attached: {error}"))?;
    state_until(&mut messages, "the session never streamed", |state| {
        state.sessions.iter().any(streaming)
    })
    .await?;
    let samples = collect(&mut messages, id).await;

    core.detach_surface(id);
    send(&core, ui::intent::Intent::Disconnect(id));
    core.shutdown();
    host.shutdown().await;
    Report::new(samples)
}

fn host_platform(
    stream: Box<dyn StreamBackend>,
    loopback: &Arc<Loopback>,
    clock: &Clock,
    root: &Path,
) -> HostPlatform {
    HostPlatform {
        stream,
        input: Box::new(FakeInput::default()),
        displays: Box::new(ReadOnlyDisplays(MacDisplays::new())),
        audio: Box::new(FakeAudio::default()),
        clipboard: Box::new(FakeClipboard::default()),
        system: Box::new(FakeSystem::default()),
        setup: Box::new(NoSetup),
        local_api: Arc::new(Daemon(HOST_STATUS)),
        network: loopback.clone(),
        clock: clock.clone(),
        paths: Arc::new(DirPaths::new(root)),
        secrets: Arc::new(MemorySecretStore::default()),
        downloads: None,
        device_name: "Mac mini".to_owned(),
        device_os: wire::Os::Macos,
        backend: Backend::Macos,
        unsupported: None,
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
    }
}

fn viewer_platform(loopback: &Arc<Loopback>, clock: &Clock, root: &Path) -> Result<Platform, String> {
    let presenters =
        MetalPresenterFactory::new().map_err(|error| format!("Metal is unavailable: {error}"))?;
    Ok(Platform {
        device: Device {
            name: "MacBook Air".to_owned(),
            os: wire::Os::Macos,
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
            decode_caps: codec_caps(&root.join(CAPS_FILE)),
            screen: main_screen(),
        },
        language: Language::En,
        presenters: Arc::new(presenters),
        audio: None,
        clipboard: None,
        local_api: Some(Arc::new(Daemon(VIEWER_STATUS))),
        network: loopback.clone(),
        clock: clock.clone(),
        wall_clock: WallClock::system(),
        paths: Arc::new(DirPaths::new(root)),
        secrets: Arc::new(MemorySecretStore::default()),
        biometric: None,
        host: None,
        survey: None,
    })
}

async fn ready(host: &Runtime) -> Result<(), String> {
    let mut updates = host.subscribe();
    let mut status = host.status();
    while status.readiness != i32::from(Readiness::Ready) {
        let readiness = Readiness::try_from(status.readiness).unwrap_or_default();
        status = timeout(WAIT, updates.next())
            .await
            .ok()
            .flatten()
            .ok_or_else(|| format!("the host is not ready: {readiness:?}"))?;
    }
    Ok(())
}

fn send(core: &Core, intent: ui::intent::Intent) {
    core.send(ui::Intent { intent: Some(intent) });
}

async fn state_until(
    messages: &mut UnboundedReceiver<ui::FromCore>,
    failure: &str,
    wanted: impl Fn(&ui::AppState) -> bool,
) -> Result<ui::AppState, String> {
    let deadline = Instant::now() + WAIT;
    loop {
        let message = timeout_at(deadline, messages.recv())
            .await
            .ok()
            .flatten()
            .ok_or_else(|| failure.to_owned())?;
        if let Some(ui::from_core::Message::State(state)) = message.message
            && wanted(&state)
        {
            return Ok(state);
        }
    }
}

fn streaming(session: &ui::SessionView) -> bool {
    matches!(
        session.phase.as_ref().and_then(|phase| phase.phase.as_ref()),
        Some(ui::session_phase::Phase::Streaming(()))
    )
}

async fn collect(messages: &mut UnboundedReceiver<ui::FromCore>, id: u64) -> Vec<ui::SessionStats> {
    let deadline = Instant::now() + MEASURE;
    let mut samples: Vec<ui::SessionStats> = Vec::new();
    while let Ok(Some(message)) = timeout_at(deadline, messages.recv()).await {
        let Some(ui::from_core::Message::State(app)) = message.message else {
            continue;
        };
        let stats = app
            .sessions
            .into_iter()
            .find(|session| session.id == id)
            .and_then(|session| session.stats);
        if let Some(stats) = stats
            && stats.latency.is_some()
            && samples.last() != Some(&stats)
        {
            samples.push(stats);
        }
    }
    samples
}

#[derive(Debug)]
struct Report {
    samples: Vec<ui::SessionStats>,
}

impl Report {
    fn new(samples: Vec<ui::SessionStats>) -> Result<Self, String> {
        if samples.is_empty() {
            return Err("no latency samples arrived while streaming".to_owned());
        }
        Ok(Self { samples })
    }

    fn write(&self, out: &mut impl Write) -> io::Result<()> {
        let last = &self.samples[self.samples.len() - 1];
        let size = last.pixel_size.unwrap_or_default();
        writeln!(
            out,
            "{} one-second samples, {:?} {}x{}, path {:?}",
            self.samples.len(),
            wire::Codec::try_from(last.codec).unwrap_or_default(),
            size.width,
            size.height,
            ui::Path::try_from(last.path).unwrap_or_default(),
        )?;
        writeln!(
            out,
            "{:<22} {:>8} {:>8} {:>8}",
            "per-second median", "p50", "p95", "max"
        )?;
        let rows: [(&str, Part); 5] = [
            ("capture to present ms", |split| {
                split.host_us + split.network_us + split.decode_us + split.present_us
            }),
            ("host (capture+encode)", |split| split.host_us),
            ("network", |split| split.network_us),
            ("decode", |split| split.decode_us),
            ("present", |split| split.present_us),
        ];
        for (name, value) in rows {
            let values = self
                .samples
                .iter()
                .filter_map(|stats| stats.latency.as_ref().map(value))
                .collect();
            let spread = Spread::of(values);
            writeln!(
                out,
                "{name:<22} {:>8.2} {:>8.2} {:>8.2}",
                millis(spread.p50),
                millis(spread.p95),
                millis(spread.max)
            )?;
        }
        let fps = Spread::of(self.samples.iter().map(|stats| u64::from(stats.fps)).collect());
        writeln!(
            out,
            "{:<22} {:>8} {:>8} {:>8}",
            "frames per second", fps.p50, fps.p95, fps.max
        )
    }
}

type Part = fn(&ui::LatencySplit) -> u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Spread {
    p50: u64,
    p95: u64,
    max: u64,
}

impl Spread {
    fn of(mut values: Vec<u64>) -> Self {
        values.sort_unstable();
        let rank = |percent: usize| {
            let index = (values.len() * percent).div_ceil(100).saturating_sub(1);
            values.get(index).copied().unwrap_or(0)
        };
        Self {
            p50: rank(50),
            p95: rank(95),
            max: values.last().copied().unwrap_or(0),
        }
    }
}

fn millis(us: u64) -> f64 {
    f64::from(u32::try_from(us).unwrap_or(u32::MAX)) / 1_000.0
}

#[derive(Debug)]
struct NoSetup;

impl SetupSteps for NoSetup {
    fn run(&mut self, _: SetupStep) -> Result<(), CallError> {
        Ok(())
    }
}

struct ReadOnlyDisplays(MacDisplays);

impl DisplayBackend for ReadOnlyDisplays {
    fn displays(&self) -> Vec<DisplayInfo> {
        self.0.displays()
    }

    fn watch(&mut self, sink: Box<dyn DisplaySink>) {
        self.0.watch(sink);
    }

    fn set_mode(&mut self, _: u32, _: DisplayMode) -> Result<(), CallError> {
        Err(CallError::Unsupported)
    }

    fn create_virtual(&mut self, _: DisplayMode) -> Result<u32, CallError> {
        Err(CallError::Unsupported)
    }

    fn resize_virtual(&mut self, _: u32, _: DisplayMode) -> Result<(), CallError> {
        Err(CallError::Unsupported)
    }

    fn destroy_virtual(&mut self, _: u32) {}

    fn snapshot(&self) -> Arrangement {
        self.0.snapshot()
    }

    fn restore(&mut self, _: &Arrangement) -> Result<(), CallError> {
        Err(CallError::Unsupported)
    }
}
