use std::fmt;
use std::future::Future;
use std::io;
use std::pin::Pin;

use tokio::io::{AsyncRead, AsyncWrite};

pub trait LocalApiStream: AsyncRead + AsyncWrite + Send + Unpin {}

impl<T: AsyncRead + AsyncWrite + Send + Unpin> LocalApiStream for T {}

pub struct LocalApiConnection {
    pub stream: Box<dyn LocalApiStream>,
    pub token: Option<String>,
}

impl fmt::Debug for LocalApiConnection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LocalApiConnection")
            .field("token", &self.token.is_some())
            .finish_non_exhaustive()
    }
}

pub type ConnectFuture<'a> = Pin<Box<dyn Future<Output = io::Result<LocalApiConnection>> + Send + 'a>>;

pub trait LocalApiConnector: Send + Sync {
    fn connect(&self) -> ConnectFuture<'_>;
}
