use std::io::{self, IoSliceMut};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll, ready};

use openremote_host::Network;
use quinn::udp::{RecvMeta, Transmit};
use quinn::{AsyncUdpSocket, Runtime as _, TokioRuntime, UdpPoller};

const VIEWER: IpAddr = IpAddr::V4(Ipv4Addr::new(100, 64, 0, 1));

#[derive(Debug, Default)]
pub(crate) struct Loopback {
    routes: Arc<Routes>,
}

impl Network for Loopback {
    fn bind(&self, address: SocketAddr) -> io::Result<Arc<dyn AsyncUdpSocket>> {
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
        let local = socket.local_addr()?;
        let tailnet = if address.ip().is_unspecified() {
            SocketAddr::new(VIEWER, local.port())
        } else {
            address
        };
        self.routes.add(tailnet, local);
        Ok(Arc::new(Translated {
            inner: TokioRuntime.wrap_udp_socket(socket)?,
            tailnet,
            routes: self.routes.clone(),
        }))
    }
}

#[derive(Debug, Default)]
struct Routes(Mutex<Vec<(SocketAddr, SocketAddr)>>);

impl Routes {
    fn add(&self, tailnet: SocketAddr, local: SocketAddr) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((tailnet, local));
    }

    fn local(&self, tailnet: SocketAddr) -> Option<SocketAddr> {
        let routes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        routes
            .iter()
            .find(|route| route.0 == tailnet)
            .map(|route| route.1)
    }

    fn tailnet(&self, local: SocketAddr) -> Option<SocketAddr> {
        let routes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        routes.iter().find(|route| route.1 == local).map(|route| route.0)
    }
}

#[derive(Debug)]
struct Translated {
    inner: Arc<dyn AsyncUdpSocket>,
    tailnet: SocketAddr,
    routes: Arc<Routes>,
}

impl AsyncUdpSocket for Translated {
    fn create_io_poller(self: Arc<Self>) -> Pin<Box<dyn UdpPoller>> {
        self.inner.clone().create_io_poller()
    }

    fn try_send(&self, transmit: &Transmit<'_>) -> io::Result<()> {
        match self.routes.local(transmit.destination) {
            Some(destination) => self.inner.try_send(&Transmit {
                destination,
                src_ip: None,
                ..*transmit
            }),
            None => Ok(()),
        }
    }

    fn poll_recv(
        &self,
        cx: &mut Context<'_>,
        bufs: &mut [IoSliceMut<'_>],
        meta: &mut [RecvMeta],
    ) -> Poll<io::Result<usize>> {
        let count = ready!(self.inner.poll_recv(cx, bufs, meta))?;
        for received in &mut meta[..count] {
            received.addr = self.routes.tailnet(received.addr).unwrap_or(received.addr);
            received.dst_ip = None;
        }
        Poll::Ready(Ok(count))
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        Ok(self.tailnet)
    }

    fn max_transmit_segments(&self) -> usize {
        self.inner.max_transmit_segments()
    }

    fn max_receive_segments(&self) -> usize {
        self.inner.max_receive_segments()
    }

    fn may_fragment(&self) -> bool {
        self.inner.may_fragment()
    }
}
