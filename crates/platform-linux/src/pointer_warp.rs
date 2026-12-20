use gdk4_x11::X11Surface;
use gtk4::gdk::{self, prelude::*};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;

use crate::error::LinuxError;

const WHAT: &str = "moving the pointer";

#[derive(Debug, Default)]
pub struct PointerWarp {
    connection: Option<RustConnection>,
}

impl PointerWarp {
    pub fn warp(&mut self, surface: &gdk::Surface, x: f64, y: f64) -> Result<(), LinuxError> {
        let window = surface
            .downcast_ref::<X11Surface>()
            .and_then(|surface| u32::try_from(surface.xid()).ok())
            .ok_or(LinuxError::Unavailable("moving the pointer outside X11"))?;
        let (x, y) = (
            device(x, surface.scale_factor()),
            device(y, surface.scale_factor()),
        );
        let warped = self.connection(&surface.display()).and_then(|connection| {
            connection
                .warp_pointer(x11rb::NONE, window, 0, 0, 0, 0, x, y)
                .map_err(|error| LinuxError::failed(WHAT, error))?;
            connection
                .flush()
                .map_err(|error| LinuxError::failed(WHAT, error))
        });
        if warped.is_err() {
            self.connection = None;
        }
        warped
    }

    fn connection(&mut self, display: &gdk::Display) -> Result<&RustConnection, LinuxError> {
        if self.connection.is_none() {
            let (connection, _) = RustConnection::connect(Some(display.name().as_str()))
                .map_err(|error| LinuxError::failed("connecting to the X server", error))?;
            self.connection = Some(connection);
        }
        self.connection
            .as_ref()
            .ok_or(LinuxError::Unavailable("an X connection"))
    }
}

#[allow(clippy::cast_possible_truncation)]
fn device(logical: f64, scale: i32) -> i16 {
    (logical * f64::from(scale))
        .round()
        .clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface_points_become_whole_device_pixels_within_the_x_range() {
        let cases = [
            (10.4, 1, 10),
            (10.6, 1, 11),
            (10.5, 2, 21),
            (-3.2, 1, -3),
            (40_000.0, 1, i16::MAX),
            (-40_000.0, 2, i16::MIN),
        ];
        for (logical, scale, expected) in cases {
            assert_eq!(device(logical, scale), expected, "{logical} at {scale}x");
        }
    }
}

#[cfg(test)]
mod live_tests {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::Duration;

    use gtk4::glib;
    use gtk4::prelude::*;

    use super::*;
    use crate::gtk_thread::on_gtk;

    fn on_a_shown_window<T>(job: impl FnOnce(&gdk::Surface) -> T) -> T {
        let window = gtk4::Window::builder()
            .default_width(320)
            .default_height(240)
            .build();
        window.present();
        let context = glib::MainContext::default();
        let expired = Rc::new(Cell::new(false));
        let flag = Rc::clone(&expired);
        let timer = glib::timeout_add_local_once(Duration::from_secs(10), move || flag.set(true));
        while !window.is_mapped() && !expired.get() {
            context.iteration(true);
        }
        assert!(window.is_mapped(), "the window was never shown");
        timer.remove();
        let surface = window.surface().expect("a shown window has a surface");
        let answer = job(&surface);
        window.destroy();
        answer
    }

    #[test]
    #[ignore = "needs an X11 display: run under Xvfb"]
    fn on_x11_the_pointer_lands_on_the_surface_point() {
        let landed = on_gtk(|| {
            on_a_shown_window(|surface| {
                let mut warp = PointerWarp::default();
                warp.warp(surface, 50.0, 60.0).expect("warping");
                let window = u32::try_from(
                    surface
                        .downcast_ref::<X11Surface>()
                        .expect("an X11 surface")
                        .xid(),
                )
                .expect("an X window id");
                let connection = warp.connection.as_ref().expect("the warp kept its connection");
                let pointer = connection
                    .query_pointer(window)
                    .expect("asking for the pointer")
                    .reply()
                    .expect("the pointer");
                let scale = i16::try_from(surface.scale_factor()).expect("a small scale");
                (pointer.win_x, pointer.win_y, scale)
            })
        });
        assert_eq!(landed, (50 * landed.2, 60 * landed.2, landed.2));
    }

    #[test]
    #[ignore = "needs a Wayland display: run under a headless Wayland compositor"]
    fn on_wayland_moving_the_pointer_is_refused() {
        let refused =
            on_gtk(|| on_a_shown_window(|surface| PointerWarp::default().warp(surface, 50.0, 60.0)));
        assert!(matches!(refused, Err(LinuxError::Unavailable(_))), "{refused:?}");
    }
}
