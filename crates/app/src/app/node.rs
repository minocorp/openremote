use openremote_proto::wire;
use openremote_viewer::Problem;

use super::DISCOVERY_CACHE_US;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) enum Reach {
    #[default]
    Unknown,
    Reachable,
    Unreachable,
    Rejected(Problem),
}

impl Reach {
    pub(super) fn from_problem(problem: Problem) -> Self {
        match problem {
            Problem::HostOffline => Self::Unreachable,
            problem => Self::Rejected(problem),
        }
    }

    pub(super) fn after_end(problem: &Problem) -> Option<Self> {
        match problem {
            Problem::HostOffline => Some(Self::Unreachable),
            Problem::NotAllowed
            | Problem::HostDisabled
            | Problem::HostKeyChanged
            | Problem::UpdateRequired(_) => Some(Self::Rejected(problem.clone())),
            _ => None,
        }
    }

    pub(super) fn hidden(&self) -> bool {
        *self == Self::Rejected(Problem::NotAllowed)
    }
}

#[derive(Debug, Default)]
pub(super) struct Node {
    pub(super) reach: Reach,
    pub(super) probing: bool,
    pub(super) probed_us: Option<u64>,
    pub(super) welcome: Option<Box<wire::Welcome>>,
    pub(super) presence: Option<wire::Presence>,
    pub(super) watch: Option<u64>,
    pub(super) welcomed_watch: Option<u64>,
    pub(super) thumbnail: u64,
}

impl Node {
    pub(super) fn with_thumbnail() -> Self {
        Self {
            thumbnail: 1,
            ..Self::default()
        }
    }

    pub(super) fn came_online(&mut self) {
        if !matches!(self.reach, Reach::Rejected(_)) {
            self.reach = Reach::Unknown;
        }
        self.probed_us = None;
    }

    pub(super) fn went_offline(&mut self) {
        self.watch = None;
        self.presence = None;
    }

    pub(super) fn open_watch(&self) -> Option<u64> {
        self.watch.filter(|watch| self.welcomed_watch == Some(*watch))
    }

    pub(super) fn should_watch(&self, card: bool) -> bool {
        card && !self.probing
            && self.watch.is_none()
            && matches!(self.reach, Reach::Unknown | Reach::Reachable)
    }

    pub(super) fn should_probe(&self, card: bool, now_us: u64) -> bool {
        let stale = self.probed_us.is_none_or(|at| now_us >= at + DISCOVERY_CACHE_US);
        let unsettled = !card || matches!(self.reach, Reach::Unreachable | Reach::Rejected(_));
        !self.probing && self.watch.is_none() && stale && unsettled
    }
}
