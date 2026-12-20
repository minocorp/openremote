use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use openremote_media::{Arrangement, Bytes, DisplayMode, Size};
use openremote_store::{Document, Format};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

const DEFAULT_RESIDENT: ResidentDisplay = ResidentDisplay {
    width: 1_920,
    height: 1_080,
    scale_milli: 1_000,
};
const RESIDENT_REFRESH_MILLIHZ: u32 = 60_000;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct HostConfig {
    pub(crate) enabled: bool,
    pub(crate) require_biometric: bool,
    pub(crate) lock_on_end: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) resident_display: Option<ResidentDisplay>,
}

impl HostConfig {
    pub(crate) fn resident_mode(&self) -> DisplayMode {
        let resident = self.resident_display.unwrap_or(DEFAULT_RESIDENT);
        DisplayMode {
            pixel_size: Size::new(resident.width, resident.height),
            scale_milli: resident.scale_milli,
            refresh_millihz: RESIDENT_REFRESH_MILLIHZ,
        }
    }
}

impl Document for HostConfig {
    const FORMAT: Format = Format::Toml;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ResidentDisplay {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) scale_milli: u32,
}

impl From<DisplayMode> for ResidentDisplay {
    fn from(mode: DisplayMode) -> Self {
        Self {
            width: mode.pixel_size.w,
            height: mode.pixel_size.h,
            scale_milli: mode.scale_milli,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct DisplayJournal {
    #[serde(with = "optional_base64", skip_serializing_if = "Option::is_none")]
    pub(crate) arrangement: Option<Arrangement>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) session_virtual: Option<u32>,
}

impl Document for DisplayJournal {
    const FORMAT: Format = Format::Json;
}

mod optional_base64 {
    use super::{Arrangement, Bytes, Deserialize, Deserializer, Engine, STANDARD, Serializer};
    use serde::de::Error as _;

    #[allow(clippy::ref_option)]
    pub(super) fn serialize<S: Serializer>(
        arrangement: &Option<Arrangement>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match arrangement {
            Some(arrangement) => serializer.serialize_str(&STANDARD.encode(&arrangement.0)),
            None => serializer.serialize_none(),
        }
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Arrangement>, D::Error> {
        Option::<String>::deserialize(deserializer)?
            .map(|text| STANDARD.decode(text).map(|bytes| Arrangement(Bytes::from(bytes))))
            .transpose()
            .map_err(D::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use openremote_store::{load, save};

    use super::*;

    #[test]
    fn a_missing_host_file_means_a_disabled_host_with_every_option_off() {
        let dir = tempfile::tempdir().unwrap();
        let config: HostConfig = load(&dir.path().join("host.toml")).unwrap();
        assert_eq!(config, HostConfig::default());
        assert!(!config.enabled);
    }

    #[test]
    fn host_settings_and_the_resident_display_size_survive_a_save() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("host.toml");
        let config = HostConfig {
            enabled: true,
            require_biometric: true,
            lock_on_end: false,
            resident_display: Some(ResidentDisplay {
                width: 2_560,
                height: 1_440,
                scale_milli: 2_000,
            }),
        };
        save(&path, &config).unwrap();
        assert_eq!(load::<HostConfig>(&path).unwrap(), config);
        assert!(std::fs::read_to_string(&path).unwrap().contains("schema = 1"));
    }

    #[test]
    fn the_resident_display_defaults_to_full_hd_at_sixty_hertz() {
        let mode = HostConfig::default().resident_mode();
        assert_eq!(mode.pixel_size, Size::new(1_920, 1_080));
        assert_eq!((mode.scale_milli, mode.refresh_millihz), (1_000, 60_000));
    }

    #[test]
    fn the_journal_keeps_the_opaque_arrangement_and_the_session_display() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("display-journal.json");
        assert_eq!(load::<DisplayJournal>(&path).unwrap().arrangement, None);
        let journal = DisplayJournal {
            arrangement: Some(Arrangement(Bytes::from_static(b"layout"))),
            session_virtual: Some(101),
        };
        save(&path, &journal).unwrap();
        assert_eq!(load::<DisplayJournal>(&path).unwrap(), journal);
    }
}
