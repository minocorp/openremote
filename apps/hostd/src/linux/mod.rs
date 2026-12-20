mod approval_bus;
mod approval_text;
mod approvals;
mod downloads;
mod logging;
mod notify;
mod setup;

use std::{path::PathBuf, process::ExitCode, sync::Arc, time::Duration};

use openremote_host::{HostPlatform, Runtime, SystemNetwork};
use openremote_ipc::IpcTransport;
use openremote_media::Clock;
use openremote_platform_linux::{
    FileSecretStore, HostBackends, HostOptions, LinuxPaths, TailscaledSocket, UnixSocketTransport,
    monotonic_us, open_host, open_system_host,
};
use openremote_proto::wire::Os;
use openremote_store::{Paths, SecretStore};
use openremote_text::locale_language;
use tokio::signal::unix::{SignalKind, signal};

use self::{approval_bus::notify_approvals, approval_text::approval_text, notify::State, setup::Setup};
use crate::{
    command::{Command, USAGE},
    error::HostdError,
    indicator::indicator_text,
    serve::serve_app,
};

const SHUTDOWN_GRACE: Duration = Duration::from_secs(3);
const HOSTNAME: &str = "/proc/sys/kernel/hostname";
const FALLBACK_NAME: &str = "Linux";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    User,
    System,
}

pub(crate) fn run(command: Command) -> ExitCode {
    let mode = match command {
        Command::UserDaemon => Mode::User,
        Command::SystemDaemon => Mode::System,
        Command::Service | Command::Agent => return ExitCode::from(USAGE),
    };
    logging::init();
    match daemon(mode) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "openremote-hostd stopped");
            ExitCode::FAILURE
        }
    }
}

fn daemon(mode: Mode) -> Result<(), HostdError> {
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    let served = {
        let _context = runtime.enter();
        open(mode).and_then(|(platform, transport)| runtime.block_on(serve(platform, transport, mode)))
    };
    runtime.shutdown_timeout(SHUTDOWN_GRACE);
    served
}

fn open(mode: Mode) -> Result<(HostPlatform, UnixSocketTransport), HostdError> {
    match mode {
        Mode::User => open_user(),
        Mode::System => Ok(open_system()),
    }
}

fn open_user() -> Result<(HostPlatform, UnixSocketTransport), HostdError> {
    let paths = LinuxPaths::user().map_err(HostdError::platform)?;
    let transport = UnixSocketTransport::user().map_err(HostdError::platform)?;
    let secrets: Arc<dyn SecretStore> = Arc::new(FileSecretStore::new(paths.secrets_dir()));
    let backends = open_host(HostOptions {
        secrets: Arc::clone(&secrets),
        cache_dir: paths.cache().to_owned(),
        indicator: indicator_text(locale_language(environment)),
    });
    let downloads = downloads::from_environment(environment);
    Ok((platform(backends, paths, secrets, downloads), transport))
}

fn open_system() -> (HostPlatform, UnixSocketTransport) {
    let paths = LinuxPaths::system();
    let secrets = Arc::new(FileSecretStore::new(paths.secrets_dir()));
    let backends = open_system_host(paths.cache());
    (
        platform(backends, paths, secrets, None),
        UnixSocketTransport::system(),
    )
}

fn platform(
    backends: HostBackends,
    paths: LinuxPaths,
    secrets: Arc<dyn SecretStore>,
    downloads: Option<PathBuf>,
) -> HostPlatform {
    HostPlatform {
        stream: backends.stream,
        input: backends.input,
        displays: backends.displays,
        audio: backends.audio,
        clipboard: backends.clipboard,
        system: backends.system,
        setup: Box::new(Setup(backends.setup)),
        local_api: Arc::new(TailscaledSocket::new()),
        network: Arc::new(SystemNetwork),
        clock: Clock::new(monotonic_us),
        paths: Arc::new(paths),
        secrets,
        downloads,
        device_name: device_name(),
        device_os: Os::Linux,
        backend: backends.backend,
        unsupported: backends.unsupported,
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
    }
}

async fn serve(platform: HostPlatform, transport: UnixSocketTransport, mode: Mode) -> Result<(), HostdError> {
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let listener = transport.listen().await?;
    let host = Runtime::start(platform)?;
    let approvals = (mode == Mode::User).then(|| {
        let mut updates = host.subscribe();
        let current = updates.snapshot();
        tokio::spawn(notify_approvals(
            current,
            updates,
            approval_text(locale_language(environment)),
        ))
    });
    notify::announce(State::Ready);
    let outcome = tokio::select! {
        error = serve_app(listener, &host) => Err(HostdError::from(error)),
        _ = terminate.recv() => Ok(()),
        _ = interrupt.recv() => Ok(()),
    };
    notify::announce(State::Stopping);
    if let Some(approvals) = approvals {
        approvals.abort();
    }
    host.shutdown().await;
    outcome
}

fn environment(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn device_name() -> String {
    std::fs::read_to_string(HOSTNAME)
        .ok()
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| FALLBACK_NAME.to_owned())
}
