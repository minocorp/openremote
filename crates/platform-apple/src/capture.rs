use std::{sync::mpsc, time::Duration};

use block2::RcBlock;
use dispatch2::{DispatchQoS, DispatchQueue, DispatchQueueAttr, DispatchRetained};
use objc2::{AllocAnyThread, DefinedClass, define_class, msg_send, rc::Retained, runtime::ProtocolObject};
use objc2_core_foundation::{CFArray, CFDictionary, CFString, CGRect};
use objc2_core_graphics::{
    CGColorSpace, CGDirectDisplayID, CGDisplayCopyColorSpace, CGDisplayCopyDisplayMode, CGDisplayMode,
    CGPreflightScreenCaptureAccess, CGRectMakeWithDictionaryRepresentation, kCGColorSpaceDisplayP3,
    kCGColorSpaceSRGB,
};
use objc2_core_media::{CMSampleBuffer, CMTime, CMTimeFlags};
use objc2_core_video::kCVPixelFormatType_32BGRA;
use objc2_foundation::{NSArray, NSDictionary, NSError, NSNumber, NSObject, NSObjectProtocol, NSString};
use objc2_screen_capture_kit::{
    SCContentFilter, SCDisplay, SCFrameStatus, SCShareableContent, SCStream, SCStreamConfiguration,
    SCStreamDelegate, SCStreamFrameInfoDirtyRects, SCStreamFrameInfoStatus, SCStreamOutput,
    SCStreamOutputType,
};
use openremote_media::{ColorSpace, Rect, Size, schedule::Capture};

use crate::{
    dirty::{self, PointRect},
    error::AppleError,
    pixels::SendablePixelBuffer,
};

const COMPLETION_WAIT: Duration = Duration::from_secs(5);
const QUEUE_DEPTH: isize = 6;

pub(crate) type CaptureCallback = Box<dyn Fn(CaptureEvent) + Send + Sync>;

pub(crate) enum CaptureEvent {
    Frame(Capture<SendablePixelBuffer>),
    Stopped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CaptureSettings {
    pub(crate) size: Size,
    pub(crate) fps: u32,
    pub(crate) color: ColorSpace,
}

pub(crate) struct ScreenCapture {
    stream: Retained<SCStream>,
    configuration: Retained<SCStreamConfiguration>,
    _output: Retained<ScreenOutput>,
    _queue: DispatchRetained<DispatchQueue>,
}

unsafe impl Send for ScreenCapture {}

struct OutputState {
    on_event: CaptureCallback,
    frame: Size,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "OpenRemoteScreenOutput"]
    #[ivars = OutputState]
    struct ScreenOutput;

    unsafe impl NSObjectProtocol for ScreenOutput {}

    unsafe impl SCStreamOutput for ScreenOutput {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        fn stream_did_output(&self, _stream: &SCStream, sample: &CMSampleBuffer, kind: SCStreamOutputType) {
            if kind != SCStreamOutputType::Screen {
                return;
            }
            if let Some(capture) = read_capture(sample, self.ivars().frame) {
                (self.ivars().on_event)(CaptureEvent::Frame(capture));
            }
        }
    }

    unsafe impl SCStreamDelegate for ScreenOutput {
        #[unsafe(method(stream:didStopWithError:))]
        fn stream_did_stop(&self, _stream: &SCStream, _error: &NSError) {
            (self.ivars().on_event)(CaptureEvent::Stopped);
        }
    }
);

impl ScreenOutput {
    fn new(state: OutputState) -> Retained<Self> {
        let this = Self::alloc().set_ivars(state);
        unsafe { msg_send![super(this), init] }
    }
}

impl ScreenCapture {
    pub(crate) fn start(
        display: u32,
        settings: CaptureSettings,
        on_event: CaptureCallback,
    ) -> Result<Self, AppleError> {
        if !CGPreflightScreenCaptureAccess() {
            return Err(AppleError::ScreenPermission);
        }
        let target = shareable_display(display)?;
        let filter = display_filter(&target);
        let configuration = stream_configuration(settings);
        let output = ScreenOutput::new(OutputState {
            on_event,
            frame: settings.size,
        });
        let attributes = DispatchQueueAttr::with_qos_class(None, DispatchQoS::UserInteractive, 0);
        let queue = DispatchQueue::new("openremote.capture", Some(&attributes));
        let stream = new_stream(&filter, &configuration, &output);
        add_screen_output(&stream, &output, &queue)?;
        wait_for_completion("startCapture", |handler| start_capture(&stream, handler))?;
        Ok(Self {
            stream,
            configuration,
            _output: output,
            _queue: queue,
        })
    }

    pub(crate) fn set_fps(&self, fps: u32) -> Result<(), AppleError> {
        set_frame_interval(&self.configuration, fps);
        wait_for_completion("updateConfiguration", |handler| {
            update_configuration(&self.stream, &self.configuration, handler);
        })
    }
}

impl Drop for ScreenCapture {
    fn drop(&mut self) {
        let stopped = wait_for_completion("stopCapture", |handler| stop_capture(&self.stream, handler));
        if let Err(error) = stopped {
            tracing::debug!(%error, "screen capture had already stopped");
        }
    }
}

pub(crate) fn display_pixel_size(display: u32) -> Option<Size> {
    let mode = CGDisplayCopyDisplayMode(display)?;
    let width = u32::try_from(CGDisplayMode::pixel_width(Some(&mode))).ok()?;
    let height = u32::try_from(CGDisplayMode::pixel_height(Some(&mode))).ok()?;
    (width > 0 && height > 0).then_some(Size::new(width, height))
}

pub(crate) fn display_color(display: u32) -> ColorSpace {
    let wide = CGColorSpace::is_wide_gamut_rgb(&CGDisplayCopyColorSpace(display));
    if wide {
        ColorSpace::DisplayP3
    } else {
        ColorSpace::Srgb
    }
}

fn read_capture(sample: &CMSampleBuffer, frame: Size) -> Option<Capture<SendablePixelBuffer>> {
    let info = frame_info(sample)?;
    let status = info
        .objectForKey(frame_info_key(FrameInfo::Status))?
        .downcast::<NSNumber>()
        .ok()?;
    if status.integerValue() != SCFrameStatus::Complete.0 {
        return None;
    }
    let image = SendablePixelBuffer::new(sample_image(sample)?);
    let capture_us = host_time_us(sample_time(sample))?;
    let reported = info
        .objectForKey(frame_info_key(FrameInfo::DirtyRects))
        .and_then(|rects| rects.downcast::<NSArray>().ok())
        .map(|rects| {
            rects
                .iter()
                .filter_map(|rect| point_rect(&rect))
                .collect::<Vec<_>>()
        });
    let image_size = image.size();
    let dirty = match reported {
        Some(rects) => dirty::to_pixels(&rects, image_size, frame),
        None => vec![Rect::new(0, 0, frame.w, frame.h)],
    };
    Some(Capture {
        image,
        at_us: capture_us,
        dirty,
    })
}

pub(crate) fn host_time_us(time: CMTime) -> Option<u64> {
    if !time.flags.contains(CMTimeFlags::Valid) || time.timescale <= 0 {
        return None;
    }
    let micros = i128::from(time.value) * 1_000_000 / i128::from(time.timescale);
    u64::try_from(micros).ok()
}

fn point_rect(value: &objc2::runtime::AnyObject) -> Option<PointRect> {
    let dictionary = value.downcast_ref::<NSDictionary>()?;
    let mut rect = CGRect::default();
    let parsed = rect_from_dictionary(dictionary, &mut rect);
    parsed.then_some(PointRect {
        x: rect.origin.x,
        y: rect.origin.y,
        w: rect.size.width,
        h: rect.size.height,
    })
}

#[derive(Debug, Clone, Copy)]
enum FrameInfo {
    Status,
    DirtyRects,
}

fn frame_info_key(key: FrameInfo) -> &'static NSString {
    unsafe {
        match key {
            FrameInfo::Status => SCStreamFrameInfoStatus,
            FrameInfo::DirtyRects => SCStreamFrameInfoDirtyRects,
        }
    }
}

fn frame_info(sample: &CMSampleBuffer) -> Option<Retained<NSDictionary<NSString>>> {
    let attachments = unsafe { sample.sample_attachments_array(false) }?;
    let first = toll_free_array(&attachments).firstObject()?;
    first.downcast::<NSDictionary>().ok().map(|dictionary| {
        let retyped: Retained<NSDictionary<NSString>> = unsafe { Retained::cast_unchecked(dictionary) };
        retyped
    })
}

fn toll_free_array(array: &CFArray) -> &NSArray {
    unsafe { &*(std::ptr::from_ref(array).cast::<NSArray>()) }
}

fn rect_from_dictionary(dictionary: &NSDictionary, rect: &mut CGRect) -> bool {
    let bridged = unsafe { &*(std::ptr::from_ref(dictionary).cast::<CFDictionary>()) };
    unsafe { CGRectMakeWithDictionaryRepresentation(Some(bridged), rect) }
}

fn sample_image(
    sample: &CMSampleBuffer,
) -> Option<objc2_core_foundation::CFRetained<objc2_core_video::CVPixelBuffer>> {
    unsafe { sample.image_buffer() }
}

fn sample_time(sample: &CMSampleBuffer) -> CMTime {
    unsafe { sample.presentation_time_stamp() }
}

pub(crate) fn shareable_display(display: u32) -> Result<Retained<SCDisplay>, AppleError> {
    let (sender, receiver) = mpsc::channel();
    let handler = RcBlock::new(move |content: *mut SCShareableContent, _error: *mut NSError| {
        let content = unsafe { Retained::retain(content) };
        let _ = sender.send(content.map(|content| unsafe { content.displays() }));
    });
    unsafe { SCShareableContent::getShareableContentWithCompletionHandler(&handler) };
    let displays = receiver
        .recv_timeout(COMPLETION_WAIT)
        .map_err(|_| AppleError::TimedOut("shareable content"))?
        .ok_or(AppleError::ScreenPermission)?;
    displays
        .iter()
        .find(|candidate| unsafe { candidate.displayID() } == display as CGDirectDisplayID)
        .ok_or(AppleError::Unavailable("display"))
}

pub(crate) fn display_filter(display: &SCDisplay) -> Retained<SCContentFilter> {
    let nothing = NSArray::new();
    unsafe { SCContentFilter::initWithDisplay_excludingWindows(SCContentFilter::alloc(), display, &nothing) }
}

fn stream_configuration(settings: CaptureSettings) -> Retained<SCStreamConfiguration> {
    let configuration = unsafe { SCStreamConfiguration::new() };
    unsafe {
        configuration.setWidth(settings.size.w as usize);
        configuration.setHeight(settings.size.h as usize);
        configuration.setPixelFormat(kCVPixelFormatType_32BGRA);
        configuration.setShowsCursor(false);
        configuration.setCapturesAudio(false);
        configuration.setQueueDepth(QUEUE_DEPTH);
        configuration.setColorSpaceName(color_space_name(settings.color));
    }
    set_frame_interval(&configuration, settings.fps);
    configuration
}

pub(crate) fn set_frame_interval(configuration: &SCStreamConfiguration, fps: u32) {
    let interval = CMTime {
        value: 1,
        timescale: i32::try_from(fps.max(1)).unwrap_or(i32::MAX),
        flags: CMTimeFlags::Valid,
        epoch: 0,
    };
    unsafe { configuration.setMinimumFrameInterval(interval) };
}

fn color_space_name(color: ColorSpace) -> &'static CFString {
    unsafe {
        match color {
            ColorSpace::Srgb => kCGColorSpaceSRGB,
            ColorSpace::DisplayP3 => kCGColorSpaceDisplayP3,
        }
    }
}

fn new_stream(
    filter: &SCContentFilter,
    configuration: &SCStreamConfiguration,
    output: &ScreenOutput,
) -> Retained<SCStream> {
    let delegate = ProtocolObject::from_ref(output);
    unsafe {
        SCStream::initWithFilter_configuration_delegate(
            SCStream::alloc(),
            filter,
            configuration,
            Some(delegate),
        )
    }
}

fn add_screen_output(
    stream: &SCStream,
    output: &ScreenOutput,
    queue: &DispatchQueue,
) -> Result<(), AppleError> {
    let output = ProtocolObject::from_ref(output);
    unsafe {
        stream.addStreamOutput_type_sampleHandlerQueue_error(output, SCStreamOutputType::Screen, Some(queue))
    }
    .map_err(|_| AppleError::Unavailable("screen stream output"))
}

pub(crate) type Completion = RcBlock<dyn Fn(*mut NSError)>;

pub(crate) fn wait_for_completion(
    call: &'static str,
    begin: impl FnOnce(&Completion),
) -> Result<(), AppleError> {
    let (sender, receiver) = mpsc::channel();
    let handler: Completion = RcBlock::new(move |error: *mut NSError| {
        let _ = sender.send(error.is_null());
    });
    begin(&handler);
    match receiver.recv_timeout(COMPLETION_WAIT) {
        Ok(true) => Ok(()),
        Ok(false) => Err(AppleError::Unavailable(call)),
        Err(_) => Err(AppleError::TimedOut(call)),
    }
}

pub(crate) fn start_capture(stream: &SCStream, handler: &Completion) {
    unsafe { stream.startCaptureWithCompletionHandler(Some(handler)) };
}

pub(crate) fn stop_capture(stream: &SCStream, handler: &Completion) {
    unsafe { stream.stopCaptureWithCompletionHandler(Some(handler)) };
}

fn update_configuration(stream: &SCStream, configuration: &SCStreamConfiguration, handler: &Completion) {
    unsafe { stream.updateConfiguration_completionHandler(configuration, Some(handler)) };
}

#[cfg(test)]
mod tests {
    use objc2_core_graphics::CGMainDisplayID;

    use super::*;

    #[test]
    fn host_times_convert_to_microseconds() {
        let time = |value, timescale, flags| CMTime {
            value,
            timescale,
            flags,
            epoch: 0,
        };
        assert_eq!(
            host_time_us(time(3_000_000_000, 1_000_000_000, CMTimeFlags::Valid)),
            Some(3_000_000)
        );
        assert_eq!(host_time_us(time(90, 60, CMTimeFlags::Valid)), Some(1_500_000));
        assert_eq!(host_time_us(time(90, 60, CMTimeFlags::empty())), None);
        assert_eq!(host_time_us(time(90, 0, CMTimeFlags::Valid)), None);
        assert_eq!(host_time_us(time(-1, 60, CMTimeFlags::Valid)), None);
    }

    #[test]
    fn the_main_display_reports_its_native_pixel_size() {
        let size = display_pixel_size(CGMainDisplayID()).unwrap();
        assert!(size.w >= 640 && size.h >= 480);
    }

    #[test]
    #[ignore = "needs Screen Recording permission and an awake display"]
    fn capturing_the_main_display_delivers_frames_of_the_requested_size() {
        let display = CGMainDisplayID();
        let native = display_pixel_size(display).unwrap();
        let size = Size::new(native.w / 2, native.h / 2);
        let (sender, receiver) = mpsc::channel();
        let settings = CaptureSettings {
            size,
            fps: 60,
            color: display_color(display),
        };
        let on_event: CaptureCallback = Box::new(move |event| {
            if let CaptureEvent::Frame(capture) = event {
                let _ = sender.send((capture.image.size(), capture.at_us, capture.dirty));
            }
        });
        let capture = ScreenCapture::start(display, settings, on_event).unwrap();
        let (image_size, capture_us, dirty) = receiver.recv_timeout(Duration::from_secs(3)).unwrap();
        drop(capture);
        assert_eq!(image_size, size);
        let now = crate::system::monotonic_us();
        assert!(capture_us <= now && now - capture_us < 3_000_000);
        assert!(
            dirty
                .iter()
                .all(|rect| rect.right() <= size.w && rect.bottom() <= size.h)
        );
    }
}
