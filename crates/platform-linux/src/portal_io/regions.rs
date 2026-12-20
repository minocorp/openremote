use crate::pointer::Region;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Area {
    pub(super) rect: Region,
    pub(super) mapping_id: Option<String>,
}

pub(super) fn locate<'a>(
    display: Region,
    streams: &[Area],
    candidates: &(impl Iterator<Item = (usize, &'a [Area])> + Clone),
) -> Option<(usize, Region)> {
    let areas = || {
        candidates
            .clone()
            .flat_map(|(index, areas)| areas.iter().map(move |area| (index, area)))
    };
    let same_rect = areas().find(|(_, area)| area.rect == display);
    let same_mapping = || {
        let id = streams
            .iter()
            .find(|stream| stream.rect == display)?
            .mapping_id
            .as_deref()?;
        areas().find(|(_, area)| area.mapping_id.as_deref() == Some(id))
    };
    if let Some((index, area)) = same_rect.or_else(same_mapping) {
        return Some((index, area.rect));
    }
    let (center_x, center_y) = display.point(32768, 32768);
    areas()
        .find(|(_, area)| area.rect.contains(center_x, center_y))
        .map(|(index, _)| (index, display))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT: Region = Region {
        x: 0,
        y: 0,
        w: 1920,
        h: 1080,
    };
    const RIGHT: Region = Region {
        x: 1920,
        y: 0,
        w: 2560,
        h: 1440,
    };

    fn area(rect: Region, mapping_id: Option<&str>) -> Area {
        Area {
            rect,
            mapping_id: mapping_id.map(str::to_owned),
        }
    }

    fn candidates(devices: &[Vec<Area>]) -> impl Iterator<Item = (usize, &[Area])> + Clone {
        devices
            .iter()
            .enumerate()
            .map(|(index, areas)| (index, areas.as_slice()))
    }

    #[test]
    fn a_region_with_the_displays_rectangle_is_chosen_on_its_device() {
        let devices = [vec![area(LEFT, None)], vec![area(RIGHT, None)]];
        assert_eq!(locate(RIGHT, &[], &candidates(&devices)), Some((1, RIGHT)));
        assert_eq!(locate(LEFT, &[], &candidates(&devices)), Some((0, LEFT)));
    }

    #[test]
    fn the_mapping_id_of_the_matching_stream_finds_a_region_of_another_size() {
        let scaled = Region {
            x: 1920,
            y: 0,
            w: 1280,
            h: 720,
        };
        let devices = [vec![area(LEFT, Some("a"))], vec![area(scaled, Some("b"))]];
        let streams = [area(LEFT, Some("a")), area(RIGHT, Some("b"))];
        assert_eq!(locate(RIGHT, &streams, &candidates(&devices)), Some((1, scaled)));
    }

    #[test]
    fn a_stream_without_a_mapping_id_does_not_match_anything() {
        let other = Region {
            x: 5000,
            y: 0,
            w: 100,
            h: 100,
        };
        let devices = [vec![area(other, None)]];
        let streams = [area(RIGHT, None)];
        assert_eq!(locate(RIGHT, &streams, &candidates(&devices)), None);
    }

    #[test]
    fn one_big_region_around_the_display_keeps_the_displays_own_rectangle() {
        let everything = Region {
            x: 0,
            y: 0,
            w: 4480,
            h: 1440,
        };
        let devices = [vec![area(everything, None)]];
        assert_eq!(locate(RIGHT, &[], &candidates(&devices)), Some((0, RIGHT)));
    }

    #[test]
    fn a_display_outside_every_region_is_not_found() {
        let devices = [vec![area(LEFT, None)]];
        assert_eq!(locate(RIGHT, &[], &candidates(&devices)), None);
        assert_eq!(locate(RIGHT, &[], &candidates(&[])), None);
    }

    #[test]
    fn an_exact_rectangle_wins_over_a_mapping_id_and_a_containing_region() {
        let everything = Region {
            x: 0,
            y: 0,
            w: 4480,
            h: 1440,
        };
        let devices = [
            vec![area(everything, Some("all"))],
            vec![area(RIGHT, Some("right"))],
        ];
        let streams = [area(RIGHT, Some("all"))];
        assert_eq!(locate(RIGHT, &streams, &candidates(&devices)), Some((1, RIGHT)));
    }
}
