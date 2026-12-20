#![allow(clippy::unwrap_used)]

use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use openremote_proto::datagram::{HostDatagram, HostPayload, TimeReply, TimeRequest, ViewerDatagram};
use openremote_proto::wire::{ClientMessage, Goodbye, InputEvent, client_message::Msg};
use openremote_transport::{
    Alpn, Channel, ConnectError, Identity, MAJOR, accept_bi, accept_uni, biometric_exporter, client_config,
    congestion_link, connect, endpoint_config, handshake, negotiated_alpn, open_bi, open_uni,
    peer_certificate, server_config, server_tls,
};
use quinn::{Connection, Endpoint, TokioRuntime};

struct Peer {
    identity: Identity,
    certificate: Vec<u8>,
}

fn peer(name: &str) -> Peer {
    let certified = rcgen::generate_simple_self_signed(vec![name.to_owned()]).unwrap();
    let certificate = certified.cert.der().to_vec();
    Peer {
        identity: Identity::new(certificate.clone(), certified.signing_key.serialize_der()),
        certificate,
    }
}

fn bind(seed: u8, server: Option<quinn::ServerConfig>) -> Endpoint {
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    Endpoint::new(
        endpoint_config(Some([seed; 32])),
        server,
        socket,
        Arc::new(TokioRuntime),
    )
    .unwrap()
}

fn host_endpoint(host: &Peer) -> Endpoint {
    let tls = server_tls(&host.identity).unwrap();
    bind(1, Some(server_config(&tls, 10_000_000)))
}

async fn accept_one(host: &Endpoint) -> Result<Connection, ConnectError> {
    handshake(host.accept().await.unwrap().accept()?).await
}

async fn dial(
    host: &Endpoint,
    viewer: &Peer,
    pinned: Vec<u8>,
    alpn: Alpn,
) -> Result<Connection, ConnectError> {
    let pin = Arc::new(move |der: &[u8]| der == pinned.as_slice());
    let config = client_config(&viewer.identity, pin, alpn, 10_000_000).unwrap();
    connect(&bind(2, None), config, host.local_addr().unwrap()).await
}

fn goodbye() -> ClientMessage {
    ClientMessage {
        msg: Some(Msg::Goodbye(Goodbye {})),
    }
}

#[tokio::test]
async fn a_framed_message_and_a_datagram_cross_a_loopback_connection() {
    let host = peer("mac-mini.example.com");
    let viewer = peer("alice-laptop.example.com");
    let endpoint = host_endpoint(&host);
    let (served, dialed) = tokio::join!(
        accept_one(&endpoint),
        dial(&endpoint, &viewer, host.certificate.clone(), Alpn::CURRENT)
    );
    let (served, dialed) = (served.unwrap(), dialed.unwrap());

    assert_eq!(peer_certificate(&served), Some(viewer.certificate.clone()));
    assert_eq!(peer_certificate(&dialed), Some(host.certificate.clone()));
    assert_eq!(negotiated_alpn(&served), Some(Alpn::Session(MAJOR)));
    assert_eq!(negotiated_alpn(&dialed), Some(Alpn::Session(MAJOR)));
    assert_eq!(
        biometric_exporter(&served).unwrap(),
        biometric_exporter(&dialed).unwrap()
    );
    assert!(dialed.max_datagram_size().unwrap() <= 1232);

    let (mut control, _) = open_bi(&dialed, Channel::Control).await.unwrap();
    control.send(&goodbye()).await.unwrap();
    control.send(&goodbye()).await.unwrap();
    control.finish().unwrap();
    let mut input = open_uni(&dialed, Channel::Input).await.unwrap();
    input
        .send(&InputEvent {
            seq: 9,
            ..InputEvent::default()
        })
        .await
        .unwrap();

    let (channel, _, mut received) = accept_bi(&served).await.unwrap();
    assert_eq!(channel, Channel::Control);
    assert_eq!(received.next::<ClientMessage>().await.unwrap(), Some(goodbye()));
    assert_eq!(received.next::<ClientMessage>().await.unwrap(), Some(goodbye()));
    assert_eq!(received.next::<ClientMessage>().await.unwrap(), None);
    let (channel, mut inputs) = accept_uni(&served).await.unwrap();
    assert_eq!(channel, Channel::Input);
    assert_eq!(
        inputs.next::<InputEvent>().await.unwrap().map(|event| event.seq),
        Some(9)
    );

    dialed
        .send_datagram(ViewerDatagram::TimeRequest(TimeRequest { t1: 77 }).encode())
        .unwrap();
    let request = ViewerDatagram::parse(served.read_datagram().await.unwrap()).unwrap();
    assert_eq!(request, ViewerDatagram::TimeRequest(TimeRequest { t1: 77 }));
    let reply = HostDatagram {
        tseq: 1,
        payload: HostPayload::TimeReply(TimeReply {
            t1: 77,
            t2: 80,
            t3: 81,
        }),
    };
    served.send_datagram(reply.encode()).unwrap();
    assert_eq!(
        HostDatagram::parse(dialed.read_datagram().await.unwrap()).unwrap(),
        reply
    );
}

#[tokio::test]
async fn two_connections_to_one_host_keep_separate_congestion_links() {
    let host = peer("mac-mini.example.com");
    let endpoint = host_endpoint(&host);
    let mut served = Vec::new();
    for name in ["alice-laptop.example.com", "alice-ipad.example.com"] {
        let viewer = peer(name);
        let (accepted, dialed) = tokio::join!(
            accept_one(&endpoint),
            dial(&endpoint, &viewer, host.certificate.clone(), Alpn::CURRENT)
        );
        served.push((accepted.unwrap(), dialed.unwrap()));
    }
    let first = congestion_link(&served[0].0).unwrap();
    let second = congestion_link(&served[1].0).unwrap();
    assert!(!Arc::ptr_eq(&first, &second));
    assert_eq!(
        (first.target_bps(), second.target_bps()),
        (10_000_000, 10_000_000)
    );
    first.set_target_bps(2_000_000);
    assert_eq!(congestion_link(&served[0].0).unwrap().target_bps(), 2_000_000);
    assert_eq!(congestion_link(&served[1].0).unwrap().target_bps(), 10_000_000);
}

#[tokio::test]
async fn raw_bytes_after_a_reply_come_back_whole() {
    let host = peer("mac-mini.example.com");
    let viewer = peer("alice-laptop.example.com");
    let endpoint = host_endpoint(&host);
    let (served, dialed) = tokio::join!(
        accept_one(&endpoint),
        dial(&endpoint, &viewer, host.certificate.clone(), Alpn::CURRENT)
    );
    let (served, dialed) = (served.unwrap(), dialed.unwrap());

    let (mut sender, _) = open_bi(&served, Channel::Clipboard).await.unwrap();
    sender.send(&goodbye()).await.unwrap();
    sender
        .send_raw(Bytes::from_static(b"clipboard text"))
        .await
        .unwrap();
    sender.finish().unwrap();

    let (channel, _, mut receiver) = accept_bi(&dialed).await.unwrap();
    assert_eq!(channel, Channel::Clipboard);
    assert_eq!(receiver.next::<ClientMessage>().await.unwrap(), Some(goodbye()));
    let (head, mut rest) = receiver.into_raw();
    let mut raw = head.to_vec();
    raw.extend(rest.read_to_end(1024).await.unwrap());
    assert_eq!(raw, b"clipboard text");
}

#[tokio::test]
async fn a_host_key_that_does_not_match_the_pin_is_rejected() {
    let host = peer("mac-mini.example.com");
    let viewer = peer("alice-laptop.example.com");
    let endpoint = host_endpoint(&host);
    let wrong = peer("other.example.com").certificate;
    let (served, dialed) = tokio::join!(
        accept_one(&endpoint),
        dial(&endpoint, &viewer, wrong, Alpn::CURRENT)
    );
    assert!(matches!(dialed, Err(ConnectError::PinRejected)), "{dialed:?}");
    assert!(served.is_err());
}

#[tokio::test]
async fn an_unknown_major_version_is_reported_as_an_alpn_mismatch() {
    let host = peer("mac-mini.example.com");
    let viewer = peer("alice-laptop.example.com");
    let endpoint = host_endpoint(&host);
    let (served, dialed) = tokio::join!(
        accept_one(&endpoint),
        dial(
            &endpoint,
            &viewer,
            host.certificate.clone(),
            Alpn::Session(MAJOR + 1)
        )
    );
    assert!(matches!(dialed, Err(ConnectError::AlpnMismatch)), "{dialed:?}");
    assert!(matches!(served, Err(ConnectError::AlpnMismatch)), "{served:?}");
}

#[tokio::test]
async fn the_version_probe_alpn_is_always_accepted() {
    let host = peer("mac-mini.example.com");
    let viewer = peer("alice-laptop.example.com");
    let endpoint = host_endpoint(&host);
    let (served, dialed) = tokio::join!(
        accept_one(&endpoint),
        dial(&endpoint, &viewer, host.certificate.clone(), Alpn::Version)
    );
    assert_eq!(negotiated_alpn(&served.unwrap()), Some(Alpn::Version));
    assert_eq!(negotiated_alpn(&dialed.unwrap()), Some(Alpn::Version));
}

#[tokio::test(start_paused = true)]
async fn a_handshake_that_gets_no_answer_gives_up_after_three_seconds() {
    let viewer = peer("alice-laptop.example.com");
    let silent = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address: SocketAddr = silent.local_addr().unwrap();
    let pin = Arc::new(|_: &[u8]| true);
    let config = client_config(&viewer.identity, pin, Alpn::CURRENT, 10_000_000).unwrap();
    let started = tokio::time::Instant::now();
    let result = connect(&bind(3, None), config, address).await;
    assert!(matches!(result, Err(ConnectError::TimedOut)), "{result:?}");
    assert_eq!(started.elapsed(), Duration::from_secs(3));
}
