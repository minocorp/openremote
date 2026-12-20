use std::sync::Arc;
use std::time::Duration;

use quinn::rustls::RootCertStore;
use quinn::rustls::pki_types::PrivatePkcs8KeyDer;
use quinn::{ClientConfig, Endpoint, EndpointConfig, ServerConfig, TokioRuntime, TransportConfig};
use rcgen::{CertifiedKey, KeyPair};
use tokio::time::Instant;

use super::{LinkStats, PathProfile, SimPair};

const SERVER_NAME: &str = "host.example";
const TAILSCALE_UDP_PAYLOAD: u16 = 1_232;
const SEED: u64 = 33;
const FRAME: &[u8] = b"numbered frame 1";

#[derive(Debug, PartialEq, Eq)]
struct Outcome {
    handshake: Duration,
    received: Vec<u8>,
    viewer_to_host: LinkStats,
    host_to_viewer: LinkStats,
}

fn lossy_thirty_millisecond_round_trip() -> PathProfile {
    PathProfile {
        latency_us: 15_000,
        loss: 0.05,
        ..PathProfile::IDEAL
    }
}

fn tailscale_transport() -> Arc<TransportConfig> {
    let mut transport = TransportConfig::default();
    transport
        .initial_mtu(TAILSCALE_UDP_PAYLOAD)
        .min_mtu(TAILSCALE_UDP_PAYLOAD)
        .mtu_discovery_config(None);
    Arc::new(transport)
}

fn seeded(seed: u8) -> EndpointConfig {
    let mut config = EndpointConfig::default();
    config.rng_seed(Some([seed; 32]));
    config
}

fn configs(identity: &CertifiedKey<KeyPair>) -> (ServerConfig, ClientConfig) {
    let certificate = identity.cert.der().clone();
    let key = PrivatePkcs8KeyDer::from(identity.signing_key.serialize_der());
    let mut server = ServerConfig::with_single_cert(vec![certificate.clone()], key.into()).unwrap();
    server.transport_config(tailscale_transport());
    let mut roots = RootCertStore::empty();
    roots.add(certificate).unwrap();
    let mut client = ClientConfig::with_root_certificates(Arc::new(roots)).unwrap();
    client.transport_config(tailscale_transport());
    (server, client)
}

async fn connect_and_send_a_frame(identity: &CertifiedKey<KeyPair>) -> Outcome {
    let sim = SimPair::new(SEED, lossy_thirty_millisecond_round_trip());
    let (server, client) = configs(identity);
    let runtime = Arc::new(TokioRuntime);
    let host = Endpoint::new_with_abstract_socket(seeded(1), Some(server), sim.host.clone(), runtime.clone())
        .unwrap();
    let viewer = Endpoint::new_with_abstract_socket(seeded(2), None, sim.viewer.clone(), runtime).unwrap();

    let started = Instant::now();
    let accepting = async { host.accept().await.unwrap().await.unwrap() };
    let connecting = async {
        viewer
            .connect_with(client, sim.host.addr(), SERVER_NAME)
            .unwrap()
            .await
            .unwrap()
    };
    let (on_host, on_viewer) = tokio::join!(accepting, connecting);
    let handshake = started.elapsed();

    let receiving = async {
        on_host
            .accept_uni()
            .await
            .unwrap()
            .read_to_end(1_024)
            .await
            .unwrap()
    };
    let sending = async {
        let mut stream = on_viewer.open_uni().await.unwrap();
        stream.write_all(FRAME).await.unwrap();
        stream.finish().unwrap();
    };
    let (received, ()) = tokio::join!(receiving, sending);

    Outcome {
        handshake,
        received,
        viewer_to_host: sim.viewer_to_host(),
        host_to_viewer: sim.host_to_viewer(),
    }
}

fn on_paused_clock(identity: &CertifiedKey<KeyPair>) -> Outcome {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .unwrap();
    runtime.block_on(Box::pin(connect_and_send_a_frame(identity)))
}

#[test]
fn quinn_completes_a_handshake_over_a_lossy_thirty_millisecond_path_the_same_way_every_run() {
    let identity = rcgen::generate_simple_self_signed(vec![SERVER_NAME.to_owned()]).unwrap();
    let first = on_paused_clock(&identity);
    let second = on_paused_clock(&identity);
    assert_eq!(first, second);
    assert_eq!(first.received, FRAME);
    assert!(first.handshake >= Duration::from_millis(30), "{first:?}");
    assert!(first.handshake < Duration::from_secs(3), "{first:?}");
    assert!(
        first.viewer_to_host.lost > 0 && first.host_to_viewer.lost > 0,
        "{first:?}"
    );
}
