use std::ops::ControlFlow;

use openremote_media::{
    Arrangement, Bytes, CallError, DisplayBackend, DisplayInfo, DisplayMode, DisplaySink, Size,
};
use serde::{Deserialize, Serialize};
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        randr::{ConnectionExt as _, NotifyMask, Rotation, SetConfig},
        xproto::{ConnectionExt as _, EventMask},
    },
    rust_connection::RustConnection,
};

use super::{
    connection::{EventThread, Session, Window, failed},
    monitors::{self, ModeChoice, Monitor},
};
use crate::{error::LinuxError, pointer::Region};

const MILLIMETERS_PER_INCH_TIMES_TEN: u32 = 254;
const PIXELS_PER_INCH_TIMES_TEN: u32 = 960;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct SavedCrtc {
    output: String,
    x: i32,
    y: i32,
    rotation: u16,
    mode_width: u32,
    mode_height: u32,
    refresh_millihz: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct SavedArrangement {
    screen_width: u16,
    screen_height: u16,
    crtcs: Vec<SavedCrtc>,
}

fn arrangement_bytes(saved: &SavedArrangement) -> Result<Arrangement, LinuxError> {
    serde_json::to_vec(saved)
        .map(|json| Arrangement(Bytes::from(json)))
        .map_err(failed("saving the display arrangement"))
}

fn saved_arrangement(arrangement: &Arrangement) -> Result<SavedArrangement, LinuxError> {
    serde_json::from_slice(&arrangement.0).map_err(failed("reading the display arrangement"))
}

pub(super) fn crtc_size(mode: Size, rotation: u16) -> Size {
    let sideways = u16::from(Rotation::ROTATE90) | u16::from(Rotation::ROTATE270);
    if rotation & sideways != 0 {
        Size::new(mode.h, mode.w)
    } else {
        mode
    }
}

pub(super) fn bounding_size(regions: &[Region]) -> (u32, u32) {
    regions.iter().fold((0, 0), |(width, height), region| {
        let right = u32::try_from(i64::from(region.x) + i64::from(region.w)).unwrap_or(0);
        let bottom = u32::try_from(i64::from(region.y) + i64::from(region.h)).unwrap_or(0);
        (width.max(right), height.max(bottom))
    })
}

pub(super) fn screen_to_fit(
    current: (u16, u16),
    needed: (u32, u32),
    largest: (u16, u16),
) -> Result<Option<(u16, u16)>, LinuxError> {
    let width = u32::from(current.0).max(needed.0);
    let height = u32::from(current.1).max(needed.1);
    if width > u32::from(largest.0) || height > u32::from(largest.1) {
        return Err(LinuxError::failed(
            "resizing the screen",
            "the layout is larger than the X server allows",
        ));
    }
    let grown = (
        u16::try_from(width).unwrap_or(u16::MAX),
        u16::try_from(height).unwrap_or(u16::MAX),
    );
    Ok((grown != current).then_some(grown))
}

fn millimeters(pixels: u16) -> u32 {
    u32::from(pixels) * MILLIMETERS_PER_INCH_TIMES_TEN / PIXELS_PER_INCH_TIMES_TEN
}

pub(super) fn infos(conn: &RustConnection, root: Window) -> Result<Vec<DisplayInfo>, LinuxError> {
    let scale = monitors::scale_milli(conn, root);
    Ok(monitors::list(conn, root)?
        .iter()
        .map(|monitor| monitor.info(scale))
        .collect())
}

fn screen_size(conn: &RustConnection, root: Window) -> Result<(u16, u16), LinuxError> {
    let what = "reading the screen size";
    let geometry = conn
        .get_geometry(root)
        .map_err(failed(what))?
        .reply()
        .map_err(failed(what))?;
    Ok((geometry.width, geometry.height))
}

fn set_screen_size(
    conn: &RustConnection,
    root: Window,
    (width, height): (u16, u16),
) -> Result<(), LinuxError> {
    let what = "resizing the screen";
    conn.randr_set_screen_size(root, width, height, millimeters(width), millimeters(height))
        .map_err(failed(what))?
        .check()
        .map_err(failed(what))
}

fn output_modes(conn: &RustConnection, root: Window, output: u32) -> Result<Vec<ModeChoice>, LinuxError> {
    let what = "listing the display modes";
    let resources = conn
        .randr_get_screen_resources_current(root)
        .map_err(failed(what))?
        .reply()
        .map_err(failed(what))?;
    let info = conn
        .randr_get_output_info(output, resources.config_timestamp)
        .map_err(failed(what))?
        .reply()
        .map_err(failed(what))?;
    Ok(resources
        .modes
        .iter()
        .filter(|mode| info.modes.contains(&mode.id))
        .map(monitors::mode_choice)
        .collect())
}

fn configure(
    conn: &RustConnection,
    root: Window,
    monitor: &Monitor,
    origin: (i32, i32),
    rotation: u16,
    mode: ModeChoice,
) -> Result<(), LinuxError> {
    let what = "changing the display mode";
    let to_i16 = |value: i32| i16::try_from(value).map_err(failed(what));
    let resources = conn
        .randr_get_screen_resources_current(root)
        .map_err(failed(what))?
        .reply()
        .map_err(failed(what))?;
    let crtc = conn
        .randr_get_crtc_info(monitor.crtc, resources.config_timestamp)
        .map_err(failed(what))?
        .reply()
        .map_err(failed(what))?;
    let size = crtc_size(mode.size, rotation);
    let mut regions: Vec<Region> = monitors::list(conn, root)?
        .into_iter()
        .filter(|other| other.crtc != monitor.crtc)
        .map(|other| other.region)
        .collect();
    regions.push(Region {
        x: origin.0,
        y: origin.1,
        w: size.w,
        h: size.h,
    });
    let range = conn
        .randr_get_screen_size_range(root)
        .map_err(failed(what))?
        .reply()
        .map_err(failed(what))?;
    if let Some(grown) = screen_to_fit(
        screen_size(conn, root)?,
        bounding_size(&regions),
        (range.max_width, range.max_height),
    )? {
        set_screen_size(conn, root, grown)?;
    }
    let reply = conn
        .randr_set_crtc_config(
            monitor.crtc,
            x11rb::CURRENT_TIME,
            resources.config_timestamp,
            to_i16(origin.0)?,
            to_i16(origin.1)?,
            mode.id,
            Rotation::from(rotation),
            &crtc.outputs,
        )
        .map_err(failed(what))?
        .reply()
        .map_err(failed(what))?;
    if reply.status == SetConfig::SUCCESS {
        Ok(())
    } else {
        Err(LinuxError::failed(
            what,
            format!("the X server answered {:?}", reply.status),
        ))
    }
}

pub(super) struct X11Displays {
    session: Session,
    watcher: Option<EventThread>,
}

impl X11Displays {
    pub(super) fn new() -> Result<Self, LinuxError> {
        let session = prepared_session()?;
        Ok(Self {
            session,
            watcher: None,
        })
    }

    fn set_mode_on(&self, id: u32, mode: DisplayMode) -> Result<(), CallError> {
        let (conn, root) = (&self.session.conn, self.session.root);
        let monitor = monitors::find(conn, root, id)?.ok_or(CallError::NotFound)?;
        let modes = output_modes(conn, root, monitor.output)?;
        let target = monitors::closest_mode(&modes, mode.pixel_size, mode.refresh_millihz)
            .ok_or(LinuxError::Unavailable("any display mode"))?;
        if target.id == monitor.mode {
            return Ok(());
        }
        let origin = (monitor.region.x, monitor.region.y);
        Ok(configure(conn, root, &monitor, origin, monitor.rotation, target)?)
    }

    fn snapshot_now(&self) -> Result<Arrangement, LinuxError> {
        let (conn, root) = (&self.session.conn, self.session.root);
        let (screen_width, screen_height) = screen_size(conn, root)?;
        let crtcs = monitors::list(conn, root)?
            .into_iter()
            .map(|monitor| SavedCrtc {
                output: monitor.name,
                x: monitor.region.x,
                y: monitor.region.y,
                rotation: monitor.rotation,
                mode_width: monitor.mode_size.w,
                mode_height: monitor.mode_size.h,
                refresh_millihz: monitor.refresh_millihz,
            })
            .collect();
        arrangement_bytes(&SavedArrangement {
            screen_width,
            screen_height,
            crtcs,
        })
    }

    fn restore_now(&self, arrangement: &Arrangement) -> Result<(), LinuxError> {
        let (conn, root) = (&self.session.conn, self.session.root);
        let saved = saved_arrangement(arrangement)?;
        let current = monitors::list(conn, root)?;
        for crtc in &saved.crtcs {
            let Some(monitor) = current.iter().find(|monitor| monitor.name == crtc.output) else {
                tracing::warn!(output = %crtc.output, "an output of the saved arrangement is not active any more");
                continue;
            };
            let modes = output_modes(conn, root, monitor.output)?;
            let wanted = Size::new(crtc.mode_width, crtc.mode_height);
            let Some(mode) = monitors::closest_mode(&modes, wanted, crtc.refresh_millihz) else {
                continue;
            };
            let unchanged = mode.id == monitor.mode
                && (crtc.x, crtc.y) == (monitor.region.x, monitor.region.y)
                && crtc.rotation == monitor.rotation;
            if !unchanged {
                configure(conn, root, monitor, (crtc.x, crtc.y), crtc.rotation, mode)?;
            }
        }
        let saved_screen = (saved.screen_width, saved.screen_height);
        if screen_size(conn, root)? != saved_screen {
            set_screen_size(conn, root, saved_screen)?;
        }
        Ok(())
    }
}

fn prepared_session() -> Result<Session, LinuxError> {
    let session = Session::open(EventMask::NO_EVENT)?;
    session.require("RANDR")?;
    let what = "asking for RandR";
    session
        .conn
        .randr_query_version(1, 5)
        .map_err(failed(what))?
        .reply()
        .map_err(failed(what))?;
    Ok(session)
}

fn watch_layout(sink: Box<dyn DisplaySink>) -> Result<EventThread, LinuxError> {
    let session = prepared_session()?;
    let (conn, root) = (session.conn.clone(), session.root);
    conn.randr_select_input(
        root,
        NotifyMask::SCREEN_CHANGE | NotifyMask::CRTC_CHANGE | NotifyMask::OUTPUT_CHANGE,
    )
    .map_err(failed("watching the displays"))?;
    conn.flush().map_err(failed("watching the displays"))?;
    let mut last = infos(&conn, root)?;
    EventThread::spawn("x11-displays", &session, move |event| {
        if matches!(event, Event::RandrScreenChangeNotify(_) | Event::RandrNotify(_)) {
            match infos(&conn, root) {
                Ok(now) if now != last => {
                    last.clone_from(&now);
                    sink.changed(now);
                }
                Ok(_) => {}
                Err(error) => tracing::warn!(%error, "could not list the displays after a change"),
            }
        }
        ControlFlow::Continue(())
    })
}

impl DisplayBackend for X11Displays {
    fn displays(&self) -> Vec<DisplayInfo> {
        infos(&self.session.conn, self.session.root).unwrap_or_else(|error| {
            tracing::warn!(%error, "could not list the displays");
            Vec::new()
        })
    }

    fn watch(&mut self, sink: Box<dyn DisplaySink>) {
        self.watcher = None;
        match watch_layout(sink) {
            Ok(watcher) => self.watcher = Some(watcher),
            Err(error) => tracing::warn!(%error, "could not watch the displays"),
        }
    }

    fn set_mode(&mut self, id: u32, mode: DisplayMode) -> Result<(), CallError> {
        self.set_mode_on(id, mode)
    }

    fn create_virtual(&mut self, _mode: DisplayMode) -> Result<u32, CallError> {
        Err(CallError::Unsupported)
    }

    fn resize_virtual(&mut self, _id: u32, _mode: DisplayMode) -> Result<(), CallError> {
        Err(CallError::Unsupported)
    }

    fn destroy_virtual(&mut self, _id: u32) {}

    fn snapshot(&self) -> Arrangement {
        self.snapshot_now().unwrap_or_else(|error| {
            tracing::warn!(%error, "could not save the display arrangement");
            Arrangement::default()
        })
    }

    fn restore(&mut self, arrangement: &Arrangement) -> Result<(), CallError> {
        Ok(self.restore_now(arrangement)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sideways_rotations_swap_the_crtc_size() {
        let mode = Size::new(1920, 1080);
        assert_eq!(crtc_size(mode, u16::from(Rotation::ROTATE0)), mode);
        assert_eq!(crtc_size(mode, u16::from(Rotation::ROTATE180)), mode);
        assert_eq!(
            crtc_size(mode, u16::from(Rotation::ROTATE90)),
            Size::new(1080, 1920)
        );
        assert_eq!(
            crtc_size(mode, u16::from(Rotation::ROTATE270) | 0x10),
            Size::new(1080, 1920)
        );
    }

    fn region(x: i32, y: i32, w: u32, h: u32) -> Region {
        Region { x, y, w, h }
    }

    #[test]
    fn the_screen_must_cover_every_display() {
        assert_eq!(bounding_size(&[]), (0, 0));
        assert_eq!(
            bounding_size(&[region(0, 0, 1920, 1080), region(1920, 100, 1280, 720)]),
            (3200, 1080)
        );
        assert_eq!(bounding_size(&[region(-100, -100, 50, 50)]), (0, 0));
    }

    #[test]
    fn the_screen_only_grows_when_a_display_does_not_fit() {
        let largest = (16384, 16384);
        assert_eq!(screen_to_fit((1920, 1080), (1920, 1080), largest).unwrap(), None);
        assert_eq!(screen_to_fit((1920, 1080), (1280, 720), largest).unwrap(), None);
        assert_eq!(
            screen_to_fit((1920, 1080), (3840, 700), largest).unwrap(),
            Some((3840, 1080))
        );
    }

    #[test]
    fn a_layout_beyond_the_server_limit_is_an_error() {
        assert!(screen_to_fit((1920, 1080), (9000, 100), (8192, 8192)).is_err());
    }

    #[test]
    fn the_physical_size_assumes_96_dpi() {
        assert_eq!(millimeters(96), 25);
        assert_eq!(millimeters(1920), 508);
    }

    #[test]
    fn an_arrangement_survives_the_trip_through_bytes() {
        let saved = SavedArrangement {
            screen_width: 3840,
            screen_height: 1080,
            crtcs: vec![
                SavedCrtc {
                    output: "DP-1".to_owned(),
                    x: 0,
                    y: 0,
                    rotation: 1,
                    mode_width: 1920,
                    mode_height: 1080,
                    refresh_millihz: 143_981,
                },
                SavedCrtc {
                    output: "HDMI-1".to_owned(),
                    x: 1920,
                    y: 0,
                    rotation: 2,
                    mode_width: 1080,
                    mode_height: 1920,
                    refresh_millihz: 60_000,
                },
            ],
        };
        let bytes = arrangement_bytes(&saved).unwrap();
        assert_eq!(saved_arrangement(&bytes).unwrap(), saved);
    }

    #[test]
    fn garbage_is_not_an_arrangement() {
        assert!(saved_arrangement(&Arrangement::default()).is_err());
        assert!(saved_arrangement(&Arrangement(Bytes::from_static(b"{\"nope\":1}"))).is_err());
    }
}
