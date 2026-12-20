use std::sync::Arc;

use openremote_media::{Rect, Size};

use super::{
    clips::{CLIPS, Clip},
    decode::{Decoded, Decoder, Engine},
    gpu::Gpu,
    planes::{self, Picture},
    render::{Renderer, Target},
};

fn gpu() -> Arc<Gpu> {
    Gpu::new().unwrap()
}

fn picture_of(clip: &Clip) -> Picture {
    let decoded = Decoder::open(Engine::Software, clip.codec, None)
        .unwrap()
        .decode(clip.data)
        .unwrap();
    let Some(Decoded::Memory(picture)) = decoded else {
        panic!("software decoding gave no picture");
    };
    picture
}

fn renderer_for(gpu: &Arc<Gpu>, picture: &Picture) -> Renderer {
    Renderer::new(gpu, picture.size, picture.chroma_size, picture.bit_depth).unwrap()
}

fn render(renderer: &mut Renderer, gpu: &Arc<Gpu>, picture: Option<&Picture>, size: Size) -> Vec<u8> {
    if let Some(picture) = picture {
        renderer.upload(&Decoded::Memory(picture.clone())).unwrap();
    }
    let target = Target::offscreen(gpu, size).unwrap();
    renderer.draw(&target).unwrap();
    renderer.read_back(&target).unwrap()
}

fn pixel(rgba: &[u8], width: u32, x: u32, y: u32) -> [u8; 3] {
    let at = (y * width + x) as usize * 4;
    [rgba[at], rgba[at + 1], rgba[at + 2]]
}

fn near(actual: [u8; 3], expected: [u8; 3]) -> bool {
    actual
        .iter()
        .zip(expected)
        .all(|(a, e)| (i32::from(*a) - i32::from(e)).abs() <= 6)
}

fn split_picture(size: Size) -> Picture {
    let chroma_size = planes::chroma_size(size, openremote_media::Chroma::Yuv420);
    let mut luma = vec![235u8; usize::try_from(size.area()).unwrap()];
    luma[usize::try_from(size.area()).unwrap() / 2..].fill(16);
    Picture {
        size,
        chroma_size,
        bit_depth: 8,
        luma,
        chroma: vec![128; usize::try_from(chroma_size.area()).unwrap() * 2],
    }
}

#[test]
#[ignore = "needs a Vulkan device (Mesa lavapipe is enough)"]
fn every_clip_renders_as_its_solid_colour() {
    let gpu = gpu();
    for clip in &CLIPS {
        let picture = picture_of(clip);
        let mut renderer = renderer_for(&gpu, &picture);
        let rgba = render(&mut renderer, &gpu, Some(&picture), clip.size);
        for (x, y) in [(1, 1), (128, 128), (254, 254), (3, 250)] {
            let got = pixel(&rgba, clip.size.w, x, y);
            assert!(
                near(got, clip.rgb),
                "{:?} {:?} at {x},{y}: {got:?}",
                clip.codec,
                clip.chroma
            );
        }
    }
}

#[test]
#[ignore = "needs a Vulkan device (Mesa lavapipe is enough)"]
fn the_top_of_the_video_stays_at_the_top_of_the_image() {
    let gpu = gpu();
    let size = Size::new(16, 16);
    let picture = split_picture(size);
    let mut renderer = renderer_for(&gpu, &picture);
    let rgba = render(&mut renderer, &gpu, Some(&picture), size);
    assert!(near(pixel(&rgba, 16, 8, 2), [255, 255, 255]));
    assert!(near(pixel(&rgba, 16, 8, 13), [0, 0, 0]));
}

#[test]
#[ignore = "needs a Vulkan device (Mesa lavapipe is enough)"]
fn a_wider_window_letterboxes_the_picture_in_black() {
    let gpu = gpu();
    let clip = &CLIPS[3];
    let picture = picture_of(clip);
    let mut renderer = renderer_for(&gpu, &picture);
    let rgba = render(&mut renderer, &gpu, Some(&picture), Size::new(128, 64));
    assert!(near(pixel(&rgba, 128, 4, 32), [0, 0, 0]));
    assert!(near(pixel(&rgba, 128, 123, 32), [0, 0, 0]));
    assert!(near(pixel(&rgba, 128, 64, 32), clip.rgb));
    assert!(near(pixel(&rgba, 128, 33, 1), clip.rgb));
}

#[test]
#[ignore = "needs a Vulkan device (Mesa lavapipe is enough)"]
fn shrinking_the_picture_keeps_its_colour() {
    let gpu = gpu();
    let clip = &CLIPS[2];
    let picture = picture_of(clip);
    let mut renderer = renderer_for(&gpu, &picture);
    let rgba = render(&mut renderer, &gpu, Some(&picture), Size::new(24, 24));
    assert!(near(pixel(&rgba, 24, 12, 12), clip.rgb));
    assert!(near(pixel(&rgba, 24, 0, 23), clip.rgb));
}

#[test]
#[ignore = "needs a Vulkan device (Mesa lavapipe is enough)"]
fn a_refined_tile_covers_the_video_until_it_is_cleared() {
    let gpu = gpu();
    let clip = &CLIPS[3];
    let picture = picture_of(clip);
    let mut renderer = renderer_for(&gpu, &picture);
    let rect = Rect::new(0, 0, 32, 64);
    let white = [255u8; 32 * 64 * 4];
    renderer.upload_overlay(rect, &white).unwrap();
    let covered = render(&mut renderer, &gpu, Some(&picture), clip.size);
    let width = clip.size.w;
    assert!(near(pixel(&covered, width, 10, 10), [255, 255, 255]));
    assert!(near(pixel(&covered, width, 50, 10), clip.rgb));
    renderer.clear_overlay(Rect::new(0, 0, 16, 64)).unwrap();
    let partly = render(&mut renderer, &gpu, None, clip.size);
    assert!(near(pixel(&partly, width, 10, 10), clip.rgb));
    assert!(near(pixel(&partly, width, 20, 10), [255, 255, 255]));
}

#[test]
#[ignore = "needs a Vulkan device (Mesa lavapipe is enough)"]
fn redrawing_without_a_new_picture_shows_the_last_one() {
    let gpu = gpu();
    let clip = &CLIPS[0];
    let picture = picture_of(clip);
    let mut renderer = renderer_for(&gpu, &picture);
    render(&mut renderer, &gpu, Some(&picture), clip.size);
    let again = render(&mut renderer, &gpu, None, clip.size);
    assert!(near(pixel(&again, clip.size.w, 128, 128), clip.rgb));
}

#[test]
#[ignore = "needs a Vulkan device (Mesa lavapipe is enough)"]
fn a_picture_of_another_size_is_refused() {
    let gpu = gpu();
    let picture = picture_of(&CLIPS[3]);
    let mut renderer = renderer_for(&gpu, &picture);
    let other = split_picture(Size::new(16, 16));
    assert!(renderer.upload_picture(&other).is_err());
}

#[test]
#[ignore = "needs a Vulkan device (Mesa lavapipe is enough)"]
fn the_gpu_lists_only_exportable_modifiers() {
    let gpu = gpu();
    assert!(gpu.modifiers().len() < 64);
}
