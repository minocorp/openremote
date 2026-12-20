use std::collections::HashMap;

use gtk::{gdk, gdk_pixbuf, graphene, prelude::*};
use openremote_platform_linux::PointerWarp;
use openremote_proto::{ui, wire};

const HIDDEN: &str = "none";
const ONE_TO_ONE_MILLI: u32 = 1000;

#[derive(Debug)]
pub(crate) struct RemoteCursor {
    shapes: HashMap<u64, gdk::Cursor>,
    pointer: gtk::EventControllerMotion,
    warp: PointerWarp,
}

impl RemoteCursor {
    pub(crate) fn over(surface: &impl IsA<gtk::Widget>) -> Self {
        let pointer = gtk::EventControllerMotion::new();
        surface.add_controller(pointer.clone());
        Self {
            shapes: HashMap::new(),
            pointer,
            warp: PointerWarp::default(),
        }
    }

    pub(crate) fn apply(&mut self, surface: &impl IsA<gtk::Widget>, update: &ui::cursor_update::Update) {
        match update {
            ui::cursor_update::Update::Shape(shape) => {
                if let Some(cursor) = cursor(shape) {
                    self.shapes.insert(shape.id, cursor);
                } else {
                    tracing::debug!("a cursor shape did not decode");
                }
            }
            ui::cursor_update::Update::Set(set) => match self.shapes.get(&set.id).filter(|_| set.visible) {
                Some(cursor) => surface.set_cursor(Some(cursor)),
                None => surface.set_cursor_from_name(Some(HIDDEN)),
            },
            ui::cursor_update::Update::Moved(point) => {
                if self.pointer.contains_pointer() {
                    self.warp_to(surface.upcast_ref(), *point);
                }
            }
        }
    }

    fn warp_to(&mut self, surface: &gtk::Widget, point: ui::SurfacePoint) {
        let Some(native) = surface.native() else {
            return;
        };
        let Some(at) = surface.compute_point(&native, &graphene::Point::new(point.x, point.y)) else {
            return;
        };
        let Some(native_surface) = native.surface() else {
            return;
        };
        let (left, top) = native.surface_transform();
        let moved = self
            .warp
            .warp(&native_surface, f64::from(at.x()) + left, f64::from(at.y()) + top);
        if let Err(error) = moved {
            tracing::debug!(%error, "the pointer stays where it is");
        }
    }
}

fn cursor(shape: &wire::CursorShape) -> Option<gdk::Cursor> {
    let loader = gdk_pixbuf::PixbufLoader::new();
    let scale_milli = shape.scale_milli;
    loader.connect_size_prepared(move |loader, width, height| {
        loader.set_size(
            logical(width, scale_milli).max(1),
            logical(height, scale_milli).max(1),
        );
    });
    loader.write(&shape.png).ok()?;
    loader.close().ok()?;
    let texture = gdk::Texture::for_pixbuf(&loader.pixbuf()?);
    Some(gdk::Cursor::from_texture(
        &texture,
        logical(i32::try_from(shape.hotspot_x).ok()?, scale_milli),
        logical(i32::try_from(shape.hotspot_y).ok()?, scale_milli),
        None,
    ))
}

#[allow(clippy::cast_possible_truncation)]
fn logical(pixels: i32, scale_milli: u32) -> i32 {
    let scale = f64::from(scale_milli.max(ONE_TO_ONE_MILLI)) / f64::from(ONE_TO_ONE_MILLI);
    (f64::from(pixels) / scale).round() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_pixels_shrink_to_the_size_the_host_shows_them_at() {
        let cases = [
            (64, 2000, 32),
            (32, 1000, 32),
            (48, 1500, 32),
            (7, 2000, 4),
            (32, 500, 32),
            (32, 0, 32),
        ];
        for (pixels, scale_milli, expected) in cases {
            assert_eq!(
                logical(pixels, scale_milli),
                expected,
                "{pixels} at {scale_milli}"
            );
        }
    }
}
