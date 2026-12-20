use std::fmt;
use std::sync::Arc;

use bytes::Bytes;
use openremote_media::{
    CallError, EncodedFrame, Presenter, PresenterFactory, PresenterSink, Rect, RefineTile, Size,
    StreamParams, Surface,
};
use parking_lot::Mutex;

const THUMBNAIL_EDGE: u32 = 16;
const THUMBNAIL_GREY: u8 = 0x80;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PresenterCall {
    Configure(StreamParams),
    Submit(EncodedFrame),
    Refine(RefineTile),
    Invalidate(Vec<Rect>),
    Resize { size: Size, scale_milli: u32 },
}

#[derive(Debug, Clone, Default)]
pub struct FakePresenterFactory {
    shared: Arc<Mutex<FactoryShared>>,
}

#[derive(Debug, Default)]
struct FactoryShared {
    create_error: Option<CallError>,
    presenters: Vec<FakePresenter>,
}

#[derive(Clone)]
pub struct FakePresenter {
    shared: Arc<Mutex<PresenterShared>>,
}

struct PresenterShared {
    surface: Surface,
    sink: Arc<dyn PresenterSink>,
    params: Option<StreamParams>,
    configure_error: Option<CallError>,
    calls: Vec<PresenterCall>,
}

impl FakePresenterFactory {
    pub fn presenters(&self) -> Vec<FakePresenter> {
        self.shared.lock().presenters.clone()
    }

    pub fn set_create_error(&self, error: Option<CallError>) {
        self.shared.lock().create_error = error;
    }
}

impl PresenterFactory for FakePresenterFactory {
    fn create(
        &self,
        surface: Surface,
        sink: Box<dyn PresenterSink>,
    ) -> Result<Box<dyn Presenter>, CallError> {
        let mut shared = self.shared.lock();
        if let Some(error) = shared.create_error.clone() {
            return Err(error);
        }
        let presenter = FakePresenter::on(surface, Arc::from(sink));
        shared.presenters.push(presenter.clone());
        Ok(Box::new(presenter))
    }
}

impl FakePresenter {
    fn on(surface: Surface, sink: Arc<dyn PresenterSink>) -> Self {
        let shared = PresenterShared {
            surface,
            sink,
            params: None,
            configure_error: None,
            calls: Vec::new(),
        };
        Self {
            shared: Arc::new(Mutex::new(shared)),
        }
    }

    pub fn surface(&self) -> Surface {
        self.shared.lock().surface
    }

    pub fn calls(&self) -> Vec<PresenterCall> {
        self.shared.lock().calls.clone()
    }

    pub fn frames(&self) -> Vec<EncodedFrame> {
        self.shared
            .lock()
            .calls
            .iter()
            .filter_map(|call| match call {
                PresenterCall::Submit(frame) => Some(frame.clone()),
                _ => None,
            })
            .collect()
    }

    pub fn set_configure_error(&self, error: Option<CallError>) {
        self.shared.lock().configure_error = error;
    }

    pub fn fail(&self, error: CallError) {
        self.sink().failed(error);
    }

    pub fn request_keyframe(&self) {
        self.sink().request_keyframe();
    }

    fn sink(&self) -> Arc<dyn PresenterSink> {
        Arc::clone(&self.shared.lock().sink)
    }

    fn record(&self, call: PresenterCall) {
        self.shared.lock().calls.push(call);
    }
}

impl fmt::Debug for FakePresenter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FakePresenter")
            .field("surface", &self.surface())
            .finish_non_exhaustive()
    }
}

impl Presenter for FakePresenter {
    fn configure(&mut self, params: &StreamParams) -> Result<(), CallError> {
        let mut shared = self.shared.lock();
        shared.calls.push(PresenterCall::Configure(*params));
        if let Some(error) = shared.configure_error.clone() {
            return Err(error);
        }
        shared.params = Some(*params);
        Ok(())
    }

    fn submit(&mut self, frame: EncodedFrame) {
        self.record(PresenterCall::Submit(frame));
    }

    fn refine(&mut self, tile: RefineTile) {
        self.record(PresenterCall::Refine(tile));
    }

    fn invalidate(&mut self, rects: &[Rect]) {
        self.record(PresenterCall::Invalidate(rects.to_vec()));
    }

    fn resize(&mut self, size: Size, scale_milli: u32) {
        let mut shared = self.shared.lock();
        shared.calls.push(PresenterCall::Resize { size, scale_milli });
        shared.surface.size = size;
        shared.surface.scale_milli = scale_milli;
    }

    fn thumbnail(&mut self, max_edge: u32) -> Option<Bytes> {
        let screen = {
            let shared = self.shared.lock();
            if !shared
                .calls
                .iter()
                .any(|call| matches!(call, PresenterCall::Submit(_)))
            {
                return None;
            }
            shared
                .params
                .map_or(shared.surface.size, |params| params.pixel_size)
        };
        grey_png(fit(screen, max_edge.min(THUMBNAIL_EDGE))?)
    }
}

fn fit(screen: Size, edge: u32) -> Option<Size> {
    if edge == 0 || screen.w == 0 || screen.h == 0 {
        return None;
    }
    let shorter = |short: u32, long: u32| {
        u32::try_from(u64::from(short) * u64::from(edge) / u64::from(long)).map_or(edge, |side| side.max(1))
    };
    Some(if screen.w >= screen.h {
        Size::new(edge, shorter(screen.h, screen.w))
    } else {
        Size::new(shorter(screen.w, screen.h), edge)
    })
}

fn grey_png(size: Size) -> Option<Bytes> {
    let pixels = vec![THUMBNAIL_GREY; usize::try_from(size.area()).ok()? * 4];
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, size.w, size.h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(&pixels).ok()?;
    writer.finish().ok()?;
    Some(Bytes::from(png))
}

#[cfg(test)]
mod tests {
    use openremote_media::{Chroma, Codec, ColorSpace};

    use super::*;
    use crate::fake::stamp::FrameStamp;

    const SURFACE: Surface = Surface {
        handle: 0x10,
        size: Size::new(1_200, 800),
        scale_milli: 2_000,
    };

    fn params() -> StreamParams {
        StreamParams {
            codec: Codec::Hevc,
            chroma: Chroma::Yuv444,
            bit_depth: 8,
            pixel_size: Size::new(2_560, 1_440),
            fps: 60,
            color: ColorSpace::DisplayP3,
            ltr: false,
        }
    }

    fn frame(number: u32) -> EncodedFrame {
        let stamp = FrameStamp {
            epoch: 1,
            frame: number,
            keyframe: number == 0,
        };
        EncodedFrame {
            epoch: 1,
            frame: number,
            keyframe: number == 0,
            ltr: false,
            capture_us: 0,
            ready_us: 0,
            data: stamp.payload(64),
        }
    }

    #[derive(Debug, Clone, Default)]
    struct Told(Arc<Mutex<Vec<Option<CallError>>>>);

    impl PresenterSink for Told {
        fn failed(&self, error: CallError) {
            self.0.lock().push(Some(error));
        }

        fn request_keyframe(&self) {
            self.0.lock().push(None);
        }
    }

    fn png_size(png: &[u8]) -> (u32, u32) {
        let info = png::Decoder::new(std::io::Cursor::new(png)).read_info().unwrap();
        (info.info().width, info.info().height)
    }

    #[test]
    fn the_factory_hands_out_presenters_that_record_every_call_in_order() {
        let factory = FakePresenterFactory::default();
        let mut presenter = factory.create(SURFACE, Box::new(Told::default())).unwrap();
        let tile = RefineTile {
            rect: Rect::new(0, 0, 4, 4),
            qoi: Bytes::from_static(b"qoif"),
        };
        presenter.configure(&params()).unwrap();
        presenter.submit(frame(0));
        presenter.refine(tile.clone());
        presenter.invalidate(&[Rect::new(0, 0, 8, 8)]);
        presenter.resize(Size::new(600, 400), 1_000);
        let [created] = factory.presenters().try_into().unwrap();
        assert_eq!(
            created.calls(),
            vec![
                PresenterCall::Configure(params()),
                PresenterCall::Submit(frame(0)),
                PresenterCall::Refine(tile),
                PresenterCall::Invalidate(vec![Rect::new(0, 0, 8, 8)]),
                PresenterCall::Resize {
                    size: Size::new(600, 400),
                    scale_milli: 1_000
                },
            ]
        );
        assert_eq!(
            created.surface(),
            Surface {
                size: Size::new(600, 400),
                scale_milli: 1_000,
                ..SURFACE
            }
        );
    }

    #[test]
    fn submitted_frames_keep_their_order_and_stamps() {
        let factory = FakePresenterFactory::default();
        let mut presenter = factory.create(SURFACE, Box::new(Told::default())).unwrap();
        (0..3).for_each(|number| presenter.submit(frame(number)));
        let numbers: Vec<u32> = factory.presenters()[0]
            .frames()
            .iter()
            .map(|frame| FrameStamp::read(&frame.data).unwrap().frame)
            .collect();
        assert_eq!(numbers, vec![0, 1, 2]);
    }

    #[test]
    fn scripted_errors_fail_creation_and_configuration() {
        let factory = FakePresenterFactory::default();
        factory.set_create_error(Some(CallError::Unsupported));
        assert!(matches!(
            factory.create(SURFACE, Box::new(Told::default())),
            Err(CallError::Unsupported)
        ));
        factory.set_create_error(None);
        let mut presenter = factory.create(SURFACE, Box::new(Told::default())).unwrap();
        factory.presenters()[0].set_configure_error(Some(CallError::Failed("no decoder".to_owned())));
        assert_eq!(
            presenter.configure(&params()),
            Err(CallError::Failed("no decoder".to_owned()))
        );
    }

    #[test]
    fn a_presenter_tells_its_sink_about_failures_and_wanted_keyframes() {
        let factory = FakePresenterFactory::default();
        let told = Told::default();
        let _presenter = factory.create(SURFACE, Box::new(told.clone())).unwrap();
        let created = &factory.presenters()[0];
        created.request_keyframe();
        created.fail(CallError::Failed("device removed".to_owned()));
        assert_eq!(
            *told.0.lock(),
            [None, Some(CallError::Failed("device removed".to_owned()))]
        );
    }

    #[test]
    fn there_is_no_thumbnail_before_the_first_frame() {
        let mut presenter = FakePresenterFactory::default()
            .create(SURFACE, Box::new(Told::default()))
            .unwrap();
        assert_eq!(presenter.thumbnail(480), None);
    }

    #[test]
    fn the_thumbnail_is_a_tiny_png_with_the_stream_aspect_within_the_edge() {
        let mut presenter = FakePresenterFactory::default()
            .create(SURFACE, Box::new(Told::default()))
            .unwrap();
        presenter.configure(&params()).unwrap();
        presenter.submit(frame(0));
        assert_eq!(png_size(&presenter.thumbnail(480).unwrap()), (16, 9));
        assert_eq!(png_size(&presenter.thumbnail(8).unwrap()), (8, 4));
        assert_eq!(presenter.thumbnail(0), None);
    }

    #[test]
    fn an_unconfigured_presenter_shapes_its_thumbnail_like_the_surface() {
        let tall = Surface {
            size: Size::new(400, 800),
            ..SURFACE
        };
        let mut presenter = FakePresenterFactory::default()
            .create(tall, Box::new(Told::default()))
            .unwrap();
        presenter.submit(frame(0));
        assert_eq!(png_size(&presenter.thumbnail(480).unwrap()), (8, 16));
    }
}
