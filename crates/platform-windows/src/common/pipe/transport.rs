use std::future::{Future, ready};
use std::io;

use openremote_ipc::IpcTransport;

use super::client::connect_to_service;
use super::policy::{APP_PIPE, agent_pipe};
use super::server::{PipeListener, Required};
use super::stream::PipeStream;
use crate::common::security::{AGENT_PIPE_SDDL, APP_PIPE_SDDL};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AppPipe;

impl IpcTransport for AppPipe {
    type Stream = PipeStream;
    type Listener = PipeListener;

    fn listen(&self) -> impl Future<Output = io::Result<PipeListener>> + Send {
        ready(PipeListener::bind(
            APP_PIPE.to_owned(),
            APP_PIPE_SDDL,
            Required::ActiveConsole,
        ))
    }

    async fn connect(&self) -> io::Result<PipeStream> {
        connect_to_service(APP_PIPE).await.map(PipeStream::client)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentPipe {
    pub session_id: u32,
}

impl IpcTransport for AgentPipe {
    type Stream = PipeStream;
    type Listener = PipeListener;

    fn listen(&self) -> impl Future<Output = io::Result<PipeListener>> + Send {
        ready(PipeListener::bind(
            agent_pipe(self.session_id),
            AGENT_PIPE_SDDL,
            Required::Session(self.session_id),
        ))
    }

    fn connect(&self) -> impl Future<Output = io::Result<PipeStream>> + Send {
        let name = agent_pipe(self.session_id);
        async move { connect_to_service(&name).await.map(PipeStream::client) }
    }
}
