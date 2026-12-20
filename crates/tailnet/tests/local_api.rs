#[cfg(test)]
mod support;

use std::error::Error;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;

use futures::StreamExt;
use openremote_tailnet::{
    BackendState, BusEvent, BusEvents, LocalApi, Os, Route, StableNodeId, Status, TailnetError, UserId,
    UserProfile, WhoIs,
};
use serde_json::{Value, json};
use support::{FakeDaemon, Reply};
use tokio::sync::mpsc;

const STATUS: &str = include_str!("fixtures/status.json");
const STATUS_STOPPED: &str = include_str!("fixtures/status-stopped.json");
const STATUS_NEEDS_LOGIN: &str = include_str!("fixtures/status-needs-login.json");
const WHOIS_OWNER: &str = include_str!("fixtures/whois-owner.json");
const WHOIS_TAGGED: &str = include_str!("fixtures/whois-tagged.json");
const WHOIS_SHARED_IN: &str = include_str!("fixtures/whois-shared-in.json");
const WHOIS_SHAREE: &str = include_str!("fixtures/whois-sharee.json");
const WHOIS_CAPABILITY: &str = include_str!("fixtures/whois-capability.json");
const OPENREMOTE: &str = "minocorp.io/cap/openremote";
const NO_VALUES: &[Value] = &[];

fn viewer_address() -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::new(100, 64, 0, 2)), 41900)
}

fn api(daemon: &Arc<FakeDaemon>) -> LocalApi {
    LocalApi::new(Arc::clone(daemon) as Arc<_>)
}

fn daemon(reply: Reply) -> Arc<FakeDaemon> {
    Arc::new(FakeDaemon::new([reply]))
}

async fn status_of(json: &str) -> Result<Status, TailnetError> {
    api(&daemon(Reply::Json(200, json.to_owned()))).status().await
}

async fn whois_of(json: &str) -> Result<WhoIs, TailnetError> {
    api(&daemon(Reply::Json(200, json.to_owned())))
        .whois(viewer_address())
        .await
}

fn id(text: &str) -> StableNodeId {
    StableNodeId(text.to_owned())
}

#[tokio::test]
async fn status_asks_the_local_api_host_for_status() {
    let daemon = daemon(Reply::Json(200, STATUS.to_owned()));

    api(&daemon).status().await.unwrap();

    assert_eq!(daemon.request_line(), "GET /localapi/v0/status HTTP/1.1");
    assert_eq!(daemon.header("host").as_deref(), Some("local-tailscaled.sock"));
    assert_eq!(daemon.header("authorization"), None);
}

#[tokio::test]
async fn status_lists_this_node_every_peer_and_their_users() {
    let status = status_of(STATUS).await.unwrap();

    assert_eq!(status.self_node.id, id("nMACMINI1CNTRL"));
    assert_eq!(status.self_node.host_name, "Mac mini");
    assert_eq!(status.self_node.dns_name, "mac-mini.example-tailnet.ts.net.");
    assert_eq!(status.self_node.user, UserId(1001));
    assert_eq!(
        status.self_node.addresses,
        [
            "100.64.0.1".parse::<IpAddr>().unwrap(),
            "fd7a:115c:a1e0::1".parse().unwrap()
        ]
    );
    assert_eq!(
        status
            .peers
            .iter()
            .map(|peer| peer.id.0.as_str())
            .collect::<Vec<_>>(),
        [
            "nTHINKPAD1CNTRL",
            "nHOMESERVER1CNTRL",
            "nCAROLMAC1CNTRL",
            "nBOBPHONE1CNTRL",
            "nPIXEL1CNTRL"
        ]
    );
    assert_eq!(
        status.users.get(&UserId(1001)),
        Some(&UserProfile {
            id: UserId(1001),
            login_name: "alice@example.com".to_owned(),
            display_name: "Alice Example".to_owned()
        })
    );
    assert_eq!(status.users.len(), 4);
}

#[tokio::test]
async fn a_tagged_peer_keeps_its_tags_and_an_untagged_peer_has_none() {
    let status = status_of(STATUS).await.unwrap();

    assert_eq!(status.peers[1].tags, ["tag:server", "tag:home"]);
    assert_eq!(status.peers[0].tags, Vec::<String>::new());
}

#[tokio::test]
async fn shared_in_and_sharee_peers_are_marked_shared() {
    let status = status_of(STATUS).await.unwrap();

    let shared: Vec<bool> = status.peers.iter().map(|peer| peer.shared).collect();

    assert_eq!(shared, [false, false, true, true, false]);
    assert!(!status.self_node.shared);
}

#[tokio::test]
async fn peer_routes_follow_the_direct_address_then_the_peer_relay_then_derp() {
    let status = status_of(STATUS).await.unwrap();

    let routes: Vec<Option<Route>> = status.peers.iter().map(|peer| peer.route).collect();

    assert_eq!(
        routes,
        [
            Some(Route::Direct),
            Some(Route::Derp),
            Some(Route::PeerRelay),
            None,
            None
        ]
    );
}

#[tokio::test]
async fn peer_operating_systems_map_to_the_systems_openremote_knows() {
    let status = status_of(STATUS).await.unwrap();

    let systems: Vec<Os> = status.peers.iter().map(|peer| peer.os).collect();

    assert_eq!(systems, [Os::Windows, Os::Linux, Os::MacOs, Os::Ios, Os::Other]);
    assert_eq!(status.self_node.os, Os::MacOs);
}

#[tokio::test]
async fn online_state_and_missing_addresses_are_read_as_given() {
    let status = status_of(STATUS).await.unwrap();

    let online: Vec<bool> = status.peers.iter().map(|peer| peer.online).collect();

    assert_eq!(online, [true, true, true, false, false]);
    assert_eq!(status.peers[4].addresses, Vec::<IpAddr>::new());
}

#[tokio::test]
async fn offline_peers_say_when_tailscale_last_saw_them_and_go_zero_time_means_unknown() {
    let status = status_of(STATUS).await.unwrap();

    let last_seen: Vec<Option<i64>> = status.peers.iter().map(|peer| peer.last_seen_unix_s).collect();

    assert_eq!(last_seen, [None, None, None, Some(1_796_083_200), None]);
    assert_eq!(status.self_node.last_seen_unix_s, None);
}

#[tokio::test]
async fn an_online_peer_has_no_last_seen_time_even_when_tailscale_keeps_an_old_one() {
    let status = status_of(STATUS).await.unwrap();

    assert!(status.peers[0].online);
    assert!(STATUS.contains("\"LastSeen\": \"2026-11-30T22:15:07.123456789Z\""));
    assert_eq!(status.peers[0].last_seen_unix_s, None);
}

#[tokio::test]
async fn a_last_seen_time_that_is_missing_null_or_unreadable_is_unknown() {
    let offline = "\"LastSeen\": \"2026-12-01T00:00:00Z\"";
    for replacement in [
        "\"LastSeen\": null",
        "\"LastSeen\": \"\"",
        "\"LastSeen\": \"last tuesday\"",
        "\"Seen\": 0",
    ] {
        let status = status_of(&STATUS.replace(offline, replacement)).await.unwrap();

        assert_eq!(status.peers[3].last_seen_unix_s, None, "{replacement}");
    }
}

#[tokio::test]
async fn node_capabilities_keep_their_values_and_null_values_read_as_empty() {
    let status = status_of(STATUS).await.unwrap();

    assert_eq!(status.peers[4].cap_map.get(OPENREMOTE), [json!({"role": "view"})]);
    assert!(
        status.peers[4]
            .cap_map
            .0
            .contains_key("https://tailscale.com/cap/funnel")
    );
    assert_eq!(
        status.self_node.cap_map.get("https://tailscale.com/cap/is-admin"),
        NO_VALUES
    );
    assert_eq!(status.peers[0].cap_map.get(OPENREMOTE), NO_VALUES);
}

#[tokio::test]
async fn a_stopped_or_starting_tailscale_is_not_running() {
    let starting = STATUS.replace("\"BackendState\": \"Running\"", "\"BackendState\": \"Starting\"");
    let elsewhere = STATUS.replace(
        "\"BackendState\": \"Running\"",
        "\"BackendState\": \"InUseOtherUser\"",
    );
    let table = [
        (STATUS_STOPPED.to_owned(), BackendState::Stopped),
        (starting, BackendState::Starting),
        (elsewhere, BackendState::InUseOtherUser),
    ];
    for (json, state) in table {
        let error = status_of(&json).await.unwrap_err();

        assert!(
            matches!(error, TailnetError::NotRunning(found) if found == state),
            "{error:?}"
        );
    }
}

#[tokio::test]
async fn a_logged_out_or_unapproved_node_needs_login() {
    let unapproved = STATUS_NEEDS_LOGIN.replace("NeedsLogin", "NeedsMachineAuth");

    for json in [STATUS_NEEDS_LOGIN.to_owned(), unapproved] {
        assert!(matches!(status_of(&json).await, Err(TailnetError::NeedsLogin)));
    }
}

#[tokio::test]
async fn malformed_status_is_a_bad_response() {
    let without_self = json!({"BackendState": "Running", "Self": null, "Peer": null}).to_string();
    let peers_as_list = json!({"BackendState": "Running", "Self": {}, "Peer": []}).to_string();
    for json in [
        "{\"BackendState\": \"Running\", \"Self\": {",
        "[]",
        "",
        &without_self,
        &peers_as_list,
    ] {
        let error = status_of(json).await.unwrap_err();

        assert!(matches!(error, TailnetError::BadResponse(_)), "{json}: {error:?}");
    }
}

#[tokio::test]
async fn whois_asks_about_the_udp_address_of_the_peer() {
    let daemon = daemon(Reply::Json(200, WHOIS_OWNER.to_owned()));

    api(&daemon).whois(viewer_address()).await.unwrap();

    assert_eq!(
        daemon.request_line(),
        "GET /localapi/v0/whois?addr=100.64.0.2%3A41900&proto=udp HTTP/1.1"
    );
}

#[tokio::test]
async fn whois_escapes_ipv6_addresses() {
    let daemon = daemon(Reply::Json(200, WHOIS_OWNER.to_owned()));
    let address: SocketAddr = "[fd7a:115c:a1e0::2]:41900".parse().unwrap();

    api(&daemon).whois(address).await.unwrap();

    assert_eq!(
        daemon.request_line(),
        "GET /localapi/v0/whois?addr=%5Bfd7a%3A115c%3Aa1e0%3A%3A2%5D%3A41900&proto=udp HTTP/1.1"
    );
}

#[tokio::test]
async fn whois_names_the_node_and_its_user() {
    let whois = whois_of(WHOIS_OWNER).await.unwrap();

    assert_eq!(whois.node.id, id("nTHINKPAD1CNTRL"));
    assert_eq!(whois.node.user, UserId(1001));
    assert_eq!(whois.node.tags, Vec::<String>::new());
    assert!(!whois.node.shared);
    assert_eq!(whois.user.login_name, "alice@example.com");
    assert_eq!(whois.user.display_name, "Alice Example");
    assert!(whois.cap_map.0.is_empty());
}

#[tokio::test]
async fn whois_of_a_tagged_node_reports_its_tags_and_capabilities() {
    let whois = whois_of(WHOIS_TAGGED).await.unwrap();

    assert_eq!(whois.node.tags, ["tag:kiosk"]);
    assert_eq!(whois.user.login_name, "tagged-devices");
    assert_eq!(whois.cap_map.get(OPENREMOTE), [json!({"role": "control"})]);
    assert_eq!(
        whois.cap_map.get("tailscale.com/cap/drive"),
        [json!({"shares": ["*"], "access": "ro"})]
    );
}

#[tokio::test]
async fn whois_marks_shared_in_and_sharee_nodes_as_shared() {
    for json in [WHOIS_SHARED_IN, WHOIS_SHAREE] {
        let whois = whois_of(json).await.unwrap();

        assert!(whois.node.shared, "{}", whois.node.id);
        assert_eq!(whois.node.user, UserId(1001));
    }
}

#[tokio::test]
async fn whois_hands_over_every_openremote_capability_value_untouched() {
    let whois = whois_of(WHOIS_CAPABILITY).await.unwrap();

    assert_eq!(
        whois.cap_map.get(OPENREMOTE),
        [
            json!({"role": "view"}),
            json!({"role": "control"}),
            json!({"role": "superuser"})
        ]
    );
}

#[tokio::test]
async fn whois_for_an_unknown_address_is_peer_not_found() {
    let daemon = daemon(Reply::Json(404, "no match for IP:port\n".to_owned()));

    assert!(matches!(
        api(&daemon).whois(viewer_address()).await,
        Err(TailnetError::PeerNotFound)
    ));
}

#[tokio::test]
async fn a_whois_without_node_or_user_is_a_bad_response() {
    let daemon = daemon(Reply::Json(
        200,
        json!({"Node": null, "UserProfile": null}).to_string(),
    ));

    assert!(matches!(
        api(&daemon).whois(viewer_address()).await,
        Err(TailnetError::BadResponse(_))
    ));
}

#[tokio::test]
async fn the_connector_token_is_sent_as_the_basic_auth_password() {
    let daemon = Arc::new(FakeDaemon::new([Reply::Json(200, STATUS.to_owned())]).with_token("secret-token"));

    api(&daemon).status().await.unwrap();

    assert_eq!(
        daemon.header("authorization").as_deref(),
        Some("Basic OnNlY3JldC10b2tlbg==")
    );
}

#[tokio::test]
async fn refused_access_is_access_denied_with_the_daemon_message() {
    for (status, message) in [(401, "auth required"), (403, "status access denied")] {
        let daemon = daemon(Reply::Json(status, format!("{message}\n")));

        let error = api(&daemon).status().await.unwrap_err();

        assert!(
            matches!(&error, TailnetError::AccessDenied(found) if found == message),
            "{error:?}"
        );
    }
}

#[tokio::test]
async fn other_failures_carry_the_status_and_message() {
    let daemon = daemon(Reply::Json(500, "server has no local backend\n".to_owned()));

    let error = api(&daemon).status().await.unwrap_err();

    assert!(
        matches!(&error, TailnetError::Rejected { status: 500, message } if message == "server has no local backend"),
        "{error:?}"
    );
}

#[tokio::test]
async fn a_daemon_that_cannot_be_reached_is_unreachable() {
    let daemon = daemon(Reply::Refuse);

    assert!(matches!(
        api(&daemon).status().await,
        Err(TailnetError::Unreachable(_))
    ));
}

#[tokio::test]
async fn a_daemon_that_hangs_up_is_unreachable() {
    let daemon = daemon(Reply::Raw(b""));

    assert!(matches!(
        api(&daemon).status().await,
        Err(TailnetError::Unreachable(_))
    ));
}

#[tokio::test]
async fn a_response_that_is_not_http_is_a_bad_response() {
    let daemon = daemon(Reply::Raw(b"SSH-2.0-OpenSSH\r\n\r\n"));

    assert!(matches!(
        api(&daemon).status().await,
        Err(TailnetError::BadResponse(_))
    ));
}

type Received = Vec<Result<BusEvent, TailnetError>>;

async fn watch(feed: mpsc::UnboundedReceiver<Vec<u8>>) -> Result<(Arc<FakeDaemon>, BusEvents), TailnetError> {
    let daemon = daemon(Reply::Stream(feed));
    let events = api(&daemon).watch().await?;
    Ok((daemon, events))
}

async fn watch_until_closed(chunks: &[&str]) -> Result<Received, Box<dyn Error>> {
    let (feed, bus) = mpsc::unbounded_channel();
    for chunk in chunks {
        feed.send(chunk.as_bytes().to_vec())?;
    }
    drop(feed);
    let (_daemon, events) = watch(bus).await?;
    Ok(events.collect().await)
}

fn events_of(received: Received) -> Vec<BusEvent> {
    received.into_iter().map(Result::unwrap).collect()
}

fn send(feed: &mpsc::UnboundedSender<Vec<u8>>, text: &str) -> Result<(), mpsc::error::SendError<Vec<u8>>> {
    feed.send(text.as_bytes().to_vec())
}

#[tokio::test]
async fn watching_subscribes_for_the_initial_state_and_peer_changes() {
    let (_feed, bus) = mpsc::unbounded_channel();

    let (daemon, _events) = watch(bus).await.unwrap();

    assert_eq!(
        daemon.request_line(),
        "GET /localapi/v0/watch-ipn-bus?mask=4098 HTTP/1.1"
    );
}

#[tokio::test]
async fn bus_events_arrive_while_the_watch_stays_open() {
    let (feed, bus) = mpsc::unbounded_channel();
    let (_daemon, mut events) = watch(bus).await.unwrap();

    send(
        &feed,
        "{\"Version\":\"1.106.5\",\"SessionID\":\"fake\",\"ErrMessage\":null,\"State\":6,\"Prefs\":null}\n",
    )
    .unwrap();
    assert_eq!(
        events.next().await.unwrap().unwrap(),
        BusEvent::State(BackendState::Running)
    );

    send(
        &feed,
        "{\"Version\":\"1.106.5\",\"ErrMessage\":null,\"State\":null,\"PeersChanged\":[{\"ID\":1}]}\n",
    )
    .unwrap();
    assert_eq!(events.next().await.unwrap().unwrap(), BusEvent::NetmapChanged);

    send(
        &feed,
        "{\"Version\":\"1.106.5\",\"ErrMessage\":null,\"State\":4}\n",
    )
    .unwrap();
    assert_eq!(
        events.next().await.unwrap().unwrap(),
        BusEvent::State(BackendState::Stopped)
    );

    drop(feed);
    assert!(events.next().await.is_none());
}

#[tokio::test]
async fn every_kind_of_netmap_change_is_reported() {
    let received = watch_until_closed(&[
        "{\"SelfChange\":{\"StableID\":\"nMACMINI1CNTRL\"}}\n",
        "{\"PeersRemoved\":[42]}\n",
        "{\"PeerChangedPatch\":[{\"NodeID\":42,\"Online\":false}]}\n",
        "{\"NetMap\":{\"SelfNode\":{}},\"State\":null}\n",
    ])
    .await
    .unwrap();

    assert_eq!(events_of(received), [BusEvent::NetmapChanged; 4]);
}

#[tokio::test]
async fn notifications_without_state_or_netmap_changes_are_skipped() {
    let received = watch_until_closed(&[
        "{\"Engine\":{\"RBytes\":1,\"WBytes\":2},\"State\":null,\"NetMap\":null}\n\n",
        "{\"Health\":{\"Warnings\":{}}}\n",
        "{\"State\":1,\"ErrMessage\":\"in use by another user\"}\n",
    ])
    .await
    .unwrap();

    assert_eq!(
        events_of(received),
        [BusEvent::State(BackendState::InUseOtherUser)]
    );
}

#[tokio::test]
async fn a_notification_carrying_state_and_netmap_yields_both_in_order() {
    let received = watch_until_closed(&["{\"State\":6,\"SelfChange\":{}}\n"])
        .await
        .unwrap();

    assert_eq!(
        events_of(received),
        [BusEvent::State(BackendState::Running), BusEvent::NetmapChanged]
    );
}

#[tokio::test]
async fn a_notification_split_across_chunks_is_reassembled() {
    let received = watch_until_closed(&["{\"Sta", "te\":2}\n{\"PeersRemoved\"", ":[7]}\n"])
        .await
        .unwrap();

    assert_eq!(
        events_of(received),
        [BusEvent::State(BackendState::NeedsLogin), BusEvent::NetmapChanged]
    );
}

#[tokio::test]
async fn a_malformed_notification_is_reported_and_the_watch_goes_on() {
    let mut received = watch_until_closed(&["{\"State\":\n{\"State\":6}\n"])
        .await
        .unwrap()
        .into_iter();

    assert!(matches!(received.next(), Some(Err(TailnetError::BadResponse(_)))));
    assert!(matches!(
        received.next(),
        Some(Ok(BusEvent::State(BackendState::Running)))
    ));
    assert!(received.next().is_none());
}

#[tokio::test]
async fn a_watch_cut_off_mid_notification_ends_with_a_bad_response() {
    let mut received = watch_until_closed(&["{\"State\":6}\n{\"State\""])
        .await
        .unwrap()
        .into_iter();

    assert!(matches!(
        received.next(),
        Some(Ok(BusEvent::State(BackendState::Running)))
    ));
    assert!(matches!(received.next(), Some(Err(TailnetError::BadResponse(_)))));
    assert!(received.next().is_none());
}

#[tokio::test]
async fn a_refused_watch_is_reported_before_any_event() {
    let daemon = daemon(Reply::Json(403, "watch ipn bus access denied\n".to_owned()));

    assert!(matches!(
        api(&daemon).watch().await,
        Err(TailnetError::AccessDenied(_))
    ));
}
