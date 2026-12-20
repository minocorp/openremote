use std::path::PathBuf;

use openremote_proto::ipc::SetupStep;
use openremote_proto::ui;
use openremote_store::{Document, Format, Paths};
use serde::{Deserialize, Serialize};

const RECENT_LIMIT: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[allow(clippy::struct_excessive_bools)]
pub(crate) struct ViewerSettings {
    pub(crate) save_last_screen: bool,
    pub(crate) data_saver: bool,
    pub(crate) check_for_updates: bool,
    pub(crate) host_question_answered: bool,
    pub(crate) marked_steps: Vec<i32>,
    pub(crate) recent: Vec<String>,
}

impl Default for ViewerSettings {
    fn default() -> Self {
        Self {
            save_last_screen: true,
            data_saver: false,
            check_for_updates: true,
            host_question_answered: false,
            marked_steps: Vec::new(),
            recent: Vec::new(),
        }
    }
}

impl Document for ViewerSettings {
    const FORMAT: Format = Format::Json;
}

impl ViewerSettings {
    pub(crate) fn path(paths: &dyn Paths) -> PathBuf {
        paths.app_data().join("viewer").join("settings.json")
    }

    pub(crate) fn view(&self) -> ui::Settings {
        ui::Settings {
            save_last_screen: self.save_last_screen,
            data_saver: self.data_saver,
            check_for_updates: self.check_for_updates,
        }
    }

    pub(crate) fn marked(&self, step: SetupStep) -> bool {
        self.marked_steps.contains(&i32::from(step))
    }

    pub(crate) fn mark(&mut self, step: SetupStep) {
        if !self.marked(step) {
            self.marked_steps.push(step.into());
        }
    }

    pub(crate) fn connected(&mut self, node: &str) {
        self.recent.retain(|recent| recent != node);
        self.recent.insert(0, node.to_owned());
        self.recent.truncate(RECENT_LIMIT);
    }

    pub(crate) fn forget(&mut self, node: &str) -> bool {
        let before = self.recent.len();
        self.recent.retain(|recent| recent != node);
        self.recent.len() != before
    }

    pub(crate) fn recency(&self, node: &str) -> usize {
        self.recent
            .iter()
            .position(|recent| recent == node)
            .unwrap_or(usize::MAX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_install_keeps_the_last_screen_checks_for_updates_and_does_not_save_data() {
        let settings = ViewerSettings::default();
        assert_eq!(
            settings.view(),
            ui::Settings {
                save_last_screen: true,
                data_saver: false,
                check_for_updates: true,
            }
        );
        assert!(!settings.host_question_answered);
    }

    #[test]
    fn settings_saved_before_update_checks_existed_check_for_updates() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(
            &path,
            r#"{"schema": 1, "save_last_screen": false, "data_saver": true}"#,
        )
        .unwrap();
        let settings: ViewerSettings = openremote_store::load(&path).unwrap();
        assert!(settings.check_for_updates);
        assert!(!settings.save_last_screen);
        assert!(settings.data_saver);
    }

    #[test]
    fn the_most_recent_connection_comes_first_and_appears_once() {
        let mut settings = ViewerSettings::default();
        settings.connected("n1");
        settings.connected("n2");
        settings.connected("n1");
        assert_eq!(settings.recent, ["n1", "n2"]);
        assert_eq!(settings.recency("n2"), 1);
        assert_eq!(settings.recency("never"), usize::MAX);
    }

    #[test]
    fn a_forgotten_computer_leaves_the_recent_list() {
        let mut settings = ViewerSettings::default();
        settings.connected("n1");
        settings.connected("n2");
        assert!(settings.forget("n1"));
        assert!(!settings.forget("n1"));
        assert_eq!(settings.recent, ["n2"]);
    }

    #[test]
    fn a_step_marked_by_hand_is_remembered_once() {
        let mut settings = ViewerSettings::default();
        settings.mark(SetupStep::RemoteDesktopPermission);
        settings.mark(SetupStep::RemoteDesktopPermission);
        assert!(settings.marked(SetupStep::RemoteDesktopPermission));
        assert_eq!(settings.marked_steps.len(), 1);
    }

    #[test]
    fn settings_live_next_to_the_known_hosts() {
        let paths = openremote_store::testing::DirPaths::new(std::path::Path::new("/data"));
        assert_eq!(
            ViewerSettings::path(&paths),
            PathBuf::from("/data/app/viewer/settings.json")
        );
    }
}
