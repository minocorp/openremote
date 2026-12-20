use openremote_media::Rect;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Work<F> {
    Encode(Encode<F>),
    Tiles(Vec<Rect>),
    Reconfigure { bitrate: Option<u32>, fps: Option<u32> },
    Wait(Option<u64>),
    Stop,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Encode<F> {
    pub(crate) frame: F,
    pub(crate) dirty: Vec<Rect>,
    pub(crate) keyframe: bool,
    pub(crate) recover_from: Option<u32>,
}

#[derive(Debug)]
pub(crate) struct Control<F> {
    pending: Option<F>,
    last: Option<F>,
    dirty: Vec<Rect>,
    hold: bool,
    keyframe: bool,
    recover_from: Option<u32>,
    tiles: Option<Vec<Rect>>,
    bitrate: Option<u32>,
    fps: Option<u32>,
    interval_us: u64,
    last_encode_us: Option<u64>,
    stopped: bool,
}

impl<F: Clone> Control<F> {
    pub(crate) fn new(fps: u32) -> Self {
        Self {
            pending: None,
            last: None,
            dirty: Vec::new(),
            hold: false,
            keyframe: true,
            recover_from: None,
            tiles: None,
            bitrate: None,
            fps: None,
            interval_us: interval_us(fps),
            last_encode_us: None,
            stopped: false,
        }
    }

    pub(crate) fn captured(&mut self, frame: F, dirty: &[Rect]) {
        self.last = Some(frame.clone());
        self.pending = Some(frame);
        self.dirty.extend_from_slice(dirty);
    }

    pub(crate) fn hold(&mut self, on: bool) {
        self.hold = on;
    }

    pub(crate) fn request_keyframe(&mut self) {
        self.keyframe = true;
    }

    pub(crate) fn recover_from(&mut self, frame: u32) {
        self.recover_from = Some(frame);
    }

    pub(crate) fn capture_tiles(&mut self, rects: &[Rect]) {
        self.tiles.get_or_insert_with(Vec::new).extend_from_slice(rects);
    }

    pub(crate) fn set_bitrate(&mut self, bps: u32) {
        self.bitrate = Some(bps);
    }

    pub(crate) fn set_fps(&mut self, fps: u32) {
        self.interval_us = interval_us(fps);
        self.fps = Some(fps);
    }

    pub(crate) fn stop(&mut self) {
        self.stopped = true;
    }

    pub(crate) fn latest(&self) -> Option<&F> {
        self.last.as_ref()
    }

    pub(crate) fn next(&mut self, now_us: u64) -> Work<F> {
        if self.stopped {
            return Work::Stop;
        }
        if self.bitrate.is_some() || self.fps.is_some() {
            return Work::Reconfigure {
                bitrate: self.bitrate.take(),
                fps: self.fps.take(),
            };
        }
        if let Some(rects) = self.tiles.take() {
            return Work::Tiles(rects);
        }
        if self.hold {
            return Work::Wait(None);
        }
        let repeat_last = self.keyframe || self.recover_from.is_some();
        let Some(frame) = self
            .pending
            .take()
            .or_else(|| self.last.clone().filter(|_| repeat_last))
        else {
            return Work::Wait(None);
        };
        let due_us = self
            .last_encode_us
            .map_or(0, |last| last.saturating_add(self.interval_us));
        if now_us < due_us && !self.keyframe {
            self.pending = Some(frame);
            return Work::Wait(Some(due_us));
        }
        self.last_encode_us = Some(now_us);
        Work::Encode(Encode {
            frame,
            dirty: std::mem::take(&mut self.dirty),
            keyframe: std::mem::take(&mut self.keyframe),
            recover_from: self.recover_from.take(),
        })
    }
}

fn interval_us(fps: u32) -> u64 {
    1_000_000 / u64::from(fps.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIXTY: u64 = 16_666;

    fn encode(frame: u32, dirty: &[Rect], keyframe: bool, recover_from: Option<u32>) -> Work<u32> {
        Work::Encode(Encode {
            frame,
            dirty: dirty.to_vec(),
            keyframe,
            recover_from,
        })
    }

    fn started() -> Control<u32> {
        let mut control = Control::new(60);
        control.captured(1, &[]);
        assert_eq!(control.next(0), encode(1, &[], true, None));
        control
    }

    #[test]
    fn nothing_is_encoded_before_the_first_capture() {
        let mut control = Control::<u32>::new(60);
        assert_eq!(control.next(0), Work::Wait(None));
    }

    #[test]
    fn the_first_frame_is_a_keyframe_and_later_ones_are_not() {
        let mut control = started();
        control.captured(2, &[Rect::new(0, 0, 8, 8)]);
        assert_eq!(
            control.next(SIXTY),
            encode(2, &[Rect::new(0, 0, 8, 8)], false, None)
        );
        assert_eq!(control.next(SIXTY * 5), Work::Wait(None));
    }

    #[test]
    fn a_newer_capture_replaces_a_waiting_one_and_their_dirty_rects_add_up() {
        let mut control = started();
        control.captured(2, &[Rect::new(0, 0, 1, 1)]);
        control.captured(3, &[Rect::new(5, 5, 1, 1)]);
        assert_eq!(
            control.next(SIXTY),
            encode(3, &[Rect::new(0, 0, 1, 1), Rect::new(5, 5, 1, 1)], false, None)
        );
    }

    #[test]
    fn encoding_waits_for_the_frame_interval() {
        let mut control = started();
        control.captured(2, &[]);
        assert_eq!(control.next(1_000), Work::Wait(Some(SIXTY)));
        assert_eq!(control.next(SIXTY), encode(2, &[], false, None));
        control.set_fps(30);
        assert_eq!(
            control.next(SIXTY),
            Work::Reconfigure {
                bitrate: None,
                fps: Some(30)
            }
        );
        control.captured(3, &[]);
        assert_eq!(control.next(SIXTY * 2), Work::Wait(Some(SIXTY + 33_333)));
    }

    #[test]
    fn holding_keeps_only_the_latest_capture_until_released() {
        let mut control = started();
        control.hold(true);
        control.captured(2, &[]);
        control.captured(3, &[]);
        assert_eq!(control.next(SIXTY * 10), Work::Wait(None));
        control.hold(false);
        assert_eq!(control.next(SIXTY * 10), encode(3, &[], false, None));
    }

    #[test]
    fn a_keyframe_request_on_a_still_screen_reencodes_the_last_capture_at_once() {
        let mut control = started();
        control.request_keyframe();
        assert_eq!(control.next(10), encode(1, &[], true, None));
        assert_eq!(control.next(SIXTY * 3), Work::Wait(None));
    }

    #[test]
    fn a_recovery_request_reencodes_the_last_capture_from_the_long_term_reference() {
        let mut control = started();
        control.recover_from(0);
        assert_eq!(control.next(SIXTY), encode(1, &[], false, Some(0)));
    }

    #[test]
    fn reconfiguration_and_tiles_come_before_encoding_and_stop_before_everything() {
        let mut control = started();
        control.captured(2, &[]);
        control.capture_tiles(&[Rect::new(0, 0, 256, 256)]);
        control.capture_tiles(&[Rect::new(256, 0, 256, 256)]);
        control.set_bitrate(5_000_000);
        assert_eq!(
            control.next(SIXTY),
            Work::Reconfigure {
                bitrate: Some(5_000_000),
                fps: None
            }
        );
        assert_eq!(
            control.next(SIXTY),
            Work::Tiles(vec![Rect::new(0, 0, 256, 256), Rect::new(256, 0, 256, 256)])
        );
        assert_eq!(control.next(SIXTY), encode(2, &[], false, None));
        assert_eq!(control.latest(), Some(&2));
        control.stop();
        control.captured(3, &[]);
        assert_eq!(control.next(SIXTY * 2), Work::Stop);
    }
}
