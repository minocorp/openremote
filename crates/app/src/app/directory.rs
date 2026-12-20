use std::collections::BTreeSet;

use openremote_proto::wire;

use super::DISCOVERY_CACHE_US;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Via {
    Probe,
    Watch(u64),
    Session(u64),
}

#[derive(Debug, Default)]
pub(super) struct Directory {
    pub(super) entries: Vec<wire::DirectoryEntry>,
    asking: Option<(String, Via)>,
    asked: BTreeSet<String>,
    fetched_us: Option<u64>,
}

impl Directory {
    pub(super) fn due(&mut self, now_us: u64) -> bool {
        if self
            .fetched_us
            .is_some_and(|at| now_us >= at + DISCOVERY_CACHE_US)
        {
            self.fetched_us = None;
        }
        self.asking.is_none() && self.fetched_us.is_none()
    }

    pub(super) fn deadline(&self) -> Option<u64> {
        self.fetched_us.map(|at| at + DISCOVERY_CACHE_US)
    }

    pub(super) fn asked(&self, node: &str) -> bool {
        self.asked.contains(node)
    }

    pub(super) fn tried(&self) -> bool {
        !self.asked.is_empty()
    }

    pub(super) fn asking(&self, node: &str, via: Via) -> bool {
        self.asking
            .as_ref()
            .is_some_and(|(asked, by)| asked == node && *by == via)
    }

    pub(super) fn pending(&self) -> Option<(&str, Via)> {
        self.asking.as_ref().map(|(node, via)| (node.as_str(), *via))
    }

    pub(super) fn ask(&mut self, node: &str, via: Via) {
        self.asking = Some((node.to_owned(), via));
        self.asked.insert(node.to_owned());
    }

    pub(super) fn answered(&mut self, now_us: u64, node: &str, directory: Option<wire::Directory>) {
        if self.asking.as_ref().is_some_and(|(asked, _)| asked == node) {
            self.asking = None;
        }
        self.asked.insert(node.to_owned());
        if let Some(directory) = directory.filter(|directory| !directory.entries.is_empty()) {
            self.entries = directory.entries;
            self.settle(now_us);
        }
    }

    pub(super) fn settle(&mut self, now_us: u64) {
        self.fetched_us = Some(now_us);
        self.asked.clear();
    }

    pub(super) fn refresh(&mut self) {
        self.fetched_us = None;
        self.asked.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listing(names: &[&str]) -> wire::Directory {
        wire::Directory {
            entries: names
                .iter()
                .map(|&name| wire::DirectoryEntry {
                    stable_node_id: name.to_owned(),
                    ..wire::DirectoryEntry::default()
                })
                .collect(),
        }
    }

    #[test]
    fn a_fresh_directory_is_due_at_once_and_not_while_a_host_is_being_asked() {
        let mut directory = Directory::default();
        assert!(directory.due(0));
        directory.ask("nMINI", Via::Probe);
        assert!(!directory.due(0));
        assert!(directory.asking("nMINI", Via::Probe));
        assert_eq!(directory.deadline(), None);
    }

    #[test]
    fn an_ask_is_matched_only_by_the_host_and_the_connection_it_went_over() {
        let mut directory = Directory::default();
        directory.ask("nMINI", Via::Watch(3));
        assert!(directory.asking("nMINI", Via::Watch(3)));
        assert!(!directory.asking("nMINI", Via::Watch(2)));
        assert!(!directory.asking("nMINI", Via::Probe));
        assert!(!directory.asking("nPC", Via::Watch(3)));
        assert_eq!(directory.pending(), Some(("nMINI", Via::Watch(3))));
        directory.answered(0, "nMINI", None);
        assert_eq!(directory.pending(), None);
        assert!(directory.asked("nMINI"));
    }

    #[test]
    fn a_listing_is_kept_for_ten_minutes_and_then_has_no_deadline_until_asked_again() {
        let mut directory = Directory::default();
        directory.ask("nMINI", Via::Probe);
        directory.answered(5, "nMINI", Some(listing(&["nPC"])));
        assert_eq!(directory.entries.len(), 1);
        assert_eq!(directory.deadline(), Some(5 + DISCOVERY_CACHE_US));
        assert!(!directory.asked("nMINI"));
        assert!(!directory.due(5 + DISCOVERY_CACHE_US - 1));
        assert!(directory.due(5 + DISCOVERY_CACHE_US));
        assert_eq!(directory.deadline(), None);
        assert_eq!(directory.entries.len(), 1);
    }

    #[test]
    fn an_empty_or_missing_listing_keeps_the_last_one_and_marks_the_host_as_asked() {
        let mut directory = Directory::default();
        directory.answered(0, "nMINI", Some(listing(&["nPC"])));
        directory.refresh();
        directory.ask("nSHARED", Via::Session(1));
        directory.answered(1, "nSHARED", Some(listing(&[])));
        directory.ask("nOFF", Via::Probe);
        directory.answered(2, "nOFF", None);
        assert_eq!(directory.entries.len(), 1);
        assert!(directory.asked("nSHARED") && directory.asked("nOFF"));
        assert!(directory.due(2));
    }

    #[test]
    fn settling_ends_the_round_until_the_cache_runs_out_and_refreshing_starts_another() {
        let mut directory = Directory::default();
        directory.ask("nMINI", Via::Probe);
        directory.answered(0, "nMINI", None);
        directory.settle(7);
        assert!(!directory.asked("nMINI"));
        assert!(!directory.due(8));
        directory.refresh();
        assert!(directory.due(8));
    }
}
