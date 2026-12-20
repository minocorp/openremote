use arbitrary::{Arbitrary, Unstructured};
use openremote_media::{Rect, refine};

const BYTES_PER_PIXEL: usize = 4;

#[derive(Debug, Arbitrary)]
struct Tile<'a> {
    w: u16,
    h: u16,
    qoi: &'a [u8],
}

pub(crate) fn run(data: &[u8]) {
    let Ok(tile) = Tile::arbitrary_take_rest(Unstructured::new(data)) else {
        return;
    };
    let rect = Rect::new(0, 0, u32::from(tile.w), u32::from(tile.h));
    if let Ok(pixels) = refine::decode(rect, tile.qoi) {
        assert_eq!(
            pixels.len(),
            usize::from(tile.w) * usize::from(tile.h) * BYTES_PER_PIXEL
        );
    }
}
