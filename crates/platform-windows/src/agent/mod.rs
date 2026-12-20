mod input;
mod link;
#[cfg(test)]
mod tests;

use std::fmt;

use bytes::Bytes;
use openremote_ipc::{IpcError, Peer};
use openremote_media::{
    AudioBackend, CallError, ClipboardBackend, DisplayBackend, InputBackend, StreamBackend, SystemBackend,
    audio_backend_remote, clipboard_backend_remote, display_backend_remote, input_backend_remote,
    remote::{Endpoint, Handle},
    stream_backend_remote, system_backend_remote,
};
use serde::{Deserialize, Serialize};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    task::JoinHandle,
};

pub use self::input::ServiceInput;
use self::link::PeerLink;

pub struct AgentBackends {
    pub stream: Box<dyn StreamBackend>,
    pub input: Box<dyn InputBackend>,
    pub display: Box<dyn DisplayBackend>,
    pub audio: Box<dyn AudioBackend>,
    pub clipboard: Box<dyn ClipboardBackend>,
    pub system: Box<dyn SystemBackend>,
}

impl fmt::Debug for AgentBackends {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("AgentBackends").finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub struct AgentClients {
    pub stream: stream_backend_remote::Client,
    pub input: ServiceInput,
    pub display: display_backend_remote::Client,
    pub audio: audio_backend_remote::Client,
    pub clipboard: clipboard_backend_remote::Client,
    pub system: system_backend_remote::Client,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Directory {
    stream: Handle,
    input: Handle,
    display: Handle,
    audio: Handle,
    clipboard: Handle,
    system: Handle,
}

const DIRECTORY_REQUEST: &[u8] = &[];

pub async fn serve_agent<S>(stream: S, backends: AgentBackends) -> Result<(), IpcError>
where
    S: AsyncRead + AsyncWrite + Send + 'static,
{
    let (peer, inbox) = Peer::open(stream);
    let endpoint = Endpoint::new(PeerLink::new(peer));
    let directory =
        Bytes::from(postcard::to_stdvec(&export(&endpoint, backends)).map_err(|_| IpcError::Malformed)?);
    inbox
        .serve(move |body| answer(endpoint.clone(), directory.clone(), body))
        .await
}

pub async fn connect_agent<S>(
    stream: S,
    secure_attention: fn() -> Result<(), CallError>,
) -> Result<(AgentClients, JoinHandle<Result<(), IpcError>>), IpcError>
where
    S: AsyncRead + AsyncWrite + Send + 'static,
{
    let (peer, inbox) = Peer::open(stream);
    let reply = peer.call(Bytes::from_static(DIRECTORY_REQUEST)).await?;
    let directory: Directory = postcard::from_bytes(&reply).map_err(|_| IpcError::Malformed)?;
    let endpoint = Endpoint::new(PeerLink::new(peer));
    let clients = import(&endpoint, directory, secure_attention);
    let serving = tokio::spawn(inbox.serve(move |body| serve_blocking(endpoint.clone(), body)));
    Ok((clients, serving))
}

fn export(endpoint: &Endpoint, backends: AgentBackends) -> Directory {
    Directory {
        stream: endpoint.export(stream_backend_remote::servant(backends.stream)),
        input: endpoint.export(input_backend_remote::servant(backends.input)),
        display: endpoint.export(display_backend_remote::servant(backends.display)),
        audio: endpoint.export(audio_backend_remote::servant(backends.audio)),
        clipboard: endpoint.export(clipboard_backend_remote::servant(backends.clipboard)),
        system: endpoint.export(system_backend_remote::servant(backends.system)),
    }
}

fn import(
    endpoint: &Endpoint,
    directory: Directory,
    secure_attention: fn() -> Result<(), CallError>,
) -> AgentClients {
    AgentClients {
        stream: stream_backend_remote::Client::new(endpoint.import(directory.stream)),
        input: ServiceInput::new(
            input_backend_remote::Client::new(endpoint.import(directory.input)),
            secure_attention,
        ),
        display: display_backend_remote::Client::new(endpoint.import(directory.display)),
        audio: audio_backend_remote::Client::new(endpoint.import(directory.audio)),
        clipboard: clipboard_backend_remote::Client::new(endpoint.import(directory.clipboard)),
        system: system_backend_remote::Client::new(endpoint.import(directory.system)),
    }
}

async fn answer(endpoint: Endpoint, directory: Bytes, body: Bytes) -> Bytes {
    if body == DIRECTORY_REQUEST {
        directory
    } else {
        serve_blocking(endpoint, body).await
    }
}

async fn serve_blocking(endpoint: Endpoint, body: Bytes) -> Bytes {
    tokio::task::spawn_blocking(move || Bytes::from(endpoint.serve(&body)))
        .await
        .unwrap_or_default()
}
