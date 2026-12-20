use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use openremote_auth::{BiometricKey, Fingerprint, SignFuture, approval_code};
use openremote_host::{Reply, Request};
use openremote_proto::ipc::HostSettings;
use openremote_viewer::{Command, EndCause, Phase, Problem};
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair};

use crate::clock::{eventually, on_virtual_clock};
use crate::connect::tailnet_path;
use crate::rig::{HOST_NODE, IPAD, Rig};
use crate::viewer::{Options, PATIENCE, Viewer};

const P256_SPKI_PREFIX: [u8; 26] = [
    0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a, 0x86,
    0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00,
];

struct SecureEnclaveStandIn {
    public_key: Vec<u8>,
    pair: EcdsaKeyPair,
    signatures: AtomicUsize,
}

impl SecureEnclaveStandIn {
    fn generate() -> Arc<Self> {
        let random = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &random).unwrap();
        let pair =
            EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, pkcs8.as_ref(), &random).unwrap();
        let public_key = [&P256_SPKI_PREFIX[..], pair.public_key().as_ref()].concat();
        Arc::new(Self {
            public_key,
            pair,
            signatures: AtomicUsize::new(0),
        })
    }

    fn signatures(&self) -> usize {
        self.signatures.load(Ordering::SeqCst)
    }
}

impl BiometricKey for SecureEnclaveStandIn {
    fn public_key(&self) -> &[u8] {
        &self.public_key
    }

    fn sign(&self, exporter: [u8; 32]) -> SignFuture<'_> {
        self.signatures.fetch_add(1, Ordering::SeqCst);
        let signature = self
            .pair
            .sign(&SystemRandom::new(), &exporter)
            .map(|signature| signature.as_ref().to_vec())
            .map_err(|_| openremote_auth::BiometricError::Failed("signing failed".to_owned()));
        Box::pin(async move { signature })
    }
}

async fn requiring_biometrics(seed: u64) -> Rig {
    let rig = Rig::start(seed, tailnet_path()).await;
    let settings = HostSettings {
        require_biometric: true,
        lock_on_end: false,
    };
    assert_eq!(
        rig.runtime.request(Request::SetHostSettings(settings)).await,
        Reply::Done
    );
    rig
}

fn with_key(key: &Arc<SecureEnclaveStandIn>) -> Options {
    Options {
        biometric: Some(Arc::clone(key) as Arc<dyn BiometricKey>),
        ..Options::default()
    }
}

async fn awaiting_approval(rig: &Rig, viewer: &Viewer, key: &SecureEnclaveStandIn) -> [u8; 32] {
    let code = approval_code(HOST_NODE, &key.public_key);
    viewer
        .reached(&Phase::AwaitingApproval { code: code.clone() })
        .await;
    eventually(PATIENCE, "the host lists the approval request", || {
        !rig.status().approval_requests.is_empty()
    })
    .await;
    let request = rig.status().approval_requests.remove(0);
    assert_eq!(request.code, code);
    assert_eq!(request.device_name, "iPad");
    let key_sha256 = <[u8; 32]>::try_from(request.key_sha256.as_ref()).unwrap();
    assert_eq!(Fingerprint(key_sha256), Fingerprint::of(&key.public_key));
    key_sha256
}

#[test]
fn an_unapproved_key_waits_for_the_shared_code_then_signs_and_streams_once_approved() {
    on_virtual_clock(async {
        let rig = requiring_biometrics(90).await;
        let key = SecureEnclaveStandIn::generate();
        let viewer = Viewer::spawn_with(&rig, IPAD, with_key(&key));
        viewer.command(Command::Start { view_only: false });
        let fingerprint = awaiting_approval(&rig, &viewer, &key).await;
        assert_eq!(key.signatures(), 0);
        assert!(!rig.fakes.stream.is_streaming());

        let decision = Request::DecideApproval {
            key: fingerprint,
            approve: true,
        };
        assert_eq!(rig.runtime.request(decision).await, Reply::Done);
        viewer.reached(&Phase::Streaming).await;
        viewer.shows_frames(1).await;
        assert_eq!(key.signatures(), 1);
        let phases = viewer.phases();
        let waiting = phases
            .iter()
            .position(|phase| matches!(phase, Phase::AwaitingApproval { .. }))
            .unwrap();
        assert_eq!(
            phases[waiting + 1..],
            [Phase::Authenticating, Phase::Starting, Phase::Streaming]
        );
        let approved = rig.status().approved_devices;
        assert_eq!(approved.len(), 1);
        assert_eq!(approved[0].key_sha256.as_ref(), fingerprint);
        assert_eq!(rig.status().approval_requests, []);

        viewer.command(Command::Disconnect);
        viewer
            .reached(&Phase::Ended(EndCause::Reason {
                reason: openremote_proto::wire::EndReason::ViewerLeft,
                by_device: String::new(),
            }))
            .await;
        let seen = viewer.phases().len();
        viewer.command(Command::Start { view_only: false });
        eventually(PATIENCE, "the approved device streams again", || {
            viewer.phases().len() > seen && viewer.phase() == Some(Phase::Streaming)
        })
        .await;
        assert_eq!(
            viewer.phases()[seen..],
            [
                Phase::Starting,
                Phase::Authenticating,
                Phase::Starting,
                Phase::Streaming
            ]
        );
        assert_eq!(key.signatures(), 2);
        rig.stop().await;
    });
}

#[test]
fn a_denied_approval_ends_the_start() {
    on_virtual_clock(async {
        let rig = requiring_biometrics(91).await;
        let key = SecureEnclaveStandIn::generate();
        let viewer = Viewer::spawn_with(&rig, IPAD, with_key(&key));
        viewer.command(Command::Start { view_only: false });
        let fingerprint = awaiting_approval(&rig, &viewer, &key).await;
        let decision = Request::DecideApproval {
            key: fingerprint,
            approve: false,
        };
        assert_eq!(rig.runtime.request(decision).await, Reply::Done);
        viewer
            .reached(&Phase::Ended(EndCause::Problem(Problem::ApprovalDenied)))
            .await;
        assert_eq!(key.signatures(), 0);
        assert_eq!(rig.status().approved_devices, []);
        rig.stop().await;
    });
}

#[test]
fn a_device_without_a_biometric_key_cannot_start_when_the_host_requires_one() {
    on_virtual_clock(async {
        let rig = requiring_biometrics(92).await;
        let viewer = Viewer::start(&rig, IPAD);
        viewer
            .reached(&Phase::Ended(EndCause::Problem(Problem::BiometricUnsupported)))
            .await;
        assert_eq!(rig.status().approval_requests, []);
        assert!(!rig.fakes.stream.is_streaming());
        rig.stop().await;
    });
}
