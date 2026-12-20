use openremote_proto::wire;

const DEBOUNCE_US: u64 = 300_000;

#[derive(Debug)]
pub(crate) struct Configurator {
    wanted: wire::Configure,
    sent: Option<wire::Configure>,
    due_us: Option<u64>,
}

impl Configurator {
    pub(crate) fn new(display_id: u32) -> Self {
        Self {
            wanted: wire::Configure {
                display_id,
                ..wire::Configure::default()
            },
            sent: None,
            due_us: None,
        }
    }

    pub(crate) fn change(&mut self, now_us: u64, change: impl FnOnce(&mut wire::Configure)) {
        change(&mut self.wanted);
        if self.sent.is_some() {
            self.due_us = Some(now_us + DEBOUNCE_US);
        }
    }

    pub(crate) fn for_start(&mut self) -> wire::Configure {
        self.sent = Some(self.wanted);
        self.due_us = None;
        self.wanted
    }

    pub(crate) fn due(&mut self, now_us: u64) -> Option<wire::Configure> {
        self.due_us.filter(|&due| due <= now_us)?;
        self.due_us = None;
        (self.sent != Some(self.wanted)).then(|| self.for_start())
    }

    pub(crate) fn stop(&mut self) {
        self.sent = None;
        self.due_us = None;
    }

    pub(crate) fn next_deadline(&self) -> Option<u64> {
        self.due_us
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn before_a_session_changes_wait_for_the_start_message() {
        let mut configure = Configurator::new(2);
        configure.change(0, |wanted| wanted.max_fps = 30);
        assert_eq!(configure.next_deadline(), None);
        let start = configure.for_start();
        assert_eq!((start.display_id, start.max_fps), (2, 30));
    }

    #[test]
    fn changes_during_a_session_settle_for_300_ms_first() {
        let mut configure = Configurator::new(1);
        configure.for_start();
        configure.change(1_000, |wanted| wanted.data_saver = true);
        configure.change(200_000, |wanted| wanted.display_id = 3);
        assert_eq!(configure.due(499_999), None);
        let sent = configure.due(500_000).unwrap();
        assert!(sent.data_saver);
        assert_eq!(sent.display_id, 3);
        assert_eq!(configure.next_deadline(), None);
    }

    #[test]
    fn a_change_that_is_undone_sends_nothing() {
        let mut configure = Configurator::new(1);
        configure.for_start();
        configure.change(0, |wanted| wanted.follow_window = true);
        configure.change(10, |wanted| wanted.follow_window = false);
        assert_eq!(configure.due(300_010), None);
        assert_eq!(configure.next_deadline(), None);
    }
}
