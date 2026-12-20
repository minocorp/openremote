use std::{process::ExitCode, time::Duration};

use openremote_ipc::IpcTransport;
use openremote_platform_windows::{
    AgentPipe, WindowsPaths, agent_backends, current_session, serve_agent, service_log_dir,
    session_user_languages,
};
use openremote_store::Paths;
use openremote_text::{Language, preferred_language};

use super::logging;
use crate::{error::HostdError, indicator::indicator_text};

const LOG_STEM: &str = "agent";
const SHUTDOWN_GRACE: Duration = Duration::from_secs(3);

pub(super) fn run() -> ExitCode {
    match serve() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "the OpenRemote agent stopped");
            ExitCode::FAILURE
        }
    }
}

fn serve() -> Result<(), HostdError> {
    let paths = WindowsPaths::from_env().map_err(HostdError::platform)?;
    logging::init(&service_log_dir(&paths), LOG_STEM);
    let session = current_session().map_err(HostdError::platform)?;
    let language = session_language(session);
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    let served = {
        let _context = runtime.enter();
        agent_backends(paths.cache(), indicator_text(language))
            .map_err(HostdError::platform)
            .and_then(|backends| {
                runtime.block_on(async {
                    let service = AgentPipe { session_id: session }.connect().await?;
                    Ok(serve_agent(service, backends).await?)
                })
            })
    };
    runtime.shutdown_timeout(SHUTDOWN_GRACE);
    served
}

fn session_language(session: u32) -> Language {
    let languages = session_user_languages(session)
        .inspect_err(|error| tracing::warn!(%error, "the session user's languages are unknown"))
        .unwrap_or_default();
    preferred_language(languages.iter().map(String::as_str))
}
