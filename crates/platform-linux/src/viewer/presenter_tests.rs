use std::{cell::Cell, rc::Rc, time::Duration};

use gtk4::{
    gdk,
    glib::{self, MainContext},
    prelude::*,
};
use openremote_media::{
    Bytes, CallError, Chroma, Codec, ColorSpace, EncodedFrame, PresenterFactory, PresenterSink, Rect,
    RefineTile, Size, StreamParams, Surface, bitstream::RECORDED, refine,
};

use super::{clips::CLIPS, gtk::GtkPresenterFactory};

struct Unheard;

impl PresenterSink for Unheard {
    fn failed(&self, error: CallError) {
        panic!("the presenter failed: {error:?}");
    }

    fn request_keyframe(&self) {
        panic!("the presenter asked for a keyframe");
    }
}

fn wait_for_a_new_texture(picture: &gtk4::Picture, previous: Option<&gdk::Paintable>) -> gdk::Texture {
    let context = MainContext::default();
    let expired = Rc::new(Cell::new(false));
    let flag = Rc::clone(&expired);
    glib::timeout_add_local_once(Duration::from_secs(20), move || flag.set(true));
    while !expired.get() {
        context.iteration(true);
        if let Some(paintable) = picture.paintable()
            && Some(&paintable) != previous
        {
            return paintable.downcast::<gdk::Texture>().unwrap();
        }
    }
    panic!("no new texture arrived");
}

fn bgra_at(texture: &gdk::Texture, x: usize, y: usize) -> [u8; 3] {
    let stride = usize::try_from(texture.width()).unwrap() * 4;
    let mut bytes = vec![0u8; stride * usize::try_from(texture.height()).unwrap()];
    texture.download(&mut bytes, stride);
    let at = y * stride + x * 4;
    [bytes[at + 2], bytes[at + 1], bytes[at]]
}

fn near(actual: [u8; 3], expected: [u8; 3]) -> bool {
    actual
        .iter()
        .zip(expected)
        .all(|(a, e)| (i32::from(*a) - i32::from(e)).abs() <= 8)
}

#[test]
#[ignore = "needs an X11 or Wayland display (run under xvfb-run) and a Vulkan device"]
fn a_submitted_frame_refine_tile_and_thumbnail_reach_the_picture_widget() {
    gtk4::init().unwrap();
    let factory = GtkPresenterFactory::new().unwrap();
    let picture = gtk4::Picture::new();
    let handle = factory.adopt(&picture);
    let clip = &CLIPS[3];
    let mut presenter = factory
        .create(
            Surface {
                handle,
                size: Size::new(128, 96),
                scale_milli: 1000,
            },
            Box::new(Unheard),
        )
        .unwrap();
    presenter
        .configure(&StreamParams {
            codec: Codec::H264,
            chroma: Chroma::Yuv420,
            bit_depth: 8,
            pixel_size: clip.size,
            fps: 60,
            color: ColorSpace::Srgb,
            ltr: false,
        })
        .unwrap();
    presenter.submit(EncodedFrame {
        epoch: 1,
        frame: 0,
        keyframe: true,
        ltr: false,
        capture_us: 0,
        ready_us: 0,
        data: Bytes::from_static(clip.data),
    });
    let first = wait_for_a_new_texture(&picture, None);
    assert_eq!((first.width(), first.height()), (128, 96));
    assert!(near(bgra_at(&first, 64, 48), clip.rgb));
    assert!(near(bgra_at(&first, 4, 48), [0, 0, 0]));

    let rect = Rect::new(0, 0, 16, 16);
    let white = refine::encode(rect, &[255u8; 16 * 16 * 4]).unwrap();
    presenter.refine(RefineTile { rect, qoi: white });
    let refined = wait_for_a_new_texture(&picture, picture.paintable().as_ref());
    assert!(near(bgra_at(&refined, 20, 4), [255, 255, 255]));

    presenter.invalidate(&[rect]);
    let restored = wait_for_a_new_texture(&picture, picture.paintable().as_ref());
    assert!(near(bgra_at(&restored, 20, 4), clip.rgb));

    let thumbnail = presenter.thumbnail(32).unwrap();
    assert_eq!(&thumbnail[..4], b"\x89PNG");
    let stats = presenter.take_stats();
    assert!(stats.frames_shown >= 1 && stats.decode_us_p50 > 0);
    assert_eq!(presenter.take_stats().frames_shown, 0);
}

#[test]
#[ignore = "needs an X11 or Wayland display (run under xvfb-run) and a Vulkan device"]
fn every_recorded_keyframe_reaches_the_picture_widget() {
    gtk4::init().unwrap();
    let factory = GtkPresenterFactory::new().unwrap();
    let picture = gtk4::Picture::new();
    let handle = factory.adopt(&picture);
    let mut presenter = factory
        .create(
            Surface {
                handle,
                size: Size::new(128, 72),
                scale_milli: 1000,
            },
            Box::new(Unheard),
        )
        .unwrap();
    for (number, keyframe) in RECORDED.iter().enumerate() {
        presenter
            .configure(&StreamParams {
                codec: keyframe.codec,
                chroma: keyframe.chroma,
                bit_depth: keyframe.bit_depth,
                pixel_size: Size::new(128, 72),
                fps: 60,
                color: ColorSpace::Srgb,
                ltr: false,
            })
            .unwrap();
        presenter.submit(EncodedFrame {
            epoch: 1,
            frame: u32::try_from(number).unwrap(),
            keyframe: true,
            ltr: false,
            capture_us: 0,
            ready_us: 0,
            data: Bytes::from_static(keyframe.annexb),
        });
        let shown = wait_for_a_new_texture(&picture, picture.paintable().as_ref());
        assert_eq!(
            (shown.width(), shown.height()),
            (128, 72),
            "{:?} {:?}",
            keyframe.codec,
            keyframe.chroma
        );
    }
    assert_eq!(presenter.take_stats().frames_shown, 4);
}
