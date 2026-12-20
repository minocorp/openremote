use std::collections::BTreeMap;
use std::net::IpAddr;
use std::path::PathBuf;

use openremote_auth::Fingerprint;
use openremote_media::HostCondition;
use openremote_proto::{WireEnum, known, to_wire, wire};
use openremote_store::{Document, Format, Migration, Paths};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyboardPrefs {
    pub swap_command_control: bool,
    pub caps_lock_switches_input: bool,
}

impl KeyboardPrefs {
    pub fn defaults(viewer: wire::Os, host: wire::Os) -> Self {
        let apple = |os| matches!(os, wire::Os::Macos | wire::Os::Ios | wire::Os::Ipados);
        let pc = |os| matches!(os, wire::Os::Windows | wire::Os::Linux);
        Self {
            swap_command_control: (apple(viewer) && pc(host)) || (pc(viewer) && apple(host)),
            caps_lock_switches_input: false,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HostRecord {
    pub node_id: String,
    pub name: String,
    pub os: i32,
    pub address: Option<IpAddr>,
    pub pin: Option<Fingerprint>,
    pub keyboard: Option<KeyboardPrefs>,
    pub last_display: u32,
    pub last_bitrate_bps: u32,
    pub conditions: Vec<i32>,
    pub biometric_required: bool,
}

impl HostRecord {
    pub fn new(node_id: &str) -> Self {
        Self {
            node_id: node_id.to_owned(),
            ..Self::default()
        }
    }

    pub fn host_os(&self) -> wire::Os {
        wire::Os::try_from(self.os).unwrap_or(wire::Os::Unspecified)
    }

    pub fn conditions(&self) -> Vec<HostCondition> {
        known(&self.conditions)
    }

    pub fn keyboard_for(&self, viewer: wire::Os) -> KeyboardPrefs {
        self.keyboard
            .unwrap_or_else(|| KeyboardPrefs::defaults(viewer, self.host_os()))
    }

    pub(crate) fn remember_welcome(&mut self, welcome: &wire::Welcome) {
        self.name.clone_from(&welcome.host_name);
        self.os = welcome.host_os;
        self.conditions = to_wire(&known::<HostCondition>(&welcome.conditions));
        self.biometric_required = welcome.biometric_required;
    }

    pub(crate) fn remember_conditions(&mut self, conditions: &[HostCondition]) {
        self.conditions = conditions.iter().map(|condition| condition.to_wire()).collect();
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownHosts {
    pub hosts: BTreeMap<String, HostRecord>,
}

impl Document for KnownHosts {
    const FORMAT: Format = Format::Json;
    const MIGRATIONS: &'static [Migration] = &[addresses_start_unknown];
}

fn addresses_start_unknown(fields: &mut Map<String, Value>) {
    let Some(Value::Object(hosts)) = fields.get_mut("hosts") else {
        return;
    };
    for record in hosts.values_mut() {
        if let Value::Object(record) = record {
            record.entry("address").or_insert(Value::Null);
        }
    }
}

impl KnownHosts {
    pub fn path(paths: &dyn Paths) -> PathBuf {
        paths.app_data().join("viewer").join("hosts.json")
    }

    pub fn thumbnail_path(paths: &dyn Paths, node_id: &str) -> PathBuf {
        let name: String = node_id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        paths.cache().join("thumbnails").join(format!("{name}.png"))
    }

    pub fn record(&self, node_id: &str) -> HostRecord {
        self.hosts
            .get(node_id)
            .cloned()
            .unwrap_or_else(|| HostRecord::new(node_id))
    }

    pub fn remember(&mut self, record: HostRecord) {
        self.hosts.insert(record.node_id.clone(), record);
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum IdentitySource {
    #[default]
    LocalApi,
    DirectoryOrQr,
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    struct TempPaths(PathBuf);

    impl Paths for TempPaths {
        fn app_data(&self) -> &Path {
            &self.0
        }

        fn cache(&self) -> &Path {
            &self.0
        }

        fn host_data(&self) -> &Path {
            &self.0
        }
    }

    #[test]
    fn command_and_control_swap_only_between_apple_and_pc_keyboards() {
        let swap = |viewer, host| KeyboardPrefs::defaults(viewer, host).swap_command_control;
        assert!(swap(wire::Os::Macos, wire::Os::Windows));
        assert!(swap(wire::Os::Ipados, wire::Os::Linux));
        assert!(swap(wire::Os::Linux, wire::Os::Macos));
        assert!(!swap(wire::Os::Macos, wire::Os::Macos));
        assert!(!swap(wire::Os::Windows, wire::Os::Linux));
        assert!(!swap(wire::Os::Macos, wire::Os::Unspecified));
        assert!(!KeyboardPrefs::defaults(wire::Os::Macos, wire::Os::Windows).caps_lock_switches_input);
    }

    #[test]
    fn saved_keyboard_prefs_win_over_defaults() {
        let mut record = HostRecord::new("nFakeNode1CNTRL");
        record.os = wire::Os::Windows as i32;
        assert!(record.keyboard_for(wire::Os::Macos).swap_command_control);
        record.keyboard = Some(KeyboardPrefs::default());
        assert!(!record.keyboard_for(wire::Os::Macos).swap_command_control);
    }

    #[test]
    fn known_hosts_survive_a_save_and_load() {
        let dir = tempfile::tempdir().unwrap();
        let paths = TempPaths(dir.path().to_owned());
        let mut hosts = KnownHosts::default();
        let mut record = HostRecord::new("nFakeNode1CNTRL");
        record.name = "Mac mini".into();
        record.address = Some("fd7a:115c:a1e0::2".parse().unwrap());
        record.pin = Some(Fingerprint([7; 32]));
        record.keyboard = Some(KeyboardPrefs {
            swap_command_control: true,
            caps_lock_switches_input: true,
        });
        record.last_display = 2;
        record.conditions = vec![wire::HostCondition::LockedUnviewable as i32];
        record.biometric_required = true;
        hosts.remember(record.clone());
        let path = KnownHosts::path(&paths);
        openremote_store::save(&path, &hosts).unwrap();
        let loaded: KnownHosts = openremote_store::load(&path).unwrap();
        assert_eq!(loaded.record("nFakeNode1CNTRL"), record);
        assert_eq!(loaded.record("nOther"), HostRecord::new("nOther"));
        assert_eq!(record.conditions(), vec![HostCondition::LockedUnviewable]);
    }

    #[test]
    fn a_hosts_file_from_before_addresses_loads_with_every_address_unknown_and_saves_as_schema_two() {
        let dir = tempfile::tempdir().unwrap();
        let paths = TempPaths(dir.path().to_owned());
        let path = KnownHosts::path(&paths);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            r#"{"schema": 1, "hosts": {"nFakeNode1CNTRL": {"node_id": "nFakeNode1CNTRL", "name": "Mac mini", "os": 1, "pin": "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc"}}}"#,
        )
        .unwrap();
        let loaded: KnownHosts = openremote_store::load(&path).unwrap();
        let record = loaded.record("nFakeNode1CNTRL");
        assert_eq!(record.name, "Mac mini");
        assert_eq!(record.address, None);
        assert_eq!(record.pin, Some(Fingerprint([7; 32])));
        openremote_store::save(&path, &loaded).unwrap();
        let saved: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved["schema"], 2);
        assert_eq!(saved["hosts"]["nFakeNode1CNTRL"]["address"], Value::Null);
    }

    #[test]
    fn thumbnails_live_in_the_cache_under_a_safe_node_name() {
        let paths = TempPaths(PathBuf::from("/cache"));
        assert_eq!(
            KnownHosts::thumbnail_path(&paths, "n1/../x"),
            PathBuf::from("/cache/thumbnails/n1____x.png")
        );
    }
}
