use std::{process::ExitCode, sync::Arc, time::Duration};

use openremote_host::{HostPlatform, Runtime, SetupSteps, SystemNetwork};
use openremote_ipc::IpcTransport;
use openremote_media::{CallError, Clock};
use openremote_platform_windows::{
    AppPipe, HostKeyStore, TailscalePipe, WindowsPaths, active_console_session, monotonic_us, service_log_dir,
};
use openremote_proto::{
    ipc::{Backend, SetupStep},
    wire::Os,
};
use openremote_store::Paths;
use tokio::sync::{mpsc, watch};
use windows_service::{
    service::{
        ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus, ServiceType,
        SessionChangeParam, SessionChangeReason,
    },
    service_control_handler::{self, ServiceControlHandlerResult, ServiceStatusHandle},
    service_dispatcher,
};

use super::{
    agents::{self, AgentEvent},
    logging,
};
use crate::{error::HostdError, relay::Relay, serve::serve_app, supervisor::Event};

const SERVICE_NAME: &str = "OpenRemote";
const LOG_STEM: &str = "service";
const SECRETS: &str = "secrets";
const FALLBACK_NAME: &str = "Windows";
const STOP_WAIT: Duration = Duration::from_secs(20);
const SHUTDOWN_GRACE: Duration = Duration::from_secs(3);
const FAILED: ServiceExitCode = ServiceExitCode::ServiceSpecific(1);

pub(super) fn run() -> ExitCode {
    match service_dispatcher::start(SERVICE_NAME, service_main) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

extern "system" fn service_main(_argument_count: u32, _arguments: *mut *mut u16) {
    if let Err(error) = run_service() {
        tracing::error!(%error, "the OpenRemote service stopped");
    }
}

fn run_service() -> Result<(), HostdError> {
    let paths = WindowsPaths::from_env().map_err(HostdError::platform)?;
    logging::init(&service_log_dir(&paths), LOG_STEM);
    let (stop, stopping) = watch::channel(false);
    let (sessions, session_changes) = mpsc::unbounded_channel();
    sessions.send(Event::Console(active_console_session())).ok();
    let status = service_control_handler::register(SERVICE_NAME, move |control| {
        handle_control(control, &stop, &sessions)
    })
    .map_err(HostdError::platform)?;
    report(status, running());
    let served = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(HostdError::from)
        .and_then(|runtime| {
            let served = runtime.block_on(serve(paths, stopping, session_changes, status));
            runtime.shutdown_timeout(SHUTDOWN_GRACE);
            served
        });
    report(
        status,
        stopped(served.as_ref().map_or(FAILED, |()| ServiceExitCode::NO_ERROR)),
    );
    served
}

fn handle_control(
    control: ServiceControl,
    stop: &watch::Sender<bool>,
    sessions: &mpsc::UnboundedSender<AgentEvent>,
) -> ServiceControlHandlerResult {
    match control {
        ServiceControl::Stop | ServiceControl::Preshutdown | ServiceControl::Shutdown => {
            stop.send_replace(true);
            ServiceControlHandlerResult::NoError
        }
        ServiceControl::SessionChange(change) => {
            if let Some(event) = agent_event(&change) {
                sessions.send(event).ok();
            }
            ServiceControlHandlerResult::NoError
        }
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        _ => ServiceControlHandlerResult::NotImplemented,
    }
}

fn agent_event(change: &SessionChangeParam) -> Option<AgentEvent> {
    match change.reason {
        SessionChangeReason::ConsoleConnect => Some(Event::Console(active_console_session())),
        SessionChangeReason::SessionLogon | SessionChangeReason::SessionLogoff => {
            Some(Event::SignedInOrOut {
                session: change.notification.session_id,
            })
        }
        _ => None,
    }
}

async fn serve(
    paths: WindowsPaths,
    mut stopping: watch::Receiver<bool>,
    session_changes: mpsc::UnboundedReceiver<AgentEvent>,
    status: ServiceStatusHandle,
) -> Result<(), HostdError> {
    let relay = Relay::new();
    let program = std::env::current_exe()?;
    let supervision = tokio::spawn(agents::supervise(relay.clone(), program, session_changes));
    let host_stopping = stopping.clone();
    let served = tokio::select! {
        () = relay.until_first_agent() => serve_host(&paths, &relay, host_stopping, status).await,
        _ = stopping.wait_for(|stop| *stop) => Ok(()),
    };
    supervision.abort();
    served
}

async fn serve_host(
    paths: &WindowsPaths,
    relay: &Relay,
    mut stopping: watch::Receiver<bool>,
    status: ServiceStatusHandle,
) -> Result<(), HostdError> {
    let listener = AppPipe.listen().await?;
    let host = Runtime::start(platform(paths, relay))?;
    let served = tokio::select! {
        error = serve_app(listener, &host) => Err(HostdError::from(error)),
        _ = stopping.wait_for(|stop| *stop) => Ok(()),
    };
    report(status, stop_pending());
    host.shutdown().await;
    served
}

fn platform(paths: &WindowsPaths, relay: &Relay) -> HostPlatform {
    let backends = relay.backends();
    HostPlatform {
        stream: backends.stream,
        input: backends.input,
        displays: backends.displays,
        audio: backends.audio,
        clipboard: backends.clipboard,
        system: backends.system,
        setup: Box::new(NoSetupSteps),
        local_api: Arc::new(TailscalePipe),
        network: Arc::new(SystemNetwork),
        clock: Clock::new(monotonic_us),
        paths: Arc::new(paths.clone()),
        secrets: Arc::new(HostKeyStore::new(paths.host_data().join(SECRETS))),
        downloads: None,
        device_name: device_name(),
        device_os: Os::Windows,
        backend: Backend::Windows,
        unsupported: None,
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
    }
}

struct NoSetupSteps;

impl SetupSteps for NoSetupSteps {
    fn run(&mut self, _step: SetupStep) -> Result<(), CallError> {
        Err(CallError::Unsupported)
    }
}

fn device_name() -> String {
    std::env::var("COMPUTERNAME")
        .ok()
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| FALLBACK_NAME.to_owned())
}

fn report(status: ServiceStatusHandle, state: ServiceStatus) {
    if let Err(error) = status.set_service_status(state) {
        tracing::warn!(%error, "the service control manager was not told the service state");
    }
}

fn running() -> ServiceStatus {
    ServiceStatus {
        controls_accepted: ServiceControlAccept::STOP
            | ServiceControlAccept::PRESHUTDOWN
            | ServiceControlAccept::SESSION_CHANGE,
        ..status_of(ServiceState::Running)
    }
}

fn stop_pending() -> ServiceStatus {
    ServiceStatus {
        checkpoint: 1,
        wait_hint: STOP_WAIT,
        ..status_of(ServiceState::StopPending)
    }
}

fn stopped(exit_code: ServiceExitCode) -> ServiceStatus {
    ServiceStatus {
        exit_code,
        ..status_of(ServiceState::Stopped)
    }
}

fn status_of(current_state: ServiceState) -> ServiceStatus {
    ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state,
        controls_accepted: ServiceControlAccept::empty(),
        exit_code: ServiceExitCode::NO_ERROR,
        checkpoint: 0,
        wait_hint: Duration::ZERO,
        process_id: None,
    }
}
