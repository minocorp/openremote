use futures::stream::{self, BoxStream};
use futures::{Stream, StreamExt};
use hyper::body::Bytes;
use serde::Deserialize;
use serde::de::IgnoredAny;

use crate::{BackendState, TailnetError};

const NOTIFY_INITIAL_STATE: u64 = 1 << 1;
const NOTIFY_PEER_CHANGES: u64 = 1 << 12;
pub(crate) const WATCH_MASK: u64 = NOTIFY_INITIAL_STATE | NOTIFY_PEER_CHANGES;

pub type BusEvents = BoxStream<'static, Result<BusEvent, TailnetError>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BusEvent {
    State(BackendState),
    NetmapChanged,
}

pub(crate) fn events<S>(data: S) -> BusEvents
where
    S: Stream<Item = Result<Bytes, TailnetError>> + Send + Unpin + 'static,
{
    lines(data)
        .flat_map(|line| stream::iter(line_events(line)))
        .boxed()
}

fn line_events(line: Result<Vec<u8>, TailnetError>) -> Vec<Result<BusEvent, TailnetError>> {
    match line.and_then(|line| parse(&line)) {
        Ok(events) => events.into_iter().map(Ok).collect(),
        Err(error) => vec![Err(error)],
    }
}

fn parse(line: &[u8]) -> Result<Vec<BusEvent>, TailnetError> {
    if line.trim_ascii().is_empty() {
        return Ok(Vec::new());
    }
    let notify: Notify = serde_json::from_slice(line).map_err(TailnetError::malformed)?;
    Ok(notify.events())
}

#[derive(Deserialize)]
struct Notify {
    #[serde(rename = "State", default)]
    state: Option<BackendState>,
    #[serde(rename = "NetMap", default)]
    net_map: Option<IgnoredAny>,
    #[serde(rename = "SelfChange", default)]
    self_change: Option<IgnoredAny>,
    #[serde(rename = "PeersChanged", default)]
    peers_changed: Option<IgnoredAny>,
    #[serde(rename = "PeersRemoved", default)]
    peers_removed: Option<IgnoredAny>,
    #[serde(rename = "PeerChangedPatch", default)]
    peer_changed_patch: Option<IgnoredAny>,
}

impl Notify {
    fn events(self) -> Vec<BusEvent> {
        let netmap_changed = [
            self.net_map,
            self.self_change,
            self.peers_changed,
            self.peers_removed,
            self.peer_changed_patch,
        ]
        .iter()
        .any(Option::is_some);
        self.state
            .map(BusEvent::State)
            .into_iter()
            .chain(netmap_changed.then_some(BusEvent::NetmapChanged))
            .collect()
    }
}

fn lines<S>(data: S) -> impl Stream<Item = Result<Vec<u8>, TailnetError>>
where
    S: Stream<Item = Result<Bytes, TailnetError>> + Unpin,
{
    stream::unfold(
        Lines {
            data: Some(data),
            pending: Vec::new(),
        },
        |mut lines| async move {
            let line = lines.next().await?;
            Some((line, lines))
        },
    )
}

struct Lines<S> {
    data: Option<S>,
    pending: Vec<u8>,
}

impl<S> Lines<S>
where
    S: Stream<Item = Result<Bytes, TailnetError>> + Unpin,
{
    async fn next(&mut self) -> Option<Result<Vec<u8>, TailnetError>> {
        loop {
            if let Some(end) = self.pending.iter().position(|&byte| byte == b'\n') {
                return Some(Ok(self.pending.drain(..=end).collect()));
            }
            match self.data.as_mut()?.next().await {
                Some(Ok(chunk)) => self.pending.extend_from_slice(&chunk),
                Some(Err(error)) => {
                    self.data = None;
                    return Some(Err(error));
                }
                None => {
                    self.data = None;
                    let rest = std::mem::take(&mut self.pending);
                    return (!rest.is_empty()).then_some(Ok(rest));
                }
            }
        }
    }
}
