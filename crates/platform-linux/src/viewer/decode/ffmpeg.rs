#![allow(unsafe_code)]

use std::{
    ffi::{c_int, c_void},
    ptr::{self, NonNull},
    slice,
    sync::Arc,
};

use ffmpeg_sys_next as ff;
use openremote_media::{Chroma, Codec, Size};

use super::{engine::Engine, layout::PlanePlan, vaapi, vulkan};
use crate::{
    error::LinuxError,
    viewer::{
        gpu::Gpu,
        planes::{self, Picture, Plane},
    },
};

const EXTRA_HARDWARE_FRAMES: c_int = 4;

const PIXEL_LAYOUTS: [(ff::AVPixelFormat, Chroma, u8); 6] = [
    (ff::AVPixelFormat::AV_PIX_FMT_YUV420P, Chroma::Yuv420, 8),
    (ff::AVPixelFormat::AV_PIX_FMT_YUV422P, Chroma::Yuv422, 8),
    (ff::AVPixelFormat::AV_PIX_FMT_YUV444P, Chroma::Yuv444, 8),
    (ff::AVPixelFormat::AV_PIX_FMT_YUV420P10LE, Chroma::Yuv420, 10),
    (ff::AVPixelFormat::AV_PIX_FMT_YUV422P10LE, Chroma::Yuv422, 10),
    (ff::AVPixelFormat::AV_PIX_FMT_YUV444P10LE, Chroma::Yuv444, 10),
];

#[derive(Debug)]
pub(crate) enum Decoded {
    Memory(Picture),
    Device(DeviceFrame),
}

impl Decoded {
    pub(crate) const fn engine(&self) -> Option<Engine> {
        match self {
            Self::Memory(_) => None,
            Self::Device(frame) => Some(frame.engine),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Surface {
    Vulkan,
    Prime,
}

#[derive(Debug)]
pub(crate) struct DeviceFrame {
    pub(crate) frame: Frame,
    pub(crate) surface: Surface,
    pub(crate) engine: Engine,
    pub(crate) plan: PlanePlan,
    pub(crate) size: Size,
    _device: Arc<HardwareDevice>,
}

#[derive(Debug)]
pub(crate) struct Frame(NonNull<ff::AVFrame>);

unsafe impl Send for Frame {}

impl Frame {
    fn empty() -> Result<Self, LinuxError> {
        NonNull::new(unsafe { ff::av_frame_alloc() })
            .map(Self)
            .ok_or(LinuxError::Unavailable("a libavcodec frame"))
    }

    fn referencing(source: &ff::AVFrame) -> Result<Self, LinuxError> {
        NonNull::new(unsafe { ff::av_frame_clone(source) })
            .map(Self)
            .ok_or(LinuxError::Unavailable("a libavcodec frame"))
    }

    pub(crate) const fn raw(&self) -> &ff::AVFrame {
        unsafe { self.0.as_ref() }
    }

    pub(crate) const fn as_ptr(&self) -> *mut ff::AVFrame {
        self.0.as_ptr()
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        let mut raw = self.0.as_ptr();
        unsafe { ff::av_frame_free(&raw mut raw) };
    }
}

#[derive(Debug)]
pub(crate) enum Keep {
    Nothing,
    Vulkan {
        _names: Vec<*const std::ffi::c_char>,
        _library: libloading::Library,
        _gpu: Arc<Gpu>,
    },
}

#[derive(Debug)]
pub(crate) struct HardwareDevice {
    reference: NonNull<ff::AVBufferRef>,
    _keep: Keep,
}

unsafe impl Send for HardwareDevice {}
unsafe impl Sync for HardwareDevice {}

impl HardwareDevice {
    pub(crate) const fn new(reference: NonNull<ff::AVBufferRef>, keep: Keep) -> Self {
        Self {
            reference,
            _keep: keep,
        }
    }

    pub(crate) const fn as_ptr(&self) -> *mut ff::AVBufferRef {
        self.reference.as_ptr()
    }
}

impl Drop for HardwareDevice {
    fn drop(&mut self) {
        let mut raw = self.reference.as_ptr();
        unsafe { ff::av_buffer_unref(&raw mut raw) };
    }
}

#[derive(Debug)]
pub(crate) struct Decoder {
    context: NonNull<ff::AVCodecContext>,
    packet: NonNull<ff::AVPacket>,
    frame: NonNull<ff::AVFrame>,
    engine: Engine,
    device: Option<Arc<HardwareDevice>>,
}

unsafe impl Send for Decoder {}

fn pixel_layout(format: c_int) -> Option<(Chroma, u8)> {
    PIXEL_LAYOUTS
        .iter()
        .find(|(known, ..)| *known as c_int == format)
        .map(|&(_, chroma, bit_depth)| (chroma, bit_depth))
}

const fn surface_of(format: c_int) -> Option<Surface> {
    if format == ff::AVPixelFormat::AV_PIX_FMT_VULKAN as c_int {
        Some(Surface::Vulkan)
    } else if format == ff::AVPixelFormat::AV_PIX_FMT_VAAPI as c_int {
        Some(Surface::Prime)
    } else {
        None
    }
}

const fn codec_id(codec: Codec) -> ff::AVCodecID {
    match codec {
        Codec::H264 => ff::AVCodecID::AV_CODEC_ID_H264,
        Codec::Hevc => ff::AVCodecID::AV_CODEC_ID_HEVC,
    }
}

pub(crate) const fn contents<T>(data: *mut u8) -> *mut T {
    data.cast::<c_void>().cast::<T>()
}

pub(crate) fn failure(what: &'static str, code: c_int) -> LinuxError {
    LinuxError::failed(what, format!("libavcodec error {code}"))
}

impl Decoder {
    pub(crate) fn open(engine: Engine, codec: Codec, gpu: Option<&Arc<Gpu>>) -> Result<Self, LinuxError> {
        let device = match (engine, gpu) {
            (Engine::Software, _) => None,
            (Engine::Vulkan, Some(gpu)) => Some(Arc::new(vulkan::device(gpu)?)),
            (Engine::Vaapi, Some(gpu)) => Some(Arc::new(vaapi::device(gpu)?)),
            (_, None) => return Err(LinuxError::Unavailable("a GPU for hardware decoding")),
        };
        let found = unsafe { ff::avcodec_find_decoder(codec_id(codec)) };
        if found.is_null() {
            return Err(LinuxError::Unavailable("a libavcodec decoder"));
        }
        let context = NonNull::new(unsafe { ff::avcodec_alloc_context3(found) })
            .ok_or(LinuxError::Unavailable("a libavcodec context"))?;
        let packet = NonNull::new(unsafe { ff::av_packet_alloc() });
        let frame = NonNull::new(unsafe { ff::av_frame_alloc() });
        let (Some(packet), Some(frame)) = (packet, frame) else {
            free(Some(context), packet, frame);
            return Err(LinuxError::Unavailable("libavcodec buffers"));
        };
        let decoder = Self {
            context,
            packet,
            frame,
            engine,
            device,
        };
        decoder.configure()?;
        let opened = unsafe { ff::avcodec_open2(context.as_ptr(), found, ptr::null_mut()) };
        if opened < 0 {
            return Err(failure("opening the decoder", opened));
        }
        Ok(decoder)
    }

    pub(crate) const fn engine(&self) -> Engine {
        self.engine
    }

    fn configure(&self) -> Result<(), LinuxError> {
        let context = self.context.as_ptr();
        unsafe {
            (*context).thread_type = ff::FF_THREAD_SLICE;
            (*context).thread_count = 0;
            (*context).flags |= ff::AV_CODEC_FLAG_LOW_DELAY.cast_signed();
        }
        let Some(device) = &self.device else {
            return Ok(());
        };
        let reference = unsafe { ff::av_buffer_ref(device.as_ptr()) };
        if reference.is_null() {
            return Err(LinuxError::Unavailable("a hardware device reference"));
        }
        unsafe {
            (*context).hw_device_ctx = reference;
            (*context).extra_hw_frames = EXTRA_HARDWARE_FRAMES;
            (*context).hwaccel_flags |= ff::AV_HWACCEL_FLAG_IGNORE_LEVEL;
        }
        Ok(())
    }

    pub(crate) fn decode(&mut self, annex_b: &[u8]) -> Result<Option<Decoded>, LinuxError> {
        self.send(annex_b)?;
        let mut newest = None;
        loop {
            let received = unsafe { ff::avcodec_receive_frame(self.context.as_ptr(), self.frame.as_ptr()) };
            if received == -rustix::io::Errno::AGAIN.raw_os_error() {
                return Ok(newest);
            }
            if received < 0 {
                return Err(failure("decoding a frame", received));
            }
            let decoded = self.take_frame();
            unsafe { ff::av_frame_unref(self.frame.as_ptr()) };
            newest = Some(decoded?);
        }
    }

    fn send(&mut self, annex_b: &[u8]) -> Result<(), LinuxError> {
        let length =
            c_int::try_from(annex_b.len()).map_err(|_| LinuxError::failed("decoding", "frame too large"))?;
        let sent = unsafe {
            let packet = self.packet.as_ptr();
            let allocated = ff::av_new_packet(packet, length);
            if allocated < 0 {
                return Err(failure("allocating a packet", allocated));
            }
            ptr::copy_nonoverlapping(annex_b.as_ptr(), (*packet).data, annex_b.len());
            let sent = ff::avcodec_send_packet(self.context.as_ptr(), packet);
            ff::av_packet_unref(packet);
            sent
        };
        if sent < 0 {
            return Err(failure("sending a packet", sent));
        }
        Ok(())
    }

    fn take_frame(&self) -> Result<Decoded, LinuxError> {
        let frame = unsafe { self.frame.as_ref() };
        match surface_of(frame.format) {
            Some(surface) => self.device_frame(frame, surface).map(Decoded::Device),
            None => picture(frame).map(Decoded::Memory),
        }
    }

    fn device_frame(&self, frame: &ff::AVFrame, surface: Surface) -> Result<DeviceFrame, LinuxError> {
        let device = self
            .device
            .as_ref()
            .ok_or(LinuxError::Unavailable("a hardware device"))?;
        let plan = hardware_layout(frame)
            .and_then(PlanePlan::from_surface)
            .ok_or(LinuxError::Unavailable("this hardware surface layout"))?;
        let owned = match surface {
            Surface::Vulkan => Frame::referencing(frame)?,
            Surface::Prime => vaapi::map(frame, Frame::empty()?)?,
        };
        Ok(DeviceFrame {
            frame: owned,
            surface,
            engine: self.engine,
            plan,
            size: frame_size(frame),
            _device: Arc::clone(device),
        })
    }
}

fn hardware_layout(frame: &ff::AVFrame) -> Option<ff::AVPixelFormat> {
    let frames = unsafe { frame.hw_frames_ctx.as_ref() }?;
    let context = unsafe { contents::<ff::AVHWFramesContext>(frames.data).as_ref() }?;
    Some(context.sw_format)
}

fn frame_size(frame: &ff::AVFrame) -> Size {
    Size::new(
        u32::try_from(frame.width).unwrap_or(0),
        u32::try_from(frame.height).unwrap_or(0),
    )
}

fn picture(frame: &ff::AVFrame) -> Result<Picture, LinuxError> {
    let (chroma, bit_depth) =
        pixel_layout(frame.format).ok_or(LinuxError::Unavailable("this pixel format"))?;
    let size = frame_size(frame);
    let chroma_size = planes::chroma_size(size, chroma);
    let plane = |index: usize, rows: u32| {
        let stride = usize::try_from(frame.linesize[index]).ok()?;
        let length = stride * rows as usize;
        (!frame.data[index].is_null()).then(|| Plane {
            data: unsafe { slice::from_raw_parts(frame.data[index], length) },
            stride,
        })
    };
    let malformed = || LinuxError::failed("decoding a frame", "its planes are malformed");
    let luma = plane(0, size.h).ok_or_else(malformed)?;
    let blue = plane(1, chroma_size.h).ok_or_else(malformed)?;
    let red = plane(2, chroma_size.h).ok_or_else(malformed)?;
    Ok(Picture {
        size,
        chroma_size,
        bit_depth,
        luma: planes::pack_luma(luma, size, bit_depth).ok_or_else(malformed)?,
        chroma: planes::pack_chroma(blue, red, chroma_size, bit_depth).ok_or_else(malformed)?,
    })
}

impl Drop for Decoder {
    fn drop(&mut self) {
        free(Some(self.context), Some(self.packet), Some(self.frame));
    }
}

fn free(
    context: Option<NonNull<ff::AVCodecContext>>,
    packet: Option<NonNull<ff::AVPacket>>,
    frame: Option<NonNull<ff::AVFrame>>,
) {
    unsafe {
        if let Some(context) = context {
            let mut raw = context.as_ptr();
            ff::avcodec_free_context(&raw mut raw);
        }
        if let Some(packet) = packet {
            let mut raw = packet.as_ptr();
            ff::av_packet_free(&raw mut raw);
        }
        if let Some(frame) = frame {
            let mut raw = frame.as_ptr();
            ff::av_frame_free(&raw mut raw);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_pixel_formats_map_to_their_layout() {
        assert_eq!(
            pixel_layout(ff::AVPixelFormat::AV_PIX_FMT_YUV444P as c_int),
            Some((Chroma::Yuv444, 8))
        );
        assert_eq!(
            pixel_layout(ff::AVPixelFormat::AV_PIX_FMT_YUV422P10LE as c_int),
            Some((Chroma::Yuv422, 10))
        );
    }

    #[test]
    fn rgb_frames_have_no_layout() {
        assert_eq!(pixel_layout(ff::AVPixelFormat::AV_PIX_FMT_RGBA as c_int), None);
    }

    #[test]
    fn vulkan_and_vaapi_frames_stay_on_the_gpu() {
        assert_eq!(
            surface_of(ff::AVPixelFormat::AV_PIX_FMT_VULKAN as c_int),
            Some(Surface::Vulkan)
        );
        assert_eq!(
            surface_of(ff::AVPixelFormat::AV_PIX_FMT_VAAPI as c_int),
            Some(Surface::Prime)
        );
        assert_eq!(surface_of(ff::AVPixelFormat::AV_PIX_FMT_YUV420P as c_int), None);
    }

    #[test]
    fn a_hardware_engine_without_a_gpu_does_not_open() {
        assert!(Decoder::open(Engine::Vaapi, Codec::Hevc, None).is_err());
    }

    #[test]
    fn the_software_decoder_reports_its_engine() {
        let decoder = Decoder::open(Engine::Software, Codec::H264, None).unwrap();
        assert_eq!(decoder.engine(), Engine::Software);
    }
}
