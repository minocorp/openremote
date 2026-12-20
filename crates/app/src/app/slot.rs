use std::collections::{BTreeMap, BTreeSet, VecDeque};

use openremote_proto::wire;
use openremote_tailnet::Route;
use openremote_viewer::{EndCause, Phase, Problem, StatsSample, TransferProgress};

#[derive(Debug)]
pub(super) struct Slot {
    pub(super) node: String,
    pub(super) alive: bool,
    pub(super) open: bool,
    pub(super) phase: Phase,
    pub(super) role: wire::Role,
    pub(super) displays: Vec<wire::Display>,
    pub(super) stream: Option<wire::StreamStarted>,
    pub(super) notice: Option<Problem>,
    pub(super) incoming: Vec<wire::FileEntry>,
    pub(super) transfers: Vec<TransferProgress>,
    pub(super) full_keyboard: bool,
    pub(super) stats: Option<StatsSample>,
    pub(super) route: Option<Route>,
    expected: VecDeque<(bool, u32)>,
    counts: BTreeMap<u64, u32>,
    finished: BTreeSet<u64>,
}

impl Slot {
    pub(super) fn new(node: String, route: Option<Route>) -> Self {
        Self {
            node,
            alive: true,
            open: false,
            phase: Phase::Idle { problem: None },
            role: wire::Role::Unspecified,
            displays: Vec::new(),
            stream: None,
            notice: None,
            incoming: Vec::new(),
            transfers: Vec::new(),
            full_keyboard: false,
            stats: None,
            route,
            expected: VecDeque::new(),
            counts: BTreeMap::new(),
            finished: BTreeSet::new(),
        }
    }

    pub(super) fn begin(&mut self) {
        self.open = true;
        self.phase = Phase::Starting;
        self.role = wire::Role::Unspecified;
        self.displays.clear();
        self.stream = None;
        self.notice = None;
        self.incoming.clear();
        self.transfers.clear();
        self.full_keyboard = false;
        self.stats = None;
    }

    pub(super) fn active(&self) -> bool {
        !matches!(
            self.phase,
            Phase::Idle { .. } | Phase::Preconnecting | Phase::Ready | Phase::Ended(_)
        )
    }

    pub(super) fn welcomed(&self) -> bool {
        self.alive
            && matches!(
                self.phase,
                Phase::Ready
                    | Phase::Authenticating
                    | Phase::AwaitingApproval { .. }
                    | Phase::AwaitingTakeOver { .. }
                    | Phase::Streaming
            )
    }

    pub(super) fn windowed(&self) -> bool {
        self.open && self.active()
    }

    pub(super) fn ending(&self) -> Option<&EndCause> {
        match &self.phase {
            Phase::Ended(cause) if self.open => Some(cause),
            _ => None,
        }
    }

    pub(super) fn path(&self) -> Option<Route> {
        self.stats.and_then(|stats| stats.path).or(self.route)
    }

    pub(super) fn expect_files(&mut self, incoming: bool, files: u32) {
        self.expected.push_back((incoming, files));
    }

    pub(super) fn transfer(&mut self, progress: TransferProgress) -> Option<u32> {
        let id = progress.id;
        if !self.counts.contains_key(&id)
            && let Some(index) = self
                .expected
                .iter()
                .position(|&(incoming, _)| incoming == progress.incoming)
            && let Some((_, files)) = self.expected.remove(index)
        {
            self.counts.insert(id, files);
        }
        self.transfers.retain(|transfer| transfer.id != id);
        let finished = progress.refusal.is_none() && progress.done_bytes >= progress.total_bytes;
        if !finished {
            self.transfers.push(progress);
            return None;
        }
        self.finished
            .insert(id)
            .then(|| self.counts.get(&id).copied().unwrap_or(1))
    }

    pub(super) fn label(&self) -> &'static str {
        match &self.phase {
            Phase::Idle { .. } => "idle",
            Phase::Preconnecting => "preconnecting",
            Phase::Ready => "ready",
            Phase::Starting => "starting",
            Phase::Authenticating => "authenticating",
            Phase::AwaitingApproval { .. } => "awaiting_approval",
            Phase::AwaitingTakeOver { .. } => "awaiting_take_over",
            Phase::Streaming => "streaming",
            Phase::Reconnecting => "reconnecting",
            Phase::Ended(_) => "ended",
        }
    }
}
