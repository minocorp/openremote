use std::future::Future;
use std::io;
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::pin::Pin;
use std::sync::Arc;

use quinn::{AsyncUdpSocket, Endpoint, Runtime as _, ServerConfig, TokioRuntime};

use crate::endpoint_config;

pub type ResolveFuture<'a> = Pin<Box<dyn Future<Output = io::Result<Vec<IpAddr>>> + Send + 'a>>;

pub trait Network: Send + Sync {
    fn bind(&self, address: SocketAddr) -> io::Result<Arc<dyn AsyncUdpSocket>>;

    fn rng_seed(&self) -> Option<[u8; 32]> {
        None
    }

    fn resolve<'a>(&'a self, name: &'a str) -> ResolveFuture<'a> {
        Box::pin(async move {
            let found = tokio::net::lookup_host((name, 0)).await?;
            Ok(found.map(|address| address.ip()).collect())
        })
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SystemNetwork;

impl Network for SystemNetwork {
    fn bind(&self, address: SocketAddr) -> io::Result<Arc<dyn AsyncUdpSocket>> {
        TokioRuntime.wrap_udp_socket(UdpSocket::bind(address)?)
    }
}

pub fn endpoint(
    network: &dyn Network,
    address: SocketAddr,
    server: Option<ServerConfig>,
) -> io::Result<Endpoint> {
    Endpoint::new_with_abstract_socket(
        endpoint_config(network.rng_seed()),
        server,
        network.bind(address)?,
        Arc::new(TokioRuntime),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_system_resolver_returns_an_address_literal_without_asking_dns() {
        let found = SystemNetwork.resolve("100.64.0.1").await.unwrap();
        assert_eq!(found, ["100.64.0.1".parse::<IpAddr>().unwrap()]);
    }
}
