use std::{
    collections::HashSet,
    fs::{File, OpenOptions},
    io,
    os::fd::{AsFd, BorrowedFd},
    path::{Path, PathBuf},
};

use drm::{
    Device as BasicDevice,
    buffer::{DrmFourcc, DrmModifier},
    control::{Device as ControlDevice, PropertyValueSet, connector, framebuffer, from_u32, plane, property},
};
use openremote_media::{CursorShape, Point, Size};
use rustix::fs::OFlags;

use super::{
    machine::{CursorObservation, Observation},
    map,
    plan::{
        self, ConnectorFacts, Framebuffer, PlaneFacts, PlaneKind, Scanout, Tracking, cursor_point,
        pick_plane, tracked_framebuffer,
    },
};
use crate::{
    cursor::{self, Bitmap, ByteOrder},
    error::LinuxError,
    frame::{Dmabuf, INVALID_MODIFIER, Pixels, Plane},
};

const DEVICE_DIRECTORY: &str = "/dev/dri";
const CARD_PREFIX: &str = "card";
const CURSOR_SCALE_MILLI: u32 = 1000;

#[derive(Debug)]
struct PlaneProperties {
    crtc_x: Option<property::Handle>,
    crtc_y: Option<property::Handle>,
    hotspot_x: Option<property::Handle>,
    hotspot_y: Option<property::Handle>,
}

#[derive(Debug)]
struct PlaneEntry {
    handle: plane::Handle,
    facts: PlaneFacts,
    properties: PlaneProperties,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Target {
    pub(crate) connector: connector::Handle,
    pub(crate) name: String,
    pub(crate) crtc: u32,
    pub(crate) size: Size,
}

#[derive(Debug)]
pub(crate) struct Probed {
    pub(crate) handle: connector::Handle,
    pub(crate) facts: ConnectorFacts,
}

#[derive(Debug)]
pub(crate) struct Card {
    file: File,
    planes: Vec<PlaneEntry>,
}

impl AsFd for Card {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.file.as_fd()
    }
}

impl BasicDevice for Card {}
impl ControlDevice for Card {}

impl Card {
    pub(crate) fn open_preferred() -> Result<Self, LinuxError> {
        let paths = card_paths()?;
        let mut cards = Vec::new();
        let mut first_error = None;
        for path in &paths {
            match Self::open(path) {
                Ok(card) => cards.push(card),
                Err(error) => {
                    first_error.get_or_insert(error);
                }
            }
        }
        let counts: Vec<usize> = cards
            .iter()
            .map(|card| {
                card.probe_all().map_or(0, |probed| {
                    probed.iter().filter(|entry| entry.facts.connected).count()
                })
            })
            .collect();
        match plan::preferred_card(&counts) {
            Some(index) => Ok(cards.swap_remove(index)),
            None => Err(first_error.unwrap_or(LinuxError::Unavailable("a DRM device"))),
        }
    }

    pub(crate) fn open(path: &Path) -> Result<Self, LinuxError> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .map_err(|error| {
                if error.kind() == io::ErrorKind::PermissionDenied {
                    LinuxError::NotAllowed("screen capture")
                } else {
                    LinuxError::Io(error)
                }
            })?;
        let mut card = Self {
            file,
            planes: Vec::new(),
        };
        card.set_client_capability(drm::ClientCapability::UniversalPlanes, true)?;
        card.planes = card.load_planes()?;
        Ok(card)
    }

    fn load_planes(&self) -> Result<Vec<PlaneEntry>, LinuxError> {
        let resources = self.resource_handles()?;
        let mut entries = Vec::new();
        for handle in self.plane_handles()? {
            let info = self.get_plane(handle)?;
            let values = self.get_properties(handle)?;
            let mut kind = None;
            let mut properties = PlaneProperties {
                crtc_x: None,
                crtc_y: None,
                hotspot_x: None,
                hotspot_y: None,
            };
            for (&property_handle, &value) in values.iter() {
                let property = self.get_property(property_handle)?;
                match property.name().to_bytes() {
                    b"type" => kind = PlaneKind::from_raw(value),
                    b"CRTC_X" => properties.crtc_x = Some(property_handle),
                    b"CRTC_Y" => properties.crtc_y = Some(property_handle),
                    b"HOTSPOT_X" => properties.hotspot_x = Some(property_handle),
                    b"HOTSPOT_Y" => properties.hotspot_y = Some(property_handle),
                    _ => {}
                }
            }
            let Some(kind) = kind else { continue };
            let serves = resources
                .filter_crtcs(info.possible_crtcs())
                .into_iter()
                .map(u32::from)
                .collect();
            entries.push(PlaneEntry {
                handle,
                facts: PlaneFacts {
                    id: u32::from(handle),
                    kind,
                    serves,
                },
                properties,
            });
        }
        Ok(entries)
    }

    pub(crate) fn connector_count(&self) -> usize {
        self.resource_handles()
            .map_or(0, |resources| resources.connectors().len())
    }

    pub(crate) fn probe_all(&self) -> io::Result<Vec<Probed>> {
        self.resource_handles()?
            .connectors()
            .iter()
            .map(|&handle| self.probe(handle).map(|facts| Probed { handle, facts }))
            .collect()
    }

    fn probe(&self, handle: connector::Handle) -> io::Result<ConnectorFacts> {
        let info = self.get_connector(handle, false)?;
        let connected = info.state() == connector::State::Connected;
        let scanout = if connected { self.scanout(&info)? } else { None };
        Ok(ConnectorFacts {
            name: format!("{}-{}", info.interface().as_str(), info.interface_id()),
            connected,
            scanout,
        })
    }

    fn scanout(&self, info: &connector::Info) -> io::Result<Option<Scanout>> {
        let Some(encoder) = info.current_encoder() else {
            return Ok(None);
        };
        let Some(crtc_handle) = self.get_encoder(encoder)?.crtc() else {
            return Ok(None);
        };
        let crtc = self.get_crtc(crtc_handle)?;
        let Some(mode) = crtc.mode() else {
            return Ok(None);
        };
        let crtc_id = u32::from(crtc_handle);
        let (width, height) = mode.size();
        Ok(Some(Scanout {
            crtc: crtc_id,
            mode: Size::new(u32::from(width), u32::from(height)),
            refresh_millihz: plan::refresh_millihz(mode.clock(), mode.hsync().2, mode.vsync().2),
            framebuffer: self.scanout_framebuffer(crtc_id, crtc.framebuffer())?,
        }))
    }

    fn scanout_framebuffer(
        &self,
        crtc: u32,
        crtc_framebuffer: Option<framebuffer::Handle>,
    ) -> io::Result<Option<Framebuffer>> {
        let plane_framebuffer = match self.plane_entry(crtc, PlaneKind::Primary) {
            Some(entry) => self.get_plane(entry.handle)?.framebuffer(),
            None => None,
        };
        let Some(handle) = plane_framebuffer.or(crtc_framebuffer) else {
            return Ok(None);
        };
        Ok(self.get_framebuffer(handle).ok().map(|info| {
            let (w, h) = info.size();
            Framebuffer {
                id: u32::from(handle),
                size: Size::new(w, h),
            }
        }))
    }

    fn plane_entry(&self, crtc: u32, kind: PlaneKind) -> Option<&PlaneEntry> {
        let facts: Vec<PlaneFacts> = self.planes.iter().map(|entry| entry.facts.clone()).collect();
        let id = pick_plane(&facts, crtc, kind)?;
        self.planes.iter().find(|entry| entry.facts.id == id)
    }

    pub(crate) fn observe(&self, target: &Target) -> Observation {
        let tracking = self.probe(target.connector).map_or(Tracking::Lost, |facts| {
            tracked_framebuffer(&facts, target.crtc, target.size)
        });
        let framebuffer = match tracking {
            Tracking::Lost => return Observation::Gone,
            Tracking::Waiting => None,
            Tracking::Following(id) => Some(id),
        };
        Observation::Present {
            framebuffer,
            cursor: self.cursor(target).unwrap_or(CursorObservation::HIDDEN),
        }
    }

    fn cursor(&self, target: &Target) -> io::Result<CursorObservation> {
        let Some(entry) = self.plane_entry(target.crtc, PlaneKind::Cursor) else {
            return Ok(CursorObservation::HIDDEN);
        };
        let info = self.get_plane(entry.handle)?;
        let values = self.get_properties(entry.handle)?;
        let framebuffer = info.framebuffer();
        let hotspot = hotspot(&values, &entry.properties);
        let place = |handle| property_value(&values, handle).unwrap_or_default();
        Ok(CursorObservation {
            framebuffer: framebuffer.map(u32::from),
            point: cursor_point(
                place(entry.properties.crtc_x),
                place(entry.properties.crtc_y),
                hotspot.0,
                hotspot.1,
            ),
            visible: framebuffer.is_some() && info.crtc().map(u32::from) == Some(target.crtc),
        })
    }

    pub(crate) fn export(&self, framebuffer: u32) -> Result<Pixels, LinuxError> {
        let handle = framebuffer_handle(framebuffer)?;
        let info = self
            .get_planar_framebuffer(handle)
            .map_err(|error| LinuxError::failed("reading the scanout framebuffer", error))?;
        let mut planes = Vec::new();
        let mut opened = HashSet::new();
        let mut result = Ok(());
        for (index, buffer) in info.buffers().into_iter().enumerate() {
            let Some(buffer) = buffer else { continue };
            opened.insert(buffer);
            match self.buffer_to_prime_fd(buffer, OFlags::CLOEXEC.bits()) {
                Ok(fd) => planes.push(Plane {
                    fd,
                    offset: info.offsets()[index],
                    stride: info.pitches()[index],
                }),
                Err(error) => result = Err(LinuxError::Io(error)),
            }
        }
        self.close_buffers(opened);
        result?;
        let (w, h) = info.size();
        Ok(Pixels::Dmabuf(Dmabuf {
            size: Size::new(w, h),
            fourcc: info.pixel_format() as u32,
            modifier: info.modifier().map_or(INVALID_MODIFIER, u64::from),
            planes,
        }))
    }

    fn close_buffers(&self, buffers: HashSet<drm::buffer::Handle>) {
        for buffer in buffers {
            if let Err(error) = self.close_buffer(buffer) {
                tracing::debug!(%error, "closing a graphics buffer handle failed");
            }
        }
    }

    pub(crate) fn cursor_shape(&self, target: &Target) -> Result<CursorShape, LinuxError> {
        let entry = self
            .plane_entry(target.crtc, PlaneKind::Cursor)
            .ok_or(LinuxError::Unavailable("a cursor plane"))?;
        let framebuffer = self
            .get_plane(entry.handle)?
            .framebuffer()
            .ok_or(LinuxError::Unavailable("a cursor image"))?;
        let info = self
            .get_planar_framebuffer(framebuffer)
            .map_err(|error| LinuxError::failed("reading the cursor framebuffer", error))?;
        let order = cursor_order(info.pixel_format()).ok_or(LinuxError::Unavailable("this cursor format"))?;
        if info
            .modifier()
            .is_some_and(|modifier| modifier != DrmModifier::Linear)
        {
            return Err(LinuxError::Unavailable("a tiled cursor image"));
        }
        let buffer = info.buffers()[0].ok_or(LinuxError::Unavailable("a cursor buffer"))?;
        let (width, height) = info.size();
        let stride = info.pitches()[0];
        let offset = info.offsets()[0] as usize;
        let length = offset + stride as usize * height as usize;
        let fd = self.buffer_to_prime_fd(buffer, OFlags::CLOEXEC.bits());
        self.close_buffers(HashSet::from([buffer]));
        let bytes = map::read_dmabuf(fd?.as_fd(), length)?;
        let values = self.get_properties(entry.handle)?;
        let (hotspot_x, hotspot_y) = hotspot(&values, &entry.properties);
        let bitmap = Bitmap {
            width,
            height,
            stride: stride as usize,
            pixels: &bytes[offset..],
            order,
        };
        cursor::shape(&bitmap, cursor_hotspot(hotspot_x, hotspot_y), CURSOR_SCALE_MILLI)
            .ok_or(LinuxError::Unavailable("a readable cursor image"))
    }
}

fn card_paths() -> Result<Vec<PathBuf>, LinuxError> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(DEVICE_DIRECTORY)
        .map_err(|_| LinuxError::Unavailable("a DRM device"))?
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(CARD_PREFIX))
        .map(|entry| entry.path())
        .collect();
    paths.sort();
    Ok(paths)
}

fn framebuffer_handle(id: u32) -> Result<framebuffer::Handle, LinuxError> {
    from_u32(id).ok_or(LinuxError::Unavailable("a scanout framebuffer"))
}

fn property_value(values: &PropertyValueSet, handle: Option<property::Handle>) -> Option<u64> {
    let handle = handle?;
    values
        .iter()
        .find(|(candidate, _)| **candidate == handle)
        .map(|(_, value)| *value)
}

fn hotspot(values: &PropertyValueSet, properties: &PlaneProperties) -> (u64, u64) {
    (
        property_value(values, properties.hotspot_x).unwrap_or_default(),
        property_value(values, properties.hotspot_y).unwrap_or_default(),
    )
}

fn cursor_hotspot(x: u64, y: u64) -> Point {
    Point {
        x: plan::signed(x),
        y: plan::signed(y),
    }
}

pub(crate) fn cursor_order(format: DrmFourcc) -> Option<ByteOrder> {
    match format {
        DrmFourcc::Argb8888 => Some(ByteOrder::Bgra),
        DrmFourcc::Abgr8888 => Some(ByteOrder::Rgba),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_premultiplied_alpha_formats_are_read_as_cursor_images() {
        assert_eq!(cursor_order(DrmFourcc::Argb8888), Some(ByteOrder::Bgra));
        assert_eq!(cursor_order(DrmFourcc::Abgr8888), Some(ByteOrder::Rgba));
        assert_eq!(cursor_order(DrmFourcc::Xrgb8888), None);
    }

    #[test]
    fn a_zero_framebuffer_id_is_no_framebuffer() {
        assert!(framebuffer_handle(0).is_err());
        assert!(framebuffer_handle(5).is_ok());
    }

    #[test]
    fn hotspots_are_plain_coordinates() {
        assert_eq!(cursor_hotspot(3, 4), Point { x: 3, y: 4 });
    }

    #[test]
    #[ignore = "needs a DRM device with a connected, lit connector and root"]
    fn a_lit_connector_is_listed_observed_and_exported_as_a_dmabuf() {
        let card = Card::open_preferred().unwrap();
        let facts: Vec<_> = card
            .probe_all()
            .unwrap()
            .into_iter()
            .map(|entry| entry.facts)
            .collect();
        let shown = plan::displays(&facts, &[]);
        assert!(!shown.is_empty(), "{facts:?}");
        let probed = card.probe_all().unwrap();
        let entry = probed
            .iter()
            .find(|entry| entry.facts.name == shown[0].name)
            .unwrap();
        let target = Target {
            connector: entry.handle,
            name: shown[0].name.clone(),
            crtc: shown[0].crtc,
            size: shown[0].size,
        };
        let Observation::Present {
            framebuffer: Some(id),
            ..
        } = card.observe(&target)
        else {
            panic!("nothing is scanned out on {}", target.name);
        };
        let Pixels::Dmabuf(dmabuf) = card.export(id).unwrap() else {
            panic!("a scanout buffer is a dmabuf");
        };
        assert_eq!(dmabuf.size, target.size);
        assert!(!dmabuf.planes.is_empty());
        assert!(dmabuf.planes[0].stride >= target.size.w * 4);
    }
}
