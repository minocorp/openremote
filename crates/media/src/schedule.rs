use crate::types::{Rect, Size};

const MAX_DIRTY_RECTS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capture<I> {
    pub image: I,
    pub at_us: u64,
    pub dirty: Vec<Rect>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event<I> {
    Started { frame: Size },
    Captured(Capture<I>),
    Encoded,
    Hold(bool),
    KeyframeRequested,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Encode<I> {
    pub image: I,
    pub frame: u32,
    pub keyframe: bool,
    pub capture_us: u64,
    pub presentation_us: u64,
    pub dirty: Vec<Rect>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodeSchedule<I> {
    max_in_flight: u32,
    frame: Option<Size>,
    waiting: Option<Capture<I>>,
    last_encoded: Option<(I, u64)>,
    in_flight: u32,
    held: bool,
    keyframe_wanted: bool,
    next_frame: u32,
    last_presentation_us: Option<u64>,
}

impl<I: Clone> EncodeSchedule<I> {
    pub fn new(max_in_flight: u32) -> Self {
        Self {
            max_in_flight,
            frame: None,
            waiting: None,
            last_encoded: None,
            in_flight: 0,
            held: false,
            keyframe_wanted: false,
            next_frame: 0,
            last_presentation_us: None,
        }
    }

    pub fn handle(&mut self, event: Event<I>) -> Option<Encode<I>> {
        match event {
            Event::Started { frame } => {
                self.frame = Some(frame);
                self.next_frame = 0;
                self.keyframe_wanted = true;
            }
            Event::Captured(capture) => self.store(capture),
            Event::Encoded => self.in_flight = self.in_flight.saturating_sub(1),
            Event::Hold(on) => self.held = on,
            Event::KeyframeRequested => self.keyframe_wanted = true,
        }
        self.next_encode()
    }

    fn store(&mut self, capture: Capture<I>) {
        let dirty = match self.waiting.take() {
            Some(previous) => merge_dirty(previous.dirty, capture.dirty),
            None => capture.dirty,
        };
        self.waiting = Some(Capture { dirty, ..capture });
    }

    fn next_encode(&mut self) -> Option<Encode<I>> {
        let frame_size = self.frame?;
        if self.held || self.in_flight >= self.max_in_flight {
            return None;
        }
        let capture = match self.waiting.take() {
            Some(capture) => capture,
            None if self.keyframe_wanted => {
                let (image, capture_us) = self.last_encoded.clone()?;
                Capture {
                    image,
                    at_us: capture_us,
                    dirty: Vec::new(),
                }
            }
            None => return None,
        };
        let frame = self.next_frame;
        self.next_frame = self.next_frame.wrapping_add(1);
        self.in_flight += 1;
        self.last_encoded = Some((capture.image.clone(), capture.at_us));
        let dirty = if frame == 0 {
            vec![Rect::new(0, 0, frame_size.w, frame_size.h)]
        } else {
            capture.dirty
        };
        let presentation_us = self
            .last_presentation_us
            .map_or(capture.at_us, |last| capture.at_us.max(last + 1));
        self.last_presentation_us = Some(presentation_us);
        Some(Encode {
            image: capture.image,
            frame,
            keyframe: std::mem::take(&mut self.keyframe_wanted),
            capture_us: capture.at_us,
            presentation_us,
            dirty,
        })
    }
}

fn merge_dirty(mut earlier: Vec<Rect>, later: Vec<Rect>) -> Vec<Rect> {
    earlier.extend(later);
    if earlier.len() <= MAX_DIRTY_RECTS {
        return earlier;
    }
    let bounds = earlier.iter().copied().reduce(|a, b| {
        let x = a.x.min(b.x);
        let y = a.y.min(b.y);
        Rect::new(x, y, a.right().max(b.right()) - x, a.bottom().max(b.bottom()) - y)
    });
    bounds.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: Size = Size::new(1920, 1080);
    const FULL: Rect = Rect::new(0, 0, 1920, 1080);

    fn capture(image: u32, dirty: &[Rect]) -> Event<u32> {
        Event::Captured(Capture {
            image,
            at_us: u64::from(image) * 1000,
            dirty: dirty.to_vec(),
        })
    }

    fn run(schedule: &mut EncodeSchedule<u32>, events: Vec<Event<u32>>) -> Vec<Encode<u32>> {
        events
            .into_iter()
            .filter_map(|event| schedule.handle(event))
            .collect()
    }

    fn encoded(out: &[Encode<u32>]) -> Vec<(u32, u32, bool)> {
        out.iter()
            .map(|encode| (encode.image, encode.frame, encode.keyframe))
            .collect()
    }

    fn started(max_in_flight: u32) -> EncodeSchedule<u32> {
        let mut schedule = EncodeSchedule::new(max_in_flight);
        run(&mut schedule, vec![Event::Started { frame: SIZE }]);
        schedule
    }

    #[test]
    fn prepared_captures_wait_and_the_newest_becomes_the_first_keyframe() {
        let mut schedule = EncodeSchedule::new(2);
        let out = run(&mut schedule, vec![capture(1, &[]), capture(2, &[])]);
        assert_eq!(out, []);
        let out = run(&mut schedule, vec![Event::Started { frame: SIZE }]);
        assert_eq!(encoded(&out), vec![(2, 0, true)]);
        assert_eq!(out[0].dirty, vec![FULL]);
    }

    #[test]
    fn captures_are_encoded_as_they_arrive_while_the_encoder_has_room() {
        let mut schedule = started(2);
        let out = run(
            &mut schedule,
            vec![capture(1, &[]), capture(2, &[Rect::new(0, 0, 8, 8)])],
        );
        assert_eq!(encoded(&out), vec![(1, 0, true), (2, 1, false)]);
        assert_eq!(out[1].dirty, vec![Rect::new(0, 0, 8, 8)]);
    }

    #[test]
    fn a_busy_encoder_keeps_only_the_newest_capture_with_merged_dirty_rects() {
        let a = Rect::new(0, 0, 8, 8);
        let b = Rect::new(100, 100, 8, 8);
        let cases = [
            (
                2,
                vec![
                    capture(1, &[]),
                    capture(2, &[]),
                    capture(3, &[a]),
                    capture(4, &[b]),
                ],
            ),
            (1, vec![capture(1, &[]), capture(3, &[a]), capture(4, &[b])]),
        ];
        for (max_in_flight, captures) in cases {
            let mut schedule = started(max_in_flight);
            let out = run(&mut schedule, captures);
            assert_eq!(out.len(), max_in_flight as usize);
            let out = run(&mut schedule, vec![Event::Encoded]);
            assert_eq!(encoded(&out), vec![(4, max_in_flight, false)]);
            assert_eq!(out[0].dirty, vec![a, b]);
            assert_eq!(out[0].capture_us, 4000);
        }
    }

    #[test]
    fn holding_keeps_only_the_newest_capture_until_released() {
        let mut schedule = started(2);
        let out = run(
            &mut schedule,
            vec![
                Event::Hold(true),
                capture(1, &[]),
                capture(2, &[]),
                capture(3, &[]),
            ],
        );
        assert_eq!(out, []);
        let out = run(&mut schedule, vec![Event::Hold(false)]);
        assert_eq!(encoded(&out), vec![(3, 0, true)]);
    }

    #[test]
    fn a_keyframe_request_on_a_still_screen_reencodes_the_last_capture() {
        let mut schedule = started(2);
        run(&mut schedule, vec![capture(1, &[]), Event::Encoded]);
        let out = run(&mut schedule, vec![Event::KeyframeRequested]);
        assert_eq!(encoded(&out), vec![(1, 1, true)]);
        assert_eq!(out[0].dirty, []);
    }

    #[test]
    fn a_reencoded_capture_is_presented_after_the_frame_before_it() {
        let mut schedule = started(2);
        let first = run(&mut schedule, vec![capture(1, &[]), Event::Encoded]);
        let again = run(&mut schedule, vec![Event::KeyframeRequested]);
        assert_eq!((first[0].capture_us, first[0].presentation_us), (1000, 1000));
        assert_eq!((again[0].capture_us, again[0].presentation_us), (1000, 1001));
    }

    #[test]
    fn a_keyframe_request_while_busy_marks_the_next_capture() {
        let mut schedule = started(2);
        run(&mut schedule, vec![capture(1, &[]), capture(2, &[])]);
        let out = run(
            &mut schedule,
            vec![Event::KeyframeRequested, capture(3, &[]), Event::Encoded],
        );
        assert_eq!(encoded(&out), vec![(3, 2, true)]);
        let mut schedule = started(1);
        run(&mut schedule, vec![capture(1, &[]), Event::KeyframeRequested]);
        let out = run(&mut schedule, vec![capture(2, &[]), Event::Encoded]);
        assert_eq!(encoded(&out), vec![(2, 1, true)]);
    }

    #[test]
    fn a_keyframe_request_before_any_capture_waits_for_one() {
        let mut schedule = started(2);
        assert_eq!(run(&mut schedule, vec![Event::KeyframeRequested]), []);
        assert_eq!(
            encoded(&run(&mut schedule, vec![capture(5, &[])])),
            vec![(5, 0, true)]
        );
    }

    #[test]
    fn restarting_numbers_frames_from_zero_with_a_keyframe_of_the_latest_capture() {
        let mut schedule = started(2);
        run(
            &mut schedule,
            vec![capture(1, &[]), Event::Encoded, capture(2, &[]), Event::Encoded],
        );
        let out = run(&mut schedule, vec![Event::Started { frame: SIZE }]);
        assert_eq!(encoded(&out), vec![(2, 0, true)]);
        assert_eq!(out[0].dirty, vec![FULL]);
    }

    #[test]
    fn too_many_dirty_rects_collapse_to_their_bounds() {
        let many: Vec<Rect> = (0..40).map(|i| Rect::new(i * 10, i, 5, 5)).collect();
        assert_eq!(merge_dirty(many.clone(), many), vec![Rect::new(0, 0, 395, 44)]);
    }

    #[test]
    fn dirty_rects_of_skipped_captures_collapse_once_there_are_too_many() {
        let mut schedule = started(1);
        run(&mut schedule, vec![capture(1, &[])]);
        let many: Vec<Rect> = (0..40).map(|i| Rect::new(i * 10, i * 5, 4, 4)).collect();
        let out = run(
            &mut schedule,
            vec![capture(2, &many), capture(3, &many), Event::Encoded],
        );
        assert_eq!(out[0].dirty, vec![Rect::new(0, 0, 394, 199)]);
    }

    #[test]
    fn finishing_more_encodes_than_were_started_does_not_open_extra_room() {
        let mut schedule = started(1);
        run(&mut schedule, vec![Event::Encoded, Event::Encoded]);
        let out = run(&mut schedule, vec![capture(1, &[]), capture(2, &[])]);
        assert_eq!(encoded(&out), vec![(1, 0, true)]);
    }
}
