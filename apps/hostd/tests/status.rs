#![cfg(target_os = "linux")]

use openremote_ipc::Client;
use openremote_platform_linux::UnixSocketTransport;
use openremote_proto::ipc::{Readiness, Subscribe, app_message, hostd_message};

#[tokio::test]
#[ignore = "needs a running openremote-hostd and no tailscaled"]
async fn a_running_daemon_answers_a_subscription_with_a_status_waiting_for_the_tailnet() {
    let transport = UnixSocketTransport::for_app().unwrap();
    let (client, _events) = Client::connect(&transport).await.unwrap();
    let reply = client
        .request(app_message::Msg::Subscribe(Subscribe {}))
        .await
        .unwrap();
    let hostd_message::Msg::Status(status) = reply else {
        panic!("expected a status, got {reply:?}");
    };
    assert_eq!(status.readiness(), Readiness::WaitingForTailnet);
}
