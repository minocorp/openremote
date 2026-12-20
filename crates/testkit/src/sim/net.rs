use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use parking_lot::Mutex;
use tokio::time::Instant;

use super::link::{Fate, Link, LinkStats};
use super::profile::PathProfile;
use super::rng::SplitMix64;
use super::socket::{Datagram, Inbox, SimSocket};

const VIEWER: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(100, 64, 0, 1)), 50_000);
const HOST: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(100, 64, 0, 2)), 41_900);

#[derive(Debug, Clone)]
pub struct SimNet {
    core: Arc<NetCore>,
}

#[derive(Debug)]
pub(crate) struct NetCore {
    epoch: Instant,
    routes: Mutex<Routes>,
}

#[derive(Debug)]
struct Routes {
    seed: u64,
    default_path: PathProfile,
    inboxes: BTreeMap<SocketAddr, Arc<Inbox>>,
    links: BTreeMap<(SocketAddr, SocketAddr), Link>,
    sequence: u64,
}

impl SimNet {
    pub fn new(seed: u64, default_path: PathProfile) -> Self {
        let routes = Routes {
            seed,
            default_path,
            inboxes: BTreeMap::new(),
            links: BTreeMap::new(),
            sequence: 0,
        };
        Self {
            core: Arc::new(NetCore {
                epoch: Instant::now(),
                routes: Mutex::new(routes),
            }),
        }
    }

    pub fn bind(&self, addr: SocketAddr) -> Arc<SimSocket> {
        let inbox = Arc::new(Inbox::default());
        self.core.routes.lock().inboxes.insert(addr, Arc::clone(&inbox));
        Arc::new(SimSocket::new(addr, Arc::clone(&self.core), inbox))
    }

    pub fn set_path(&self, from: SocketAddr, to: SocketAddr, path: PathProfile) {
        self.core.routes.lock().link(from, to).switch(path);
    }

    pub fn set_path_between(&self, a: SocketAddr, b: SocketAddr, path: PathProfile) {
        self.set_path(a, b, path);
        self.set_path(b, a, path);
    }

    pub fn stats(&self, from: SocketAddr, to: SocketAddr) -> LinkStats {
        self.core
            .routes
            .lock()
            .links
            .get(&(from, to))
            .map_or_default(Link::stats)
    }
}

impl NetCore {
    pub(crate) fn now_us(&self) -> u64 {
        u64::try_from(self.epoch.elapsed().as_micros()).unwrap_or(u64::MAX)
    }

    pub(crate) fn instant_at(&self, at_us: u64) -> Instant {
        self.epoch + Duration::from_micros(at_us)
    }

    pub(crate) fn transmit(&self, from: SocketAddr, to: SocketAddr, contents: &[u8]) {
        let now_us = self.now_us();
        let delivery = self.routes.lock().route(now_us, from, to, contents.len());
        if let Some((inbox, arrives_us, sequence)) = delivery {
            inbox.push(Datagram {
                arrives_us,
                sequence,
                from,
                bytes: Bytes::copy_from_slice(contents),
            });
        }
    }
}

impl Routes {
    fn link(&mut self, from: SocketAddr, to: SocketAddr) -> &mut Link {
        let seed = link_seed(self.seed, from, to);
        let path = self.default_path;
        self.links
            .entry((from, to))
            .or_insert_with(|| Link::new(path, seed))
    }

    fn route(
        &mut self,
        now_us: u64,
        from: SocketAddr,
        to: SocketAddr,
        len: usize,
    ) -> Option<(Arc<Inbox>, u64, u64)> {
        let inbox = Arc::clone(self.inboxes.get(&to)?);
        let Fate::Arrives(arrives_us) = self.link(from, to).transmit(now_us, len) else {
            return None;
        };
        self.sequence += 1;
        Some((inbox, arrives_us, self.sequence))
    }
}

fn link_seed(seed: u64, from: SocketAddr, to: SocketAddr) -> u64 {
    endpoint_bytes(from)
        .chain(endpoint_bytes(to))
        .fold(seed, |state, byte| {
            SplitMix64::new(state ^ u64::from(byte)).next_u64()
        })
}

fn endpoint_bytes(addr: SocketAddr) -> impl Iterator<Item = u8> {
    let ip = match addr.ip() {
        IpAddr::V4(ip) => ip.to_ipv6_mapped().octets(),
        IpAddr::V6(ip) => ip.octets(),
    };
    ip.into_iter().chain(addr.port().to_be_bytes())
}

#[derive(Debug, Clone)]
pub struct SimPair {
    pub net: SimNet,
    pub viewer: Arc<SimSocket>,
    pub host: Arc<SimSocket>,
}

impl SimPair {
    pub fn new(seed: u64, path: PathProfile) -> Self {
        let net = SimNet::new(seed, path);
        let viewer = net.bind(VIEWER);
        let host = net.bind(HOST);
        Self { net, viewer, host }
    }

    pub fn switch_path(&self, path: PathProfile) {
        self.net
            .set_path_between(self.viewer.addr(), self.host.addr(), path);
    }

    pub fn viewer_to_host(&self) -> LinkStats {
        self.net.stats(self.viewer.addr(), self.host.addr())
    }

    pub fn host_to_viewer(&self) -> LinkStats {
        self.net.stats(self.host.addr(), self.viewer.addr())
    }
}
