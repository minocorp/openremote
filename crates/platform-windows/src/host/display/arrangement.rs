use serde::{Deserialize, Serialize};

const VERSION: u8 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Adapter {
    pub(crate) low: u32,
    pub(crate) high: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Rational {
    pub(crate) numerator: u32,
    pub(crate) denominator: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Region {
    pub(crate) width: u32,
    pub(crate) height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Source {
    pub(crate) adapter: Adapter,
    pub(crate) id: u32,
    pub(crate) mode_index: u32,
    pub(crate) status: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Target {
    pub(crate) adapter: Adapter,
    pub(crate) id: u32,
    pub(crate) mode_index: u32,
    pub(crate) output_technology: i32,
    pub(crate) rotation: i32,
    pub(crate) scaling: i32,
    pub(crate) refresh: Rational,
    pub(crate) scan_line_ordering: i32,
    pub(crate) available: bool,
    pub(crate) status: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Path {
    pub(crate) source: Source,
    pub(crate) target: Target,
    pub(crate) flags: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum ModeKind {
    Source {
        width: u32,
        height: u32,
        pixel_format: i32,
        x: i32,
        y: i32,
    },
    Target {
        pixel_rate: u64,
        horizontal_sync: Rational,
        vertical_sync: Rational,
        active: Region,
        total: Region,
        video_standard: u32,
        scan_line_ordering: i32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Mode {
    pub(crate) adapter: Adapter,
    pub(crate) id: u32,
    pub(crate) kind: ModeKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct NamedAdapter {
    pub(crate) adapter: Adapter,
    pub(crate) device_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub(crate) struct Layout {
    pub(crate) adapters: Vec<NamedAdapter>,
    pub(crate) paths: Vec<Path>,
    pub(crate) modes: Vec<Mode>,
}

impl Layout {
    pub(crate) fn adapters_in_use(&self) -> Vec<Adapter> {
        let mut adapters = Vec::new();
        let used = self
            .paths
            .iter()
            .flat_map(|path| [path.source.adapter, path.target.adapter])
            .chain(self.modes.iter().map(|mode| mode.adapter));
        for adapter in used {
            if !adapters.contains(&adapter) {
                adapters.push(adapter);
            }
        }
        adapters
    }

    pub(crate) fn relocated(&self, current: &[NamedAdapter]) -> Result<Self, ArrangementError> {
        let moved = |saved: Adapter| -> Result<Adapter, ArrangementError> {
            let device_path = self
                .adapters
                .iter()
                .find(|named| named.adapter == saved)
                .map(|named| &named.device_path)
                .ok_or(ArrangementError::Malformed)?;
            current
                .iter()
                .find(|named| named.device_path.eq_ignore_ascii_case(device_path))
                .map(|named| named.adapter)
                .ok_or(ArrangementError::MissingAdapter)
        };
        let mut layout = self.clone();
        for path in &mut layout.paths {
            path.source.adapter = moved(path.source.adapter)?;
            path.target.adapter = moved(path.target.adapter)?;
        }
        for mode in &mut layout.modes {
            mode.adapter = moved(mode.adapter)?;
        }
        for named in &mut layout.adapters {
            named.adapter = moved(named.adapter)?;
        }
        Ok(layout)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum ArrangementError {
    #[error("no display arrangement was saved")]
    Empty,
    #[error("display arrangement version {0} is not supported")]
    Version(u8),
    #[error("the saved display arrangement is malformed")]
    Malformed,
    #[error("a display adapter in the saved arrangement is gone")]
    MissingAdapter,
}

pub(crate) fn encode(layout: &Layout) -> Option<Vec<u8>> {
    postcard::to_extend(layout, vec![VERSION]).ok()
}

pub(crate) fn decode(bytes: &[u8]) -> Result<Layout, ArrangementError> {
    let (&version, body) = bytes.split_first().ok_or(ArrangementError::Empty)?;
    if version != VERSION {
        return Err(ArrangementError::Version(version));
    }
    match postcard::take_from_bytes(body) {
        Ok((layout, [])) => Ok(layout),
        Ok(_) | Err(_) => Err(ArrangementError::Malformed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ADAPTER: Adapter = Adapter {
        low: 0x0001_2345,
        high: 0,
    };
    const DEVICE_PATH: &str = r"\\?\PCI#VEN_1234&DEV_5678#0#{5b45201d-f2f2-4f3b-85bb-30ff1f953599}";

    fn path(source: u32, target: u32, source_mode: u32, target_mode: u32) -> Path {
        Path {
            source: Source {
                adapter: ADAPTER,
                id: source,
                mode_index: source_mode,
                status: 1,
            },
            target: Target {
                adapter: ADAPTER,
                id: target,
                mode_index: target_mode,
                output_technology: 5,
                rotation: 1,
                scaling: 1,
                refresh: Rational {
                    numerator: 60_000,
                    denominator: 1001,
                },
                scan_line_ordering: 1,
                available: true,
                status: 1,
            },
            flags: 1,
        }
    }

    fn named(adapter: Adapter, device_path: &str) -> NamedAdapter {
        NamedAdapter {
            adapter,
            device_path: device_path.to_owned(),
        }
    }

    fn layout() -> Layout {
        Layout {
            adapters: vec![named(ADAPTER, DEVICE_PATH)],
            paths: vec![path(0, 256, 0, 1), path(1, 257, 2, 3)],
            modes: vec![
                Mode {
                    adapter: ADAPTER,
                    id: 0,
                    kind: ModeKind::Source {
                        width: 2560,
                        height: 1440,
                        pixel_format: 4,
                        x: 0,
                        y: 0,
                    },
                },
                Mode {
                    adapter: ADAPTER,
                    id: 256,
                    kind: ModeKind::Target {
                        pixel_rate: 241_500_000,
                        horizontal_sync: Rational {
                            numerator: 88_787,
                            denominator: 1,
                        },
                        vertical_sync: Rational {
                            numerator: 60_000,
                            denominator: 1001,
                        },
                        active: Region {
                            width: 2560,
                            height: 1440,
                        },
                        total: Region {
                            width: 2720,
                            height: 1481,
                        },
                        video_standard: 255,
                        scan_line_ordering: 1,
                    },
                },
                Mode {
                    adapter: ADAPTER,
                    id: 1,
                    kind: ModeKind::Source {
                        width: 1920,
                        height: 1080,
                        pixel_format: 4,
                        x: -1920,
                        y: 180,
                    },
                },
            ],
        }
    }

    #[test]
    fn a_layout_survives_encoding_and_decoding() {
        let original = layout();

        let bytes = encode(&original).unwrap();

        assert_eq!(bytes[0], VERSION);
        assert_eq!(decode(&bytes), Ok(original));
    }

    #[test]
    fn a_layout_lists_each_adapter_it_uses_once() {
        assert_eq!(layout().adapters_in_use(), vec![ADAPTER]);
    }

    #[test]
    fn restoring_after_a_reboot_moves_every_record_to_the_new_adapter_id() {
        let rebooted = Adapter {
            low: 0x0009_8765,
            high: 0,
        };
        let other = named(Adapter { low: 7, high: 0 }, r"\\?\ROOT#DISPLAY#0000#{guid}");

        let relocated = layout()
            .relocated(&[other, named(rebooted, &DEVICE_PATH.to_lowercase())])
            .unwrap();

        assert_eq!(relocated.adapters_in_use(), vec![rebooted]);
        assert_eq!(relocated.adapters, vec![named(rebooted, DEVICE_PATH)]);
        assert_eq!(relocated.paths.len(), 2);
        assert_eq!(relocated.modes.len(), 3);
    }

    #[test]
    fn restoring_without_a_saved_adapter_fails() {
        let other = named(Adapter { low: 7, high: 0 }, r"\\?\ROOT#DISPLAY#0000#{guid}");

        assert_eq!(
            layout().relocated(&[other]),
            Err(ArrangementError::MissingAdapter)
        );
    }

    #[test]
    fn an_adapter_without_a_saved_name_is_malformed() {
        let mut unnamed = layout();
        unnamed.adapters.clear();

        assert_eq!(
            unnamed.relocated(&[named(ADAPTER, DEVICE_PATH)]),
            Err(ArrangementError::Malformed)
        );
    }

    #[test]
    fn an_empty_arrangement_is_reported_as_never_saved() {
        assert_eq!(decode(&[]), Err(ArrangementError::Empty));
    }

    #[test]
    fn an_arrangement_from_another_version_is_refused() {
        let mut bytes = encode(&layout()).unwrap();
        bytes[0] = VERSION + 1;

        assert_eq!(decode(&bytes), Err(ArrangementError::Version(VERSION + 1)));
    }

    #[test]
    fn garbage_and_truncated_or_padded_bytes_are_malformed() {
        let bytes = encode(&layout()).unwrap();
        let mut padded = bytes.clone();
        padded.push(0);
        let cases = [
            ("garbage", vec![VERSION, 0xff, 0xff, 0xff, 0xff, 0xff]),
            ("truncated", bytes[..bytes.len() - 3].to_vec()),
            ("padded", padded),
        ];
        for (case, bytes) in cases {
            assert_eq!(decode(&bytes), Err(ArrangementError::Malformed), "{case}");
        }
    }
}
