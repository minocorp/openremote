use openremote_media::{AfterFailure, EncodedFrame, KeyframeGate, StreamParams};
use openremote_proto::StateMachine;

use super::engine::{Engine, EngineCap, choose};

const REPLAY_LIMIT_FRAMES: usize = 8;

#[derive(Debug)]
pub(crate) enum Event {
    Configure(StreamParams),
    Frame(EncodedFrame),
    Unopened(Engine),
    Failed(Engine),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Action {
    Open(Engine, StreamParams),
    Decode(EncodedFrame),
    Replay(Vec<EncodedFrame>),
    RequestKeyframe,
    GiveUp,
}

#[derive(Debug)]
pub(crate) struct Recovery {
    caps: Vec<EngineCap>,
    params: Option<StreamParams>,
    engine: Option<Engine>,
    failed: Vec<Engine>,
    chain: Vec<EncodedFrame>,
    chain_whole: bool,
    gate: KeyframeGate,
}

impl Recovery {
    pub(crate) const fn new(caps: Vec<EngineCap>) -> Self {
        Self {
            caps,
            params: None,
            engine: None,
            failed: Vec::new(),
            chain: Vec::new(),
            chain_whole: false,
            gate: KeyframeGate::new(),
        }
    }

    fn forget_chain(&mut self, whole: bool) {
        self.chain.clear();
        self.chain_whole = whole;
    }

    fn remember(&mut self, frame: &EncodedFrame) {
        if frame.keyframe {
            self.forget_chain(true);
        }
        if !self.chain_whole {
            return;
        }
        if self.chain.len() == REPLAY_LIMIT_FRAMES {
            self.forget_chain(false);
            return;
        }
        self.chain.push(frame.clone());
    }

    fn frame(&mut self, frame: EncodedFrame, out: &mut Vec<Action>) {
        if self.gate.admit(frame.keyframe) {
            self.remember(&frame);
            out.push(Action::Decode(frame));
        }
    }

    fn fail(&mut self, engine: Engine, opening: bool, out: &mut Vec<Action>) {
        let (Some(current), Some(params)) = (self.engine, self.params) else {
            return;
        };
        if engine != current {
            return;
        }
        if engine == Engine::Software {
            let after = if opening {
                AfterFailure::GiveUp
            } else {
                self.gate.failed()
            };
            out.push(match after {
                AfterFailure::RequestKeyframe => Action::RequestKeyframe,
                AfterFailure::GiveUp => Action::GiveUp,
            });
            return;
        }
        self.failed.push(engine);
        let next = choose(&self.caps, &params, &self.failed);
        self.engine = Some(next);
        out.push(Action::Open(next, params));
        if self.chain_whole && !self.chain.is_empty() {
            out.push(Action::Replay(self.chain.clone()));
        } else if !self.gate.awaits_keyframe() {
            self.gate.await_keyframe();
            out.push(Action::RequestKeyframe);
        }
    }
}

impl StateMachine for Recovery {
    type Event = Event;
    type Action = Action;

    fn handle(&mut self, _now_us: u64, event: Event, out: &mut Vec<Action>) {
        match event {
            Event::Configure(params) => {
                self.forget_chain(false);
                self.gate = KeyframeGate::new();
                let engine = choose(&self.caps, &params, &self.failed);
                self.params = Some(params);
                self.engine = Some(engine);
                out.push(Action::Open(engine, params));
            }
            Event::Frame(frame) => self.frame(frame, out),
            Event::Unopened(engine) => self.fail(engine, true, out),
            Event::Failed(engine) => self.fail(engine, false, out),
        }
    }

    fn next_deadline(&self) -> Option<u64> {
        None
    }
}

#[cfg(test)]
mod tests {
    use openremote_media::{Bytes, Chroma, Codec, ColorSpace, DecodeCap, Size};

    use super::*;

    fn params() -> StreamParams {
        StreamParams {
            codec: Codec::Hevc,
            chroma: Chroma::Yuv420,
            bit_depth: 8,
            pixel_size: Size::new(1920, 1080),
            fps: 60,
            color: ColorSpace::Srgb,
            ltr: false,
        }
    }

    fn caps() -> Vec<EngineCap> {
        [Engine::Vulkan, Engine::Vaapi, Engine::Software]
            .into_iter()
            .map(|engine| EngineCap {
                engine,
                cap: DecodeCap {
                    codec: Codec::Hevc,
                    chroma: Chroma::Yuv420,
                    bit_depth: 8,
                    max: Size::new(3840, 2160),
                },
            })
            .collect()
    }

    fn frame(number: u32, keyframe: bool, bytes: usize) -> EncodedFrame {
        EncodedFrame {
            epoch: 1,
            frame: number,
            keyframe,
            ltr: false,
            capture_us: 0,
            ready_us: 0,
            data: Bytes::from(vec![0u8; bytes]),
        }
    }

    fn run(recovery: &mut Recovery, events: Vec<Event>) -> Vec<Action> {
        let mut out = Vec::new();
        for event in events {
            recovery.handle(0, event, &mut out);
        }
        out
    }

    fn configured() -> Recovery {
        let mut recovery = Recovery::new(caps());
        run(&mut recovery, vec![Event::Configure(params())]);
        recovery
    }

    #[test]
    fn a_new_stream_opens_the_most_preferred_engine() {
        let mut recovery = Recovery::new(caps());
        assert_eq!(
            run(&mut recovery, vec![Event::Configure(params())]),
            vec![Action::Open(Engine::Vulkan, params())]
        );
    }

    #[test]
    fn every_frame_is_decoded_in_order() {
        let mut recovery = configured();
        let actions = run(
            &mut recovery,
            vec![Event::Frame(frame(1, true, 4)), Event::Frame(frame(2, false, 4))],
        );
        assert_eq!(
            actions,
            vec![
                Action::Decode(frame(1, true, 4)),
                Action::Decode(frame(2, false, 4))
            ]
        );
    }

    #[test]
    fn a_hardware_failure_reopens_the_next_engine_and_replays_since_the_keyframe() {
        let mut recovery = configured();
        run(
            &mut recovery,
            vec![
                Event::Frame(frame(1, false, 4)),
                Event::Frame(frame(2, true, 4)),
                Event::Frame(frame(3, false, 4)),
            ],
        );
        assert_eq!(
            run(&mut recovery, vec![Event::Failed(Engine::Vulkan)]),
            vec![
                Action::Open(Engine::Vaapi, params()),
                Action::Replay(vec![frame(2, true, 4), frame(3, false, 4)])
            ]
        );
    }

    #[test]
    fn a_failure_before_any_keyframe_reopens_without_replaying_or_asking() {
        let mut recovery = configured();
        run(&mut recovery, vec![Event::Frame(frame(1, false, 4))]);
        assert_eq!(
            run(&mut recovery, vec![Event::Failed(Engine::Vulkan)]),
            vec![Action::Open(Engine::Vaapi, params())]
        );
    }

    fn software_only() -> Recovery {
        let mut recovery = Recovery::new(Vec::new());
        assert_eq!(
            run(&mut recovery, vec![Event::Configure(params())]),
            vec![Action::Open(Engine::Software, params())]
        );
        recovery
    }

    #[test]
    fn delta_frames_before_the_first_keyframe_are_not_decoded() {
        let mut recovery = configured();
        assert_eq!(run(&mut recovery, vec![Event::Frame(frame(1, false, 4))]), vec![]);
        assert_eq!(
            run(&mut recovery, vec![Event::Frame(frame(2, true, 4))]),
            vec![Action::Decode(frame(2, true, 4))]
        );
    }

    #[test]
    fn a_software_failure_asks_for_a_keyframe_and_skips_delta_frames_until_it_comes() {
        let mut recovery = software_only();
        run(
            &mut recovery,
            vec![Event::Frame(frame(1, true, 4)), Event::Frame(frame(2, false, 4))],
        );
        assert_eq!(
            run(&mut recovery, vec![Event::Failed(Engine::Software)]),
            vec![Action::RequestKeyframe]
        );
        assert_eq!(
            run(
                &mut recovery,
                vec![Event::Frame(frame(3, false, 4)), Event::Frame(frame(4, true, 4))]
            ),
            vec![Action::Decode(frame(4, true, 4))]
        );
    }

    #[test]
    fn a_keyframe_even_the_software_decoder_cannot_decode_gives_up() {
        let mut recovery = software_only();
        run(&mut recovery, vec![Event::Frame(frame(1, true, 4))]);
        assert_eq!(
            run(&mut recovery, vec![Event::Failed(Engine::Software)]),
            vec![Action::GiveUp]
        );
    }

    #[test]
    fn a_software_decoder_that_cannot_open_gives_up() {
        let mut recovery = software_only();
        assert_eq!(
            run(&mut recovery, vec![Event::Unopened(Engine::Software)]),
            vec![Action::GiveUp]
        );
    }

    #[test]
    fn a_hardware_decoder_that_cannot_open_falls_back_to_the_next_engine() {
        let mut recovery = configured();
        assert_eq!(
            run(&mut recovery, vec![Event::Unopened(Engine::Vulkan)]),
            vec![Action::Open(Engine::Vaapi, params())]
        );
    }

    #[test]
    fn every_engine_failing_the_first_keyframe_ends_in_giving_up() {
        let mut recovery = configured();
        run(&mut recovery, vec![Event::Frame(frame(1, true, 4))]);
        assert_eq!(
            run(
                &mut recovery,
                vec![
                    Event::Failed(Engine::Vulkan),
                    Event::Failed(Engine::Vaapi),
                    Event::Failed(Engine::Software)
                ]
            ),
            vec![
                Action::Open(Engine::Vaapi, params()),
                Action::Replay(vec![frame(1, true, 4)]),
                Action::Open(Engine::Software, params()),
                Action::Replay(vec![frame(1, true, 4)]),
                Action::GiveUp
            ]
        );
    }

    #[test]
    fn a_late_report_about_an_engine_already_replaced_is_ignored() {
        let mut recovery = configured();
        run(&mut recovery, vec![Event::Failed(Engine::Vulkan)]);
        assert_eq!(run(&mut recovery, vec![Event::Failed(Engine::Vulkan)]), vec![]);
    }

    #[test]
    fn a_failed_engine_stays_out_for_the_next_stream() {
        let mut recovery = configured();
        run(
            &mut recovery,
            vec![Event::Failed(Engine::Vulkan), Event::Failed(Engine::Vaapi)],
        );
        assert_eq!(
            run(&mut recovery, vec![Event::Configure(params())]),
            vec![Action::Open(Engine::Software, params())]
        );
    }

    #[test]
    fn reconfiguring_forgets_the_frames_of_the_old_stream() {
        let mut recovery = configured();
        run(
            &mut recovery,
            vec![Event::Frame(frame(1, true, 4)), Event::Configure(params())],
        );
        assert_eq!(
            run(&mut recovery, vec![Event::Failed(Engine::Vulkan)]),
            vec![Action::Open(Engine::Vaapi, params())]
        );
    }

    fn chain(frames: usize) -> Vec<EncodedFrame> {
        (0..frames)
            .map(|index| frame(u32::try_from(index).unwrap(), index == 0, 4))
            .collect()
    }

    #[test]
    fn a_chain_up_to_the_replay_limit_is_replayed() {
        let mut recovery = configured();
        let frames = chain(REPLAY_LIMIT_FRAMES);
        run(&mut recovery, frames.iter().cloned().map(Event::Frame).collect());
        assert_eq!(
            run(&mut recovery, vec![Event::Failed(Engine::Vulkan)]),
            vec![Action::Open(Engine::Vaapi, params()), Action::Replay(frames)]
        );
    }

    #[test]
    fn a_chain_too_long_to_replay_asks_for_a_keyframe_and_skips_delta_frames_until_it_comes() {
        let mut recovery = configured();
        let frames = chain(REPLAY_LIMIT_FRAMES + 1);
        run(&mut recovery, frames.into_iter().map(Event::Frame).collect());
        assert_eq!(
            run(&mut recovery, vec![Event::Failed(Engine::Vulkan)]),
            vec![Action::Open(Engine::Vaapi, params()), Action::RequestKeyframe]
        );
        assert_eq!(
            run(
                &mut recovery,
                vec![
                    Event::Frame(frame(20, false, 4)),
                    Event::Frame(frame(21, true, 4))
                ]
            ),
            vec![Action::Decode(frame(21, true, 4))]
        );
        assert_eq!(
            run(&mut recovery, vec![Event::Failed(Engine::Vaapi)]),
            vec![
                Action::Open(Engine::Software, params()),
                Action::Replay(vec![frame(21, true, 4)])
            ]
        );
    }

    #[test]
    fn a_failure_before_configuration_does_nothing() {
        let mut recovery = Recovery::new(caps());
        assert_eq!(run(&mut recovery, vec![Event::Failed(Engine::Vulkan)]), vec![]);
        assert_eq!(recovery.next_deadline(), None);
    }
}
