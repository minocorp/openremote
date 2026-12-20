use std::net::SocketAddr;
use std::sync::Arc;

use futures::StreamExt;
use openremote_tailnet::{BackendState, BusEvent, LocalApi};

use super::Shared;
use crate::directory::directory;
use crate::machine::{ConnId, HostSignal};
use crate::peers::{self_node, viewer_peer};

pub(super) async fn watch(api: Arc<LocalApi>, shared: Arc<Shared>) {
    if let Ok(mut events) = api.watch().await {
        while let Some(Ok(event)) = events.next().await {
            match event {
                BusEvent::State(BackendState::Running) => refresh(&api, &shared).await,
                BusEvent::State(_) => shared.signal(HostSignal::TailnetDown),
                BusEvent::NetmapChanged => {
                    refresh(&api, &shared).await;
                    shared.signal(HostSignal::NetmapChanged);
                }
            }
        }
    }
    shared.signal(HostSignal::TailnetDown);
    shared.signal(HostSignal::TailnetWatchEnded);
}

async fn refresh(api: &LocalApi, shared: &Shared) {
    let node = api.status().await.ok().and_then(|status| self_node(&status));
    shared.signal(node.map_or(HostSignal::TailnetDown, HostSignal::TailnetUp));
}

pub(super) async fn whois(api: Arc<LocalApi>, shared: Arc<Shared>, conn: ConnId, address: SocketAddr) {
    let peer = api.whois(address).await.ok().map(|whois| viewer_peer(&whois));
    shared.signal(HostSignal::WhoIs { conn, peer });
}

pub(super) async fn fetch_directory(api: Arc<LocalApi>, shared: Arc<Shared>, conn: ConnId) {
    let directory = api.status().await.map_or_default(|status| directory(&status));
    shared.signal(HostSignal::DirectoryFetched { conn, directory });
}
