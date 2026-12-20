use std::collections::BTreeMap;
use std::fmt;
use std::io::{self, IoSliceMut};
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

use bytes::Bytes;
use parking_lot::Mutex;
use quinn::udp::{RecvMeta, Transmit};
use quinn::{AsyncUdpSocket, UdpPoller};
use tokio::time::{Sleep, sleep_until};

use super::net::NetCore;

pub struct SimSocket {
    addr: SocketAddr,
    net: Arc<NetCore>,
    inbox: Arc<Inbox>,
}

impl SimSocket {
    pub(crate) const fn new(addr: SocketAddr, net: Arc<NetCore>, inbox: Arc<Inbox>) -> Self {
        Self { addr, net, inbox }
    }

    pub const fn addr(&self) -> SocketAddr {
        self.addr
    }
}

impl fmt::Debug for SimSocket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SimSocket")
            .field("addr", &self.addr)
            .finish_non_exhaustive()
    }
}

impl AsyncUdpSocket for SimSocket {
    fn create_io_poller(self: Arc<Self>) -> Pin<Box<dyn UdpPoller>> {
        Box::pin(AlwaysWritable)
    }

    fn try_send(&self, transmit: &Transmit<'_>) -> io::Result<()> {
        self.net
            .transmit(self.addr, transmit.destination, transmit.contents);
        Ok(())
    }

    fn poll_recv(
        &self,
        cx: &mut Context<'_>,
        bufs: &mut [IoSliceMut<'_>],
        meta: &mut [RecvMeta],
    ) -> Poll<io::Result<usize>> {
        let now_us = self.net.now_us();
        let mut queue = self.inbox.queue.lock();
        let received = queue.take_due(now_us, self.addr, bufs, meta);
        if received > 0 {
            return Poll::Ready(Ok(received));
        }
        queue.wake_at_next_arrival(cx, &self.net);
        Poll::Pending
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        Ok(self.addr)
    }

    fn may_fragment(&self) -> bool {
        false
    }
}

#[derive(Debug)]
struct AlwaysWritable;

impl UdpPoller for AlwaysWritable {
    fn poll_writable(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

#[derive(Debug)]
pub(crate) struct Datagram {
    pub(crate) arrives_us: u64,
    pub(crate) sequence: u64,
    pub(crate) from: SocketAddr,
    pub(crate) bytes: Bytes,
}

#[derive(Debug, Default)]
pub(crate) struct Inbox {
    queue: Mutex<Queue>,
}

#[derive(Debug, Default)]
struct Queue {
    waiting: BTreeMap<(u64, u64), (SocketAddr, Bytes)>,
    waker: Option<Waker>,
    timer: Option<Pin<Box<Sleep>>>,
}

impl Inbox {
    pub(crate) fn push(&self, datagram: Datagram) {
        let waker = {
            let mut queue = self.queue.lock();
            queue.waiting.insert(
                (datagram.arrives_us, datagram.sequence),
                (datagram.from, datagram.bytes),
            );
            queue.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

impl Queue {
    fn take_due(
        &mut self,
        now_us: u64,
        local: SocketAddr,
        bufs: &mut [IoSliceMut<'_>],
        meta: &mut [RecvMeta],
    ) -> usize {
        let mut received = 0;
        for (buf, slot) in bufs.iter_mut().zip(meta.iter_mut()) {
            let Some(entry) = self.waiting.first_entry() else {
                break;
            };
            if entry.key().0 > now_us {
                break;
            }
            let (from, bytes) = entry.remove();
            let len = bytes.len().min(buf.len());
            buf[..len].copy_from_slice(&bytes[..len]);
            *slot = RecvMeta {
                addr: from,
                len,
                stride: len,
                dst_ip: Some(local.ip()),
                ..RecvMeta::default()
            };
            received += 1;
        }
        received
    }

    fn wake_at_next_arrival(&mut self, cx: &mut Context<'_>, net: &NetCore) {
        self.waker = Some(cx.waker().clone());
        let Some(&(arrives_us, _)) = self.waiting.keys().next() else {
            return;
        };
        let deadline = net.instant_at(arrives_us);
        let timer = self.timer.get_or_insert_with(|| Box::pin(sleep_until(deadline)));
        timer.as_mut().reset(deadline);
        if timer.as_mut().poll(cx).is_ready() {
            cx.waker().wake_by_ref();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::future::poll_fn;
    use std::net::{IpAddr, Ipv4Addr};
    use std::time::Duration;

    use tokio::time::{Instant, timeout};

    use super::*;
    use crate::sim::{MAX_UDP_PAYLOAD, PathProfile, RateLimit, SimPair};

    fn send(from: &SimSocket, to: SocketAddr, contents: &[u8]) {
        let transmit = Transmit {
            destination: to,
            ecn: None,
            contents,
            segment_size: None,
            src_ip: None,
        };
        from.try_send(&transmit).unwrap();
    }

    async fn receive(socket: &SimSocket) -> (SocketAddr, Vec<u8>) {
        let mut buf = [0; 2_048];
        let mut meta = [RecvMeta::default()];
        let received = poll_fn(|cx| socket.poll_recv(cx, &mut [IoSliceMut::new(&mut buf)], &mut meta))
            .await
            .unwrap();
        assert_eq!(received, 1);
        (meta[0].addr, buf[..meta[0].len].to_vec())
    }

    async fn nothing_arrives(socket: &SimSocket) -> bool {
        timeout(Duration::from_secs(5), receive(socket)).await.is_err()
    }

    fn one_way(latency_ms: u64) -> PathProfile {
        PathProfile {
            latency_us: latency_ms * 1_000,
            ..PathProfile::IDEAL
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_datagram_crosses_the_pair_after_the_one_way_latency() {
        let sim = SimPair::new(1, one_way(15));
        let sent_at = Instant::now();
        send(&sim.viewer, sim.host.addr(), b"hello");
        assert_eq!(receive(&sim.host).await, (sim.viewer.addr(), b"hello".to_vec()));
        assert_eq!(sent_at.elapsed(), Duration::from_millis(15));
        assert_eq!(sim.viewer_to_host().delivered, 1);
    }

    #[tokio::test(start_paused = true)]
    async fn datagrams_sent_together_arrive_in_send_order() {
        let sim = SimPair::new(1, one_way(5));
        for index in 0..10_u8 {
            send(&sim.host, sim.viewer.addr(), &[index]);
        }
        for index in 0..10_u8 {
            assert_eq!(receive(&sim.viewer).await.1, vec![index]);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn datagrams_to_an_unbound_address_vanish() {
        let sim = SimPair::new(1, PathProfile::IDEAL);
        let nowhere = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(100, 64, 0, 9)), 41_900);
        send(&sim.viewer, nowhere, b"lost");
        assert!(nothing_arrives(&sim.host).await);
        assert_eq!(sim.net.stats(sim.viewer.addr(), nowhere).sent, 0);
    }

    #[tokio::test(start_paused = true)]
    async fn oversized_datagrams_never_arrive() {
        let sim = SimPair::new(1, PathProfile::IDEAL);
        send(&sim.viewer, sim.host.addr(), &[0; MAX_UDP_PAYLOAD + 1]);
        assert!(nothing_arrives(&sim.host).await);
        assert_eq!(sim.viewer_to_host().oversized, 1);
    }

    #[tokio::test(start_paused = true)]
    async fn switching_the_path_mid_run_changes_the_delay_the_receiver_sees() {
        let sim = SimPair::new(1, one_way(40));
        let sent_at = Instant::now();
        send(&sim.viewer, sim.host.addr(), b"relayed");
        receive(&sim.host).await;
        assert_eq!(sent_at.elapsed(), Duration::from_millis(40));
        sim.switch_path(one_way(2));
        let sent_at = Instant::now();
        send(&sim.host, sim.viewer.addr(), b"direct");
        receive(&sim.viewer).await;
        assert_eq!(sent_at.elapsed(), Duration::from_millis(2));
    }

    #[tokio::test(start_paused = true)]
    async fn a_capped_pair_delivers_no_faster_than_its_rate() {
        let rate = RateLimit {
            bits_per_second: 1_000_000,
            burst_bytes: 1_000,
            queue_bytes: 64 * 1_024,
        };
        let sim = SimPair::new(
            1,
            PathProfile {
                rate: Some(rate),
                ..PathProfile::IDEAL
            },
        );
        let sent_at = Instant::now();
        for _ in 0..10 {
            send(&sim.host, sim.viewer.addr(), &[7; 1_000]);
        }
        for _ in 0..10 {
            receive(&sim.viewer).await;
        }
        assert_eq!(sent_at.elapsed(), Duration::from_millis(72));
    }

    #[tokio::test(start_paused = true)]
    async fn rebinding_an_address_hands_its_traffic_to_the_new_socket() {
        let sim = SimPair::new(1, PathProfile::IDEAL);
        let restarted = sim.net.bind(sim.host.addr());
        send(&sim.viewer, sim.host.addr(), b"again");
        assert_eq!(receive(&restarted).await.1, b"again".to_vec());
        assert!(nothing_arrives(&sim.host).await);
    }
}
