use std::{
    fs::File,
    os::{fd::OwnedFd, unix::fs::FileExt},
};

use openremote_media::{Rect, Size};
use x11rb::{
    connection::{Connection, RequestConnection},
    protocol::{
        damage::{ConnectionExt as _, ReportLevel},
        shm::{ConnectionExt as _, Seg},
        xfixes::ConnectionExt as _,
        xproto::{ConnectionExt as _, ImageFormat, ImageOrder},
    },
    rust_connection::RustConnection,
};

use super::connection::{Window, failed};
use crate::{
    damage::Damage,
    error::LinuxError,
    frame::{Memory, XBGR8888, XRGB8888},
    pointer::Region,
};

const BYTES_PER_PIXEL: u32 = 4;
const SHM_FD_PASSING_MINOR: u16 = 2;
const ALL_PLANES: u32 = u32::MAX;

pub(super) fn fourcc_for(
    depth: u8,
    bits_per_pixel: u8,
    byte_order: ImageOrder,
    masks: (u32, u32, u32),
) -> Option<u32> {
    let true_color_32 =
        matches!(depth, 24 | 32) && bits_per_pixel == 32 && byte_order == ImageOrder::LSB_FIRST;
    match masks {
        (0x00ff_0000, 0x0000_ff00, 0x0000_00ff) if true_color_32 => Some(XRGB8888),
        (0x0000_00ff, 0x0000_ff00, 0x00ff_0000) if true_color_32 => Some(XBGR8888),
        _ => None,
    }
}

pub(super) fn root_fourcc(conn: &RustConnection, root: Window) -> Result<u32, LinuxError> {
    let setup = conn.setup();
    let screen = setup
        .roots
        .iter()
        .find(|screen| screen.root == root)
        .ok_or(LinuxError::Unavailable("the X root window"))?;
    let visual = screen
        .allowed_depths
        .iter()
        .flat_map(|depth| depth.visuals.iter())
        .find(|visual| visual.visual_id == screen.root_visual)
        .ok_or(LinuxError::Unavailable("the root visual"))?;
    let bits_per_pixel = setup
        .pixmap_formats
        .iter()
        .find(|format| format.depth == screen.root_depth)
        .map_or(0, |format| format.bits_per_pixel);
    fourcc_for(
        screen.root_depth,
        bits_per_pixel,
        setup.image_byte_order,
        (visual.red_mask, visual.green_mask, visual.blue_mask),
    )
    .ok_or(LinuxError::Unavailable("a 32-bit true color root visual"))
}

pub(super) fn dirty_rects(rects: &[(i16, i16, u16, u16)], region: Region, size: Size) -> Vec<Rect> {
    let relative = rects
        .iter()
        .map(|&(x, y, w, h)| {
            (
                i32::from(x) - region.x,
                i32::from(y) - region.y,
                u32::from(w),
                u32::from(h),
            )
        })
        .collect();
    Damage::Regions(relative).rects(size)
}

#[derive(Debug)]
struct SharedBuffer {
    seg: Seg,
    file: File,
    capacity: usize,
}

#[derive(Debug)]
pub(super) struct Grabber {
    root: Window,
    fourcc: u32,
    shared: Option<SharedBuffer>,
    shm_usable: bool,
}

impl Grabber {
    pub(super) fn new(conn: &RustConnection, root: Window) -> Result<Self, LinuxError> {
        let fourcc = root_fourcc(conn, root)?;
        let shm_usable = conn
            .extension_information(x11rb::protocol::shm::X11_EXTENSION_NAME)
            .ok()
            .flatten()
            .is_some()
            && conn
                .shm_query_version()
                .ok()
                .and_then(|cookie| cookie.reply().ok())
                .is_some_and(|version| {
                    version.major_version > 1 || version.minor_version >= SHM_FD_PASSING_MINOR
                });
        Ok(Self {
            root,
            fourcc,
            shared: None,
            shm_usable,
        })
    }

    pub(super) fn grab(&mut self, conn: &RustConnection, region: Region) -> Result<Memory, LinuxError> {
        let width = u16::try_from(region.w).map_err(failed("capturing the screen"))?;
        let height = u16::try_from(region.h).map_err(failed("capturing the screen"))?;
        let (x, y) = (
            i16::try_from(region.x).map_err(failed("capturing the screen"))?,
            i16::try_from(region.y).map_err(failed("capturing the screen"))?,
        );
        let stride = region.w * BYTES_PER_PIXEL;
        let length = stride as usize * region.h as usize;
        let root = self.root;
        let data = if let Some(shared) = self.shared_buffer(conn, length) {
            conn.shm_get_image(
                root,
                x,
                y,
                width,
                height,
                ALL_PLANES,
                ImageFormat::Z_PIXMAP.into(),
                shared.seg,
                0,
            )
            .map_err(failed("capturing the screen"))?
            .reply()
            .map_err(failed("capturing the screen"))?;
            let mut data = vec![0; length];
            shared.file.read_exact_at(&mut data, 0)?;
            data
        } else {
            let reply = conn
                .get_image(ImageFormat::Z_PIXMAP, root, x, y, width, height, ALL_PLANES)
                .map_err(failed("capturing the screen"))?
                .reply()
                .map_err(failed("capturing the screen"))?;
            if reply.data.len() != length {
                return Err(LinuxError::failed(
                    "capturing the screen",
                    "the server returned an unexpected pixel format",
                ));
            }
            reply.data
        };
        Ok(Memory {
            size: Size::new(region.w, region.h),
            fourcc: self.fourcc,
            stride,
            data,
        })
    }

    fn shared_buffer(&mut self, conn: &RustConnection, length: usize) -> Option<&SharedBuffer> {
        if !self.shm_usable {
            return None;
        }
        if self.shared.as_ref().is_none_or(|shared| shared.capacity < length) {
            match attach(conn, length) {
                Ok(shared) => {
                    if let Some(old) = self.shared.replace(shared) {
                        let _ = conn.shm_detach(old.seg);
                    }
                }
                Err(error) => {
                    tracing::warn!(%error, "shared memory capture is not usable, falling back to GetImage");
                    self.shm_usable = false;
                    return None;
                }
            }
        }
        self.shared.as_ref()
    }
}

fn attach(conn: &RustConnection, length: usize) -> Result<SharedBuffer, LinuxError> {
    let what = "attaching shared memory";
    let memory = rustix::fs::memfd_create("openremote-x11-capture", rustix::fs::MemfdFlags::CLOEXEC)
        .map_err(failed(what))?;
    rustix::fs::ftruncate(&memory, length as u64).map_err(failed(what))?;
    let file = File::from(memory);
    let seg = conn.generate_id().map_err(failed(what))?;
    let for_server = OwnedFd::from(file.try_clone()?);
    conn.shm_attach_fd(seg, for_server, false)
        .map_err(failed(what))?
        .check()
        .map_err(failed(what))?;
    Ok(SharedBuffer {
        seg,
        file,
        capacity: length,
    })
}

#[derive(Debug)]
pub(super) struct DamageTracker {
    damage: u32,
    region: u32,
}

impl DamageTracker {
    pub(super) fn new(conn: &RustConnection, root: Window) -> Result<Self, LinuxError> {
        let what = "watching the screen for changes";
        conn.damage_query_version(1, 1)
            .map_err(failed(what))?
            .reply()
            .map_err(failed(what))?;
        conn.xfixes_query_version(5, 0)
            .map_err(failed(what))?
            .reply()
            .map_err(failed(what))?;
        let damage = conn.generate_id().map_err(failed(what))?;
        let region = conn.generate_id().map_err(failed(what))?;
        conn.xfixes_create_region(region, &[]).map_err(failed(what))?;
        conn.damage_create(damage, root, ReportLevel::NON_EMPTY)
            .map_err(failed(what))?
            .check()
            .map_err(failed(what))?;
        Ok(Self { damage, region })
    }

    pub(super) fn take(&self, conn: &RustConnection) -> Result<Vec<(i16, i16, u16, u16)>, LinuxError> {
        let what = "reading the damaged area";
        conn.damage_subtract(self.damage, x11rb::NONE, self.region)
            .map_err(failed(what))?;
        let rectangles = conn
            .xfixes_fetch_region(self.region)
            .map_err(failed(what))?
            .reply()
            .map_err(failed(what))?
            .rectangles;
        Ok(rectangles
            .into_iter()
            .map(|rectangle| (rectangle.x, rectangle.y, rectangle.width, rectangle.height))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn little_endian_true_color_visuals_map_to_drm_formats() {
        let rgb = (0x00ff_0000, 0x0000_ff00, 0x0000_00ff);
        let bgr = (0x0000_00ff, 0x0000_ff00, 0x00ff_0000);
        assert_eq!(fourcc_for(24, 32, ImageOrder::LSB_FIRST, rgb), Some(XRGB8888));
        assert_eq!(fourcc_for(32, 32, ImageOrder::LSB_FIRST, rgb), Some(XRGB8888));
        assert_eq!(fourcc_for(24, 32, ImageOrder::LSB_FIRST, bgr), Some(XBGR8888));
    }

    #[test]
    fn other_visuals_are_refused() {
        let rgb = (0x00ff_0000, 0x0000_ff00, 0x0000_00ff);
        assert_eq!(fourcc_for(24, 32, ImageOrder::MSB_FIRST, rgb), None);
        assert_eq!(
            fourcc_for(16, 16, ImageOrder::LSB_FIRST, (0xf800, 0x07e0, 0x001f)),
            None
        );
        assert_eq!(fourcc_for(24, 24, ImageOrder::LSB_FIRST, rgb), None);
        assert_eq!(fourcc_for(8, 8, ImageOrder::LSB_FIRST, (0, 0, 0)), None);
    }

    #[test]
    fn damage_is_made_relative_to_the_display_and_clipped_to_it() {
        let region = Region {
            x: 1920,
            y: 0,
            w: 1280,
            h: 720,
        };
        let size = Size::new(1280, 720);
        let rects = dirty_rects(
            &[
                (100, 50, 10, 10),
                (1900, 0, 40, 10),
                (0, 0, 500, 500),
                (3000, 700, 500, 100),
            ],
            region,
            size,
        );
        assert_eq!(
            rects,
            vec![Rect::new(0, 0, 20, 10), Rect::new(1080, 700, 200, 20),]
        );
    }

    #[test]
    fn damage_on_other_displays_leaves_nothing_to_send() {
        let region = Region {
            x: 1920,
            y: 0,
            w: 1280,
            h: 720,
        };
        assert_eq!(
            dirty_rects(&[(0, 0, 1920, 1080)], region, Size::new(1280, 720)),
            Vec::<Rect>::new()
        );
        assert_eq!(dirty_rects(&[], region, Size::new(1280, 720)), Vec::<Rect>::new());
    }
}
