use bytes::Bytes;

use crate::types::{Rect, Size};

pub const TILE: u32 = 256;

#[derive(Debug, thiserror::Error)]
pub enum RefineError {
    #[error("tile pixels do not match its size")]
    SizeMismatch,
    #[error(transparent)]
    Qoi(#[from] qoi::Error),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DirtyGrid {
    columns: u32,
    rows: u32,
    frame: Size,
    cells: Vec<bool>,
}

impl DirtyGrid {
    pub fn new(frame: Size) -> Self {
        let columns = frame.w.div_ceil(TILE);
        let rows = frame.h.div_ceil(TILE);
        Self {
            columns,
            rows,
            frame,
            cells: vec![false; (columns * rows) as usize],
        }
    }

    pub fn mark(&mut self, rect: Rect) {
        let Some(rect) = rect.intersect(Rect::new(0, 0, self.frame.w, self.frame.h)) else {
            return;
        };
        for row in rect.y / TILE..rect.bottom().div_ceil(TILE) {
            for column in rect.x / TILE..rect.right().div_ceil(TILE) {
                self.cells[(row * self.columns + column) as usize] = true;
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        !self.cells.contains(&true)
    }

    pub fn take(&mut self) -> Vec<Rect> {
        let mut tiles = Vec::new();
        for row in 0..self.rows {
            for column in 0..self.columns {
                let cell = &mut self.cells[(row * self.columns + column) as usize];
                if std::mem::take(cell) {
                    let x = column * TILE;
                    let y = row * TILE;
                    tiles.push(Rect::new(
                        x,
                        y,
                        TILE.min(self.frame.w - x),
                        TILE.min(self.frame.h - y),
                    ));
                }
            }
        }
        tiles
    }
}

pub fn encode(rect: Rect, rgba: &[u8]) -> Result<Bytes, RefineError> {
    if rgba.len() != rect.w as usize * rect.h as usize * 4 {
        return Err(RefineError::SizeMismatch);
    }
    Ok(Bytes::from(qoi::encode_to_vec(rgba, rect.w, rect.h)?))
}

pub fn decode(rect: Rect, qoi: &[u8]) -> Result<Vec<u8>, RefineError> {
    let header = qoi::decode_header(qoi)?;
    let fits = rect.w <= TILE && rect.h <= TILE;
    if !fits || header.width != rect.w || header.height != rect.h || header.channels != qoi::Channels::Rgba {
        return Err(RefineError::SizeMismatch);
    }
    Ok(qoi::decode_to_vec(qoi)?.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_every_touched_tile_and_clips_edges() {
        let mut grid = DirtyGrid::new(Size::new(600, 300));
        grid.mark(Rect::new(250, 10, 20, 260));
        assert_eq!(
            grid.take(),
            vec![
                Rect::new(0, 0, 256, 256),
                Rect::new(256, 0, 256, 256),
                Rect::new(0, 256, 256, 44),
                Rect::new(256, 256, 256, 44),
            ]
        );
        assert!(grid.is_empty());
    }

    #[test]
    fn edge_tiles_are_cut_to_the_frame() {
        let mut grid = DirtyGrid::new(Size::new(600, 300));
        grid.mark(Rect::new(590, 290, 100, 100));
        assert_eq!(grid.take(), vec![Rect::new(512, 256, 88, 44)]);
    }

    #[test]
    fn ignores_rects_outside_the_frame() {
        let mut grid = DirtyGrid::new(Size::new(100, 100));
        grid.mark(Rect::new(200, 200, 10, 10));
        assert!(grid.is_empty());
    }

    #[test]
    fn qoi_round_trips() {
        let rect = Rect::new(0, 0, 3, 2);
        let rgba: Vec<u8> = (0..24).collect();
        let packed = encode(rect, &rgba).unwrap();
        assert_eq!(decode(rect, &packed).unwrap(), rgba);
    }

    #[test]
    fn rejects_mismatched_sizes() {
        assert!(matches!(
            encode(Rect::new(0, 0, 2, 2), &[0; 4]),
            Err(RefineError::SizeMismatch)
        ));
        let packed = encode(Rect::new(0, 0, 1, 1), &[1, 2, 3, 4]).unwrap();
        assert!(matches!(
            decode(Rect::new(0, 0, 2, 1), &packed),
            Err(RefineError::SizeMismatch)
        ));
    }

    fn header_only(w: u32, h: u32) -> Vec<u8> {
        [&b"qoif"[..], &w.to_be_bytes(), &h.to_be_bytes(), &[4, 0]].concat()
    }

    #[test]
    fn a_tile_is_refused_from_its_header_before_its_pixels_are_allocated() {
        let cases = [
            (Rect::new(0, 0, TILE, TILE), header_only(16_384, 16_384)),
            (
                Rect::new(0, 0, 4 * TILE, 4 * TILE),
                header_only(4 * TILE, 4 * TILE),
            ),
            (Rect::new(0, 0, TILE + 1, 1), header_only(TILE + 1, 1)),
        ];
        for (rect, qoi) in cases {
            assert!(
                matches!(decode(rect, &qoi), Err(RefineError::SizeMismatch)),
                "{rect:?}"
            );
        }
    }
}
