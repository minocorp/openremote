use std::{future::Future, io};

use openremote_proto::ipc::{FailedReason, app_message::Msg};
use tokio::io::{AsyncRead, AsyncWrite};

pub trait IpcTransport: Send + Sync {
    type Stream: AsyncRead + AsyncWrite + Send + 'static;
    type Listener: IpcListener<Stream = Self::Stream>;

    fn listen(&self) -> impl Future<Output = io::Result<Self::Listener>> + Send;

    fn connect(&self) -> impl Future<Output = io::Result<Self::Stream>> + Send;
}

pub trait IpcListener: Send {
    type Stream: AsyncRead + AsyncWrite + Send + 'static;
    type Caller: Caller;

    fn accept(&mut self) -> impl Future<Output = io::Result<(Self::Stream, Self::Caller)>> + Send;
}

pub trait Caller: Send + Sync + 'static {
    fn authorize(&self, access: Access) -> impl Future<Output = Result<(), Refusal>> + Send;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Access {
    Observe,
    Manage,
}

impl Access {
    pub(crate) fn of(request: &Msg) -> Self {
        match request {
            Msg::Subscribe(_) | Msg::GetDiagnostics(_) => Self::Observe,
            Msg::SetEnabled(_)
            | Msg::SetHostSettings(_)
            | Msg::DecideApproval(_)
            | Msg::RemoveApprovedDevice(_)
            | Msg::EndSession(_)
            | Msg::RunSetupStep(_) => Self::Manage,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Refusal {
    NotConsoleSession,
    NotAuthorized,
}

impl Refusal {
    pub(crate) fn reason(self) -> FailedReason {
        match self {
            Self::NotConsoleSession => FailedReason::NotConsoleSession,
            Self::NotAuthorized => FailedReason::NotAuthorized,
        }
    }
}

#[cfg(test)]
mod tests {
    use openremote_proto::ipc::{
        DecideApproval, EndSession, GetDiagnostics, RemoveApprovedDevice, RunSetupStep, SetEnabled,
        SetHostSettings, Subscribe,
    };

    use super::*;

    #[test]
    fn reading_requests_need_observe_and_changing_requests_need_manage() {
        let cases = [
            (Msg::Subscribe(Subscribe {}), Access::Observe),
            (Msg::GetDiagnostics(GetDiagnostics {}), Access::Observe),
            (Msg::SetEnabled(SetEnabled { enabled: true }), Access::Manage),
            (Msg::SetHostSettings(SetHostSettings::default()), Access::Manage),
            (Msg::DecideApproval(DecideApproval::default()), Access::Manage),
            (
                Msg::RemoveApprovedDevice(RemoveApprovedDevice::default()),
                Access::Manage,
            ),
            (Msg::EndSession(EndSession {}), Access::Manage),
            (Msg::RunSetupStep(RunSetupStep::default()), Access::Manage),
        ];
        for (request, access) in cases {
            assert_eq!(Access::of(&request), access, "{request:?}");
        }
    }

    #[test]
    fn refusals_become_the_failed_reasons_the_app_classifies() {
        assert_eq!(
            Refusal::NotConsoleSession.reason(),
            FailedReason::NotConsoleSession
        );
        assert_eq!(Refusal::NotAuthorized.reason(), FailedReason::NotAuthorized);
    }
}
