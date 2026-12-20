use openremote_media::Point;
use openremote_proto::StateMachine;

const MICROS_PER_SECOND: u64 = 1_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CursorObservation {
    pub(crate) framebuffer: Option<u32>,
    pub(crate) point: Point,
    pub(crate) visible: bool,
}

impl CursorObservation {
    pub(crate) const HIDDEN: Self = Self {
        framebuffer: None,
        point: Point { x: 0, y: 0 },
        visible: false,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Observation {
    Gone,
    Present {
        framebuffer: Option<u32>,
        cursor: CursorObservation,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Event {
    Observed(Observation),
    SetFps(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Frame { framebuffer: u32, new_buffer: bool },
    CursorShape,
    CursorMoved { point: Point, visible: bool },
    Stopped,
}

#[derive(Debug)]
pub(crate) struct CaptureMachine {
    interval_us: u64,
    due_us: u64,
    framebuffer: Option<u32>,
    cursor_framebuffer: Option<u32>,
    cursor: Option<(Point, bool)>,
    stopped: bool,
}

fn interval_us(fps: u32) -> u64 {
    MICROS_PER_SECOND / u64::from(fps.max(1))
}

impl CaptureMachine {
    pub(crate) fn new(fps: u32) -> Self {
        Self {
            interval_us: interval_us(fps),
            due_us: 0,
            framebuffer: None,
            cursor_framebuffer: None,
            cursor: None,
            stopped: false,
        }
    }

    fn observed(&mut self, now_us: u64, observation: Observation, out: &mut Vec<Action>) {
        let Observation::Present { framebuffer, cursor } = observation else {
            self.stopped = true;
            out.push(Action::Stopped);
            return;
        };
        let following = self.due_us + self.interval_us;
        self.due_us = if following > now_us {
            following
        } else {
            now_us + self.interval_us
        };
        if let Some(id) = framebuffer {
            out.push(Action::Frame {
                framebuffer: id,
                new_buffer: framebuffer != self.framebuffer,
            });
        }
        self.framebuffer = framebuffer;
        if cursor.framebuffer.is_some() && cursor.framebuffer != self.cursor_framebuffer {
            out.push(Action::CursorShape);
        }
        self.cursor_framebuffer = cursor.framebuffer;
        let place = (cursor.point, cursor.visible);
        if self.cursor != Some(place) {
            self.cursor = Some(place);
            out.push(Action::CursorMoved {
                point: place.0,
                visible: place.1,
            });
        }
    }
}

impl StateMachine for CaptureMachine {
    type Event = Event;
    type Action = Action;

    fn handle(&mut self, now_us: u64, event: Event, out: &mut Vec<Action>) {
        if self.stopped {
            return;
        }
        match event {
            Event::Observed(observation) => self.observed(now_us, observation, out),
            Event::SetFps(fps) => {
                self.interval_us = interval_us(fps);
                self.due_us = self.due_us.min(now_us + self.interval_us);
            }
        }
    }

    fn next_deadline(&self) -> Option<u64> {
        (!self.stopped).then_some(self.due_us)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORIGIN: Point = Point { x: 0, y: 0 };

    fn present(framebuffer: u32) -> Event {
        Event::Observed(Observation::Present {
            framebuffer: Some(framebuffer),
            cursor: CursorObservation::HIDDEN,
        })
    }

    fn step(machine: &mut CaptureMachine, now_us: u64, event: Event) -> Vec<Action> {
        let mut out = Vec::new();
        machine.handle(now_us, event, &mut out);
        out
    }

    #[test]
    fn the_first_observation_is_due_immediately_and_sends_a_new_buffer() {
        let mut machine = CaptureMachine::new(50);
        assert_eq!(machine.next_deadline(), Some(0));
        assert_eq!(
            step(&mut machine, 1_000, present(7)),
            vec![
                Action::Frame {
                    framebuffer: 7,
                    new_buffer: true
                },
                Action::CursorMoved {
                    point: ORIGIN,
                    visible: false
                }
            ]
        );
        assert_eq!(machine.next_deadline(), Some(20_000));
    }

    #[test]
    fn an_unchanged_framebuffer_is_still_sent_because_kms_reports_no_damage() {
        let mut machine = CaptureMachine::new(50);
        step(&mut machine, 0, present(7));
        assert_eq!(
            step(&mut machine, 20_000, present(7)),
            vec![Action::Frame {
                framebuffer: 7,
                new_buffer: false
            }]
        );
    }

    #[test]
    fn a_page_flip_asks_for_a_new_buffer() {
        let mut machine = CaptureMachine::new(50);
        step(&mut machine, 0, present(7));
        assert_eq!(
            step(&mut machine, 20_000, present(8)),
            vec![Action::Frame {
                framebuffer: 8,
                new_buffer: true
            }]
        );
    }

    #[test]
    fn nothing_scanned_out_sends_no_frame_but_keeps_the_cadence() {
        let mut machine = CaptureMachine::new(50);
        let idle = Event::Observed(Observation::Present {
            framebuffer: None,
            cursor: CursorObservation::HIDDEN,
        });
        assert_eq!(step(&mut machine, 0, idle).len(), 1);
        assert_eq!(machine.next_deadline(), Some(20_000));
        assert_eq!(
            step(&mut machine, 20_000, present(3)),
            vec![Action::Frame {
                framebuffer: 3,
                new_buffer: true
            }]
        );
    }

    #[test]
    fn a_late_observation_does_not_cause_a_burst_of_catch_up_frames() {
        let mut machine = CaptureMachine::new(50);
        step(&mut machine, 0, present(1));
        step(&mut machine, 500_000, present(1));
        assert_eq!(machine.next_deadline(), Some(520_000));
    }

    #[test]
    fn a_vanished_target_stops_the_capture_for_good() {
        let mut machine = CaptureMachine::new(50);
        step(&mut machine, 0, present(1));
        assert_eq!(
            step(&mut machine, 20_000, Event::Observed(Observation::Gone)),
            vec![Action::Stopped]
        );
        assert_eq!(machine.next_deadline(), None);
        assert_eq!(step(&mut machine, 40_000, present(1)), Vec::new());
    }

    #[test]
    fn a_new_cursor_image_is_announced_once_and_only_when_it_changes() {
        let mut machine = CaptureMachine::new(50);
        let with_cursor = |framebuffer: u32, x: i32| {
            Event::Observed(Observation::Present {
                framebuffer: Some(1),
                cursor: CursorObservation {
                    framebuffer: Some(framebuffer),
                    point: Point { x, y: 5 },
                    visible: true,
                },
            })
        };
        let first = step(&mut machine, 0, with_cursor(40, 10));
        assert_eq!(
            first,
            vec![
                Action::Frame {
                    framebuffer: 1,
                    new_buffer: true
                },
                Action::CursorShape,
                Action::CursorMoved {
                    point: Point { x: 10, y: 5 },
                    visible: true
                }
            ]
        );
        assert_eq!(
            step(&mut machine, 20_000, with_cursor(40, 10)),
            vec![Action::Frame {
                framebuffer: 1,
                new_buffer: false
            }]
        );
        assert_eq!(
            step(&mut machine, 40_000, with_cursor(40, 12)),
            vec![
                Action::Frame {
                    framebuffer: 1,
                    new_buffer: false
                },
                Action::CursorMoved {
                    point: Point { x: 12, y: 5 },
                    visible: true
                }
            ]
        );
        assert_eq!(
            step(&mut machine, 60_000, with_cursor(41, 12)),
            vec![
                Action::Frame {
                    framebuffer: 1,
                    new_buffer: false
                },
                Action::CursorShape
            ]
        );
    }

    #[test]
    fn hiding_the_cursor_is_reported_as_a_move() {
        let mut machine = CaptureMachine::new(50);
        let shown = Event::Observed(Observation::Present {
            framebuffer: None,
            cursor: CursorObservation {
                framebuffer: Some(2),
                point: ORIGIN,
                visible: true,
            },
        });
        step(&mut machine, 0, shown);
        let hidden = Event::Observed(Observation::Present {
            framebuffer: None,
            cursor: CursorObservation {
                framebuffer: Some(2),
                point: ORIGIN,
                visible: false,
            },
        });
        assert_eq!(
            step(&mut machine, 20_000, hidden),
            vec![Action::CursorMoved {
                point: ORIGIN,
                visible: false
            }]
        );
    }

    #[test]
    fn a_new_frame_rate_takes_effect_for_the_next_frame() {
        let mut machine = CaptureMachine::new(10);
        step(&mut machine, 0, present(1));
        assert_eq!(machine.next_deadline(), Some(100_000));
        step(&mut machine, 10_000, Event::SetFps(100));
        assert_eq!(machine.next_deadline(), Some(20_000));
        step(&mut machine, 20_000, present(1));
        assert_eq!(machine.next_deadline(), Some(30_000));
    }

    #[test]
    fn a_zero_frame_rate_is_treated_as_one() {
        let mut machine = CaptureMachine::new(0);
        step(&mut machine, 0, present(1));
        assert_eq!(machine.next_deadline(), Some(1_000_000));
    }
}
