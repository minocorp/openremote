use std::ffi::c_void;

use openremote_media::{CursorShape, Point};
use windows::Win32::{
    Foundation::RECT,
    Graphics::{
        Direct3D11::ID3D11Texture2D,
        Dxgi::{
            Common::DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO,
            DXGI_OUTDUPL_MOVE_RECT, DXGI_OUTDUPL_POINTER_SHAPE_INFO, DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR,
            DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MASKED_COLOR, DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME,
            IDXGIOutput1, IDXGIOutput5, IDXGIOutputDuplication, IDXGIResource,
        },
    },
};
use windows_core::Interface;

use crate::{
    error::{OsContext, WindowsError},
    gpu::Gpu,
    host::{
        cursor::{PointerImage, PointerKind, cursor_shape},
        dirty::DesktopRect,
    },
};

#[derive(Debug)]
pub(super) struct Duplication {
    duplication: IDXGIOutputDuplication,
    shape_buffer: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PointerState {
    pub(super) at: Point,
    pub(super) visible: bool,
}

pub(super) struct HeldFrame<'a> {
    duplication: &'a IDXGIOutputDuplication,
    pub(super) texture: Option<ID3D11Texture2D>,
    pub(super) dirty: Option<Vec<DesktopRect>>,
    pub(super) present_ticks: i64,
    pub(super) pointer: Option<PointerState>,
    pub(super) shape: Option<CursorShape>,
}

impl Drop for HeldFrame<'_> {
    fn drop(&mut self) {
        unsafe { self.duplication.ReleaseFrame() }.ok();
    }
}

impl Duplication {
    pub(super) fn open(gpu: &Gpu, output: &IDXGIOutput1) -> Result<Self, WindowsError> {
        let duplication = match output.cast::<IDXGIOutput5>() {
            Ok(output) => unsafe { output.DuplicateOutput1(&gpu.device, 0, &[DXGI_FORMAT_B8G8R8A8_UNORM]) }
                .os("IDXGIOutput5::DuplicateOutput1")?,
            Err(_) => unsafe { output.DuplicateOutput(&gpu.device) }.os("IDXGIOutput1::DuplicateOutput")?,
        };
        Ok(Self {
            duplication,
            shape_buffer: Vec::new(),
        })
    }

    pub(super) fn acquire(
        &mut self,
        timeout_ms: u32,
        scale_milli: u32,
    ) -> Result<Option<HeldFrame<'_>>, WindowsError> {
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource: Option<IDXGIResource> = None;
        match unsafe {
            self.duplication
                .AcquireNextFrame(timeout_ms, &raw mut info, &raw mut resource)
        } {
            Err(error) if error.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(None),
            acquired => acquired.os("IDXGIOutputDuplication::AcquireNextFrame")?,
        }
        let shape = if info.PointerShapeBufferSize > 0 {
            self.pointer_shape(info.PointerShapeBufferSize, scale_milli)
        } else {
            None
        };
        let mut held = HeldFrame {
            duplication: &self.duplication,
            texture: None,
            dirty: None,
            present_ticks: info.LastPresentTime,
            pointer: (info.LastMouseUpdateTime != 0).then(|| PointerState {
                at: Point {
                    x: info.PointerPosition.Position.x,
                    y: info.PointerPosition.Position.y,
                },
                visible: info.PointerPosition.Visible.as_bool(),
            }),
            shape,
        };
        if info.LastPresentTime != 0 {
            held.texture = resource.and_then(|resource| resource.cast().ok());
            held.dirty = changed_rects(held.duplication, info.TotalMetadataBufferSize);
        }
        Ok(Some(held))
    }

    fn pointer_shape(&mut self, size: u32, scale_milli: u32) -> Option<CursorShape> {
        self.shape_buffer.resize(usize::try_from(size).ok()?, 0);
        let mut needed = 0;
        let mut info = DXGI_OUTDUPL_POINTER_SHAPE_INFO::default();
        unsafe {
            self.duplication.GetFramePointerShape(
                size,
                self.shape_buffer.as_mut_ptr().cast::<c_void>(),
                &raw mut needed,
                &raw mut info,
            )
        }
        .ok()?;
        let kind = match info.Type.cast_signed() {
            kind if kind == DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MONOCHROME.0 => PointerKind::Monochrome,
            kind if kind == DXGI_OUTDUPL_POINTER_SHAPE_TYPE_COLOR.0 => PointerKind::Color,
            kind if kind == DXGI_OUTDUPL_POINTER_SHAPE_TYPE_MASKED_COLOR.0 => PointerKind::MaskedColor,
            _ => return None,
        };
        let image = PointerImage {
            kind,
            width: info.Width,
            height: info.Height,
            pitch: info.Pitch,
            data: self.shape_buffer.get(..usize::try_from(needed).ok()?)?,
        };
        let hotspot = Point {
            x: info.HotSpot.x,
            y: info.HotSpot.y,
        };
        cursor_shape(image, hotspot, scale_milli)
    }
}

fn changed_rects(duplication: &IDXGIOutputDuplication, metadata_bytes: u32) -> Option<Vec<DesktopRect>> {
    if metadata_bytes == 0 {
        return None;
    }
    let mut rects = moved_rects(duplication, metadata_bytes)?;
    rects.extend(dirty_rects(duplication, metadata_bytes)?);
    Some(rects)
}

fn moved_rects(duplication: &IDXGIOutputDuplication, metadata_bytes: u32) -> Option<Vec<DesktopRect>> {
    let capacity = usize::try_from(metadata_bytes).ok()? / size_of::<DXGI_OUTDUPL_MOVE_RECT>();
    let mut moves = vec![DXGI_OUTDUPL_MOVE_RECT::default(); capacity.max(1)];
    let mut used = 0;
    unsafe { duplication.GetFrameMoveRects(byte_size(&moves)?, moves.as_mut_ptr(), &raw mut used) }.ok()?;
    moves.truncate(usize::try_from(used).ok()? / size_of::<DXGI_OUTDUPL_MOVE_RECT>());
    Some(
        moves
            .iter()
            .map(|moved| desktop_rect(moved.DestinationRect))
            .collect(),
    )
}

fn dirty_rects(duplication: &IDXGIOutputDuplication, metadata_bytes: u32) -> Option<Vec<DesktopRect>> {
    let capacity = usize::try_from(metadata_bytes).ok()? / size_of::<RECT>();
    let mut rects = vec![RECT::default(); capacity.max(1)];
    let mut used = 0;
    unsafe { duplication.GetFrameDirtyRects(byte_size(&rects)?, rects.as_mut_ptr(), &raw mut used) }.ok()?;
    rects.truncate(usize::try_from(used).ok()? / size_of::<RECT>());
    Some(rects.into_iter().map(desktop_rect).collect())
}

fn byte_size<T>(items: &[T]) -> Option<u32> {
    u32::try_from(size_of_val(items)).ok()
}

const fn desktop_rect(rect: RECT) -> DesktopRect {
    DesktopRect {
        left: rect.left,
        top: rect.top,
        right: rect.right,
        bottom: rect.bottom,
    }
}
