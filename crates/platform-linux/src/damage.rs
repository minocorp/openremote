use openremote_media::{Rect, Size};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Damage {
    Unknown,
    Regions(Vec<(i32, i32, u32, u32)>),
}

impl Damage {
    pub(crate) fn rects(&self, frame: Size) -> Vec<Rect> {
        let whole = Rect::new(0, 0, frame.w, frame.h);
        match self {
            Self::Unknown if whole.is_empty() => Vec::new(),
            Self::Unknown => vec![whole],
            Self::Regions(regions) => regions
                .iter()
                .filter_map(|&(x, y, w, h)| clipped(x, y, w, h)?.intersect(whole))
                .collect(),
        }
    }
}

fn clipped(x: i32, y: i32, w: u32, h: u32) -> Option<Rect> {
    let right = i64::from(x) + i64::from(w);
    let bottom = i64::from(y) + i64::from(h);
    let left = i64::from(x).max(0);
    let top = i64::from(y).max(0);
    let width = u32::try_from(right - left).ok()?;
    let height = u32::try_from(bottom - top).ok()?;
    Some(Rect::new(
        u32::try_from(left).ok()?,
        u32::try_from(top).ok()?,
        width,
        height,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Size = Size::new(1920, 1080);

    #[test]
    fn without_damage_metadata_the_whole_frame_changed() {
        assert_eq!(Damage::Unknown.rects(FRAME), vec![Rect::new(0, 0, 1920, 1080)]);
    }

    #[test]
    fn empty_damage_means_nothing_changed() {
        assert_eq!(Damage::Regions(vec![]).rects(FRAME), Vec::<Rect>::new());
    }

    #[test]
    fn regions_are_clipped_to_the_frame() {
        let damage = Damage::Regions(vec![
            (10, 20, 30, 40),
            (-5, -5, 10, 10),
            (1900, 1070, 100, 100),
            (3000, 0, 10, 10),
            (0, 0, 0, 10),
            (-20, 0, 10, 10),
        ]);
        assert_eq!(
            damage.rects(FRAME),
            vec![
                Rect::new(10, 20, 30, 40),
                Rect::new(0, 0, 5, 5),
                Rect::new(1900, 1070, 20, 10),
            ]
        );
    }
}
