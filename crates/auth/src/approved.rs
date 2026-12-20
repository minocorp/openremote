use openremote_store::{Document, Format};
use serde::{Deserialize, Serialize};

use crate::Fingerprint;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovedDevice {
    #[serde(with = "base64_bytes")]
    pub public_key: Vec<u8>,
    pub device_name: String,
    pub user_name: String,
    pub approved_unix_s: u64,
}

impl ApprovedDevice {
    pub fn key(&self) -> Fingerprint {
        Fingerprint::of(&self.public_key)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovedDevices {
    #[serde(default)]
    devices: Vec<ApprovedDevice>,
}

impl ApprovedDevices {
    pub fn devices(&self) -> &[ApprovedDevice] {
        &self.devices
    }

    pub fn contains(&self, public_key: &[u8]) -> bool {
        self.devices.iter().any(|device| device.public_key == public_key)
    }

    pub(crate) fn add(&mut self, device: ApprovedDevice) {
        self.devices.retain(|known| known.public_key != device.public_key);
        self.devices.push(device);
    }

    pub(crate) fn remove(&mut self, key: Fingerprint) -> bool {
        let before = self.devices.len();
        self.devices.retain(|device| device.key() != key);
        self.devices.len() != before
    }
}

impl Document for ApprovedDevices {
    const FORMAT: Format = Format::Json;
}

mod base64_bytes {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    use serde::de::Error as _;
    use serde::{Deserialize, Deserializer, Serializer};

    pub(super) fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&STANDARD.encode(bytes))
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        STANDARD
            .decode(String::deserialize(deserializer)?)
            .map_err(D::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn device(public_key: &[u8], device_name: &str) -> ApprovedDevice {
        ApprovedDevice {
            public_key: public_key.to_vec(),
            device_name: device_name.to_owned(),
            user_name: "Alice Example".to_owned(),
            approved_unix_s: 1_797_638_400,
        }
    }

    #[test]
    fn devices_are_looked_up_by_public_key_and_removed_by_its_fingerprint() {
        let mut devices = ApprovedDevices::default();
        devices.add(device(b"ipad-key", "iPad"));
        devices.add(device(b"laptop-key", "ThinkPad"));

        assert!(devices.contains(b"ipad-key"));
        assert!(!devices.contains(b"phone-key"));
        assert!(devices.remove(Fingerprint::of(b"ipad-key")));
        assert!(!devices.contains(b"ipad-key"));
        assert!(!devices.remove(Fingerprint::of(b"ipad-key")));
        assert_eq!(devices.devices().len(), 1);
    }

    #[test]
    fn approving_a_key_again_replaces_its_entry() {
        let mut devices = ApprovedDevices::default();
        devices.add(device(b"ipad-key", "iPad"));
        devices.add(device(b"ipad-key", "Alice's iPad"));

        assert_eq!(devices.devices(), &[device(b"ipad-key", "Alice's iPad")]);
    }

    #[test]
    fn the_list_is_a_versioned_json_document() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("host/approved-devices.json");
        let mut devices = ApprovedDevices::default();
        devices.add(device(b"ipad-key", "iPad"));

        openremote_store::save(&path, &devices).unwrap();

        let raw: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            raw,
            json!({
                "schema": 1,
                "devices": [{
                    "public_key": "aXBhZC1rZXk=",
                    "device_name": "iPad",
                    "user_name": "Alice Example",
                    "approved_unix_s": 1_797_638_400
                }]
            })
        );
        assert_eq!(openremote_store::load::<ApprovedDevices>(&path).unwrap(), devices);
    }

    #[test]
    fn a_device_key_is_the_fingerprint_of_its_public_key() {
        assert_eq!(device(b"ipad-key", "iPad").key(), Fingerprint::of(b"ipad-key"));
    }
}
