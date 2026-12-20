use std::io;

use openremote_store::StoreError;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("could not start the core runtime: {0}")]
    Runtime(#[source] io::Error),
    #[error("could not load the viewer data: {0}")]
    Store(#[from] StoreError),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SurfaceError {
    #[error("no session has that id")]
    UnknownSession,
    #[error("the presenter could not use the surface: {0}")]
    Presenter(String),
    #[error("the session is no longer running")]
    Closed,
    #[error("the core panicked while handling the surface")]
    Panicked,
}

#[derive(Debug, thiserror::Error)]
pub enum HostControlError {
    #[error("the host is not reachable: {0}")]
    Unreachable(#[source] io::Error),
    #[error("the host connection failed: {0}")]
    Ipc(String),
    #[error("the host could not start: {0}")]
    Start(String),
    #[error("the host was already started")]
    AlreadyStarted,
    #[error("the host stopped")]
    Stopped,
    #[error("the host refused: {0:?}")]
    Refused(Box<openremote_proto::ipc::hostd_message::Msg>),
}
