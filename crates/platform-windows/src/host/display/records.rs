use windows::Win32::{
    Devices::Display::{
        DISPLAYCONFIG_2DREGION, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_MODE_INFO_0,
        DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE, DISPLAYCONFIG_MODE_INFO_TYPE_TARGET, DISPLAYCONFIG_PATH_INFO,
        DISPLAYCONFIG_PATH_SOURCE_INFO, DISPLAYCONFIG_PATH_SOURCE_INFO_0, DISPLAYCONFIG_PATH_TARGET_INFO,
        DISPLAYCONFIG_PATH_TARGET_INFO_0, DISPLAYCONFIG_PIXELFORMAT, DISPLAYCONFIG_RATIONAL,
        DISPLAYCONFIG_ROTATION, DISPLAYCONFIG_SCALING, DISPLAYCONFIG_SCANLINE_ORDERING,
        DISPLAYCONFIG_SOURCE_MODE, DISPLAYCONFIG_TARGET_MODE, DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY,
        DISPLAYCONFIG_VIDEO_SIGNAL_INFO, DISPLAYCONFIG_VIDEO_SIGNAL_INFO_0,
    },
    Foundation::{LUID, POINTL},
};
use windows_core::BOOL;

use super::{
    arrangement::{Adapter, Layout, Mode, ModeKind, Path, Rational, Region, Source, Target},
    config::Config,
};

pub(crate) fn source_mode(
    config: &Config,
    path: &DISPLAYCONFIG_PATH_INFO,
) -> Option<DISPLAYCONFIG_SOURCE_MODE> {
    let mode = config.modes.get(source_mode_index(path) as usize)?;
    (mode.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE).then(|| source_mode_of(mode))
}

pub(crate) fn layout(config: &Config) -> Option<Layout> {
    Some(Layout {
        adapters: Vec::new(),
        paths: config.paths.iter().map(path_record).collect(),
        modes: config.modes.iter().map(mode_record).collect::<Option<_>>()?,
    })
}

pub(crate) fn adapters(config: &Config) -> Vec<Adapter> {
    Layout {
        paths: config.paths.iter().map(path_record).collect(),
        ..Layout::default()
    }
    .adapters_in_use()
}

pub(crate) fn config(layout: &Layout) -> Config {
    Config {
        paths: layout.paths.iter().map(path_info).collect(),
        modes: layout.modes.iter().map(mode_info).collect(),
    }
}

fn path_record(path: &DISPLAYCONFIG_PATH_INFO) -> Path {
    let source = &path.sourceInfo;
    let target = &path.targetInfo;
    Path {
        source: Source {
            adapter: adapter(source.adapterId),
            id: source.id,
            mode_index: source_mode_index(path),
            status: source.statusFlags,
        },
        target: Target {
            adapter: adapter(target.adapterId),
            id: target.id,
            mode_index: target_mode_index(path),
            output_technology: target.outputTechnology.0,
            rotation: target.rotation.0,
            scaling: target.scaling.0,
            refresh: rational(target.refreshRate),
            scan_line_ordering: target.scanLineOrdering.0,
            available: target.targetAvailable.as_bool(),
            status: target.statusFlags,
        },
        flags: path.flags,
    }
}

fn path_info(path: &Path) -> DISPLAYCONFIG_PATH_INFO {
    let source = &path.source;
    let target = &path.target;
    DISPLAYCONFIG_PATH_INFO {
        sourceInfo: DISPLAYCONFIG_PATH_SOURCE_INFO {
            adapterId: luid(source.adapter),
            id: source.id,
            Anonymous: DISPLAYCONFIG_PATH_SOURCE_INFO_0 {
                modeInfoIdx: source.mode_index,
            },
            statusFlags: source.status,
        },
        targetInfo: DISPLAYCONFIG_PATH_TARGET_INFO {
            adapterId: luid(target.adapter),
            id: target.id,
            Anonymous: DISPLAYCONFIG_PATH_TARGET_INFO_0 {
                modeInfoIdx: target.mode_index,
            },
            outputTechnology: DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY(target.output_technology),
            rotation: DISPLAYCONFIG_ROTATION(target.rotation),
            scaling: DISPLAYCONFIG_SCALING(target.scaling),
            refreshRate: display_rational(target.refresh),
            scanLineOrdering: DISPLAYCONFIG_SCANLINE_ORDERING(target.scan_line_ordering),
            targetAvailable: BOOL::from(target.available),
            statusFlags: target.status,
        },
        flags: path.flags,
    }
}

fn mode_record(mode: &DISPLAYCONFIG_MODE_INFO) -> Option<Mode> {
    let kind = match mode.infoType {
        DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE => source_kind(source_mode_of(mode)),
        DISPLAYCONFIG_MODE_INFO_TYPE_TARGET => target_kind(&target_mode_of(mode).targetVideoSignalInfo),
        _ => return None,
    };
    Some(Mode {
        adapter: adapter(mode.adapterId),
        id: mode.id,
        kind,
    })
}

fn mode_info(mode: &Mode) -> DISPLAYCONFIG_MODE_INFO {
    let mut body = DISPLAYCONFIG_MODE_INFO_0::default();
    let info_type = match mode.kind {
        ModeKind::Source {
            width,
            height,
            pixel_format,
            x,
            y,
        } => {
            body.sourceMode = DISPLAYCONFIG_SOURCE_MODE {
                width,
                height,
                pixelFormat: DISPLAYCONFIG_PIXELFORMAT(pixel_format),
                position: POINTL { x, y },
            };
            DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE
        }
        ModeKind::Target {
            pixel_rate,
            horizontal_sync,
            vertical_sync,
            active,
            total,
            video_standard,
            scan_line_ordering,
        } => {
            body.targetMode = DISPLAYCONFIG_TARGET_MODE {
                targetVideoSignalInfo: DISPLAYCONFIG_VIDEO_SIGNAL_INFO {
                    pixelRate: pixel_rate,
                    hSyncFreq: display_rational(horizontal_sync),
                    vSyncFreq: display_rational(vertical_sync),
                    activeSize: display_region(active),
                    totalSize: display_region(total),
                    Anonymous: DISPLAYCONFIG_VIDEO_SIGNAL_INFO_0 {
                        videoStandard: video_standard,
                    },
                    scanLineOrdering: DISPLAYCONFIG_SCANLINE_ORDERING(scan_line_ordering),
                },
            };
            DISPLAYCONFIG_MODE_INFO_TYPE_TARGET
        }
    };
    DISPLAYCONFIG_MODE_INFO {
        infoType: info_type,
        id: mode.id,
        adapterId: luid(mode.adapter),
        Anonymous: body,
    }
}

fn source_kind(mode: DISPLAYCONFIG_SOURCE_MODE) -> ModeKind {
    ModeKind::Source {
        width: mode.width,
        height: mode.height,
        pixel_format: mode.pixelFormat.0,
        x: mode.position.x,
        y: mode.position.y,
    }
}

fn target_kind(signal: &DISPLAYCONFIG_VIDEO_SIGNAL_INFO) -> ModeKind {
    ModeKind::Target {
        pixel_rate: signal.pixelRate,
        horizontal_sync: rational(signal.hSyncFreq),
        vertical_sync: rational(signal.vSyncFreq),
        active: region(signal.activeSize),
        total: region(signal.totalSize),
        video_standard: video_standard(signal),
        scan_line_ordering: signal.scanLineOrdering.0,
    }
}

fn source_mode_index(path: &DISPLAYCONFIG_PATH_INFO) -> u32 {
    unsafe { path.sourceInfo.Anonymous.modeInfoIdx }
}

fn target_mode_index(path: &DISPLAYCONFIG_PATH_INFO) -> u32 {
    unsafe { path.targetInfo.Anonymous.modeInfoIdx }
}

fn source_mode_of(mode: &DISPLAYCONFIG_MODE_INFO) -> DISPLAYCONFIG_SOURCE_MODE {
    unsafe { mode.Anonymous.sourceMode }
}

fn target_mode_of(mode: &DISPLAYCONFIG_MODE_INFO) -> DISPLAYCONFIG_TARGET_MODE {
    unsafe { mode.Anonymous.targetMode }
}

fn video_standard(signal: &DISPLAYCONFIG_VIDEO_SIGNAL_INFO) -> u32 {
    unsafe { signal.Anonymous.videoStandard }
}

fn adapter(luid: LUID) -> Adapter {
    Adapter {
        low: luid.LowPart,
        high: luid.HighPart,
    }
}

pub(crate) fn luid(adapter: Adapter) -> LUID {
    LUID {
        LowPart: adapter.low,
        HighPart: adapter.high,
    }
}

fn rational(value: DISPLAYCONFIG_RATIONAL) -> Rational {
    Rational {
        numerator: value.Numerator,
        denominator: value.Denominator,
    }
}

fn display_rational(value: Rational) -> DISPLAYCONFIG_RATIONAL {
    DISPLAYCONFIG_RATIONAL {
        Numerator: value.numerator,
        Denominator: value.denominator,
    }
}

fn region(value: DISPLAYCONFIG_2DREGION) -> Region {
    Region {
        width: value.cx,
        height: value.cy,
    }
}

fn display_region(value: Region) -> DISPLAYCONFIG_2DREGION {
    DISPLAYCONFIG_2DREGION {
        cx: value.width,
        cy: value.height,
    }
}
