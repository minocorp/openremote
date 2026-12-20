use std::{future::Future, io};

use openremote_ipc::{Access, Caller, IpcListener};

#[derive(Debug, thiserror::Error)]
#[error("the agent process exited with code {0:#010x} before it connected")]
struct ExitedBeforeConnecting(u32);

pub(crate) async fn connected_agent<L: IpcListener>(
    listener: &mut L,
    exited: impl Future<Output = io::Result<u32>>,
) -> io::Result<L::Stream> {
    tokio::select! {
        biased;
        code = exited => Err(io::Error::other(ExitedBeforeConnecting(code?))),
        stream = authorized_agent(listener) => stream,
    }
}

async fn authorized_agent<L: IpcListener>(listener: &mut L) -> io::Result<L::Stream> {
    let (stream, caller) = listener.accept().await?;
    caller
        .authorize(Access::Manage)
        .await
        .map_err(|_| io::Error::from(io::ErrorKind::PermissionDenied))?;
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use std::{
        future::{pending, ready},
        pin::pin,
        task::Poll,
    };

    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        sync::oneshot,
    };

    use super::*;
    use crate::serve::fakes::{Doorway, Grant, knock};

    fn exited_with(error: &io::Error) -> Option<u32> {
        error
            .get_ref()?
            .downcast_ref::<ExitedBeforeConnecting>()
            .map(|exited| exited.0)
    }

    #[tokio::test]
    async fn an_agent_process_that_exits_before_connecting_is_reported_at_once_with_its_exit_code() {
        let (_door, mut doorway) = Doorway::open();
        let (exit, exited) = oneshot::channel();
        let mut waiting = pin!(connected_agent(&mut doorway, async { Ok(exited.await.unwrap()) }));
        assert!(futures::poll!(&mut waiting).is_pending());
        exit.send(0xC000_0135).unwrap();
        let Poll::Ready(Err(error)) = futures::poll!(&mut waiting) else {
            panic!("the exit was not reported at once");
        };
        assert_eq!(exited_with(&error), Some(0xC000_0135));
        assert_eq!(
            error.to_string(),
            "the agent process exited with code 0xc0000135 before it connected"
        );
    }

    #[tokio::test]
    async fn an_agent_that_connects_is_handed_over_while_its_process_runs() {
        let (door, mut doorway) = Doorway::open();
        let mut agent = knock(&door, Grant::Manage);
        let mut service = connected_agent(&mut doorway, pending()).await.unwrap();
        agent.write_all(b"ready").await.unwrap();
        let mut heard = [0; 5];
        service.read_exact(&mut heard).await.unwrap();
        assert_eq!(&heard, b"ready");
    }

    #[tokio::test]
    async fn a_process_that_is_not_the_service_agent_is_refused() {
        let (door, mut doorway) = Doorway::open();
        let _impostor = knock(&door, Grant::Observe);
        let error = connected_agent(&mut doorway, pending()).await.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    }

    #[tokio::test]
    async fn an_agent_whose_process_already_exited_is_not_handed_over() {
        let (door, mut doorway) = Doorway::open();
        let _agent = knock(&door, Grant::Manage);
        let error = connected_agent(&mut doorway, ready(Ok(1))).await.unwrap_err();
        assert_eq!(exited_with(&error), Some(1));
    }

    #[tokio::test]
    async fn an_exit_that_cannot_be_watched_ends_the_wait_with_that_failure() {
        let (_door, mut doorway) = Doorway::open();
        let unwatched = ready(Err(io::Error::other("the process handle is gone")));
        let Poll::Ready(Err(error)) = futures::poll!(pin!(connected_agent(&mut doorway, unwatched))) else {
            panic!("a failed watch did not end the wait");
        };
        assert_eq!(exited_with(&error), None);
        assert_eq!(error.to_string(), "the process handle is gone");
    }
}
