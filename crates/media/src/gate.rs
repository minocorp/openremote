use crate::present::PresenterSink;
use crate::types::CallError;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Stage {
    #[default]
    AwaitingKeyframe,
    TryingKeyframe,
    Decoding,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct KeyframeGate {
    stage: Stage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterFailure {
    RequestKeyframe,
    GiveUp,
}

impl KeyframeGate {
    pub const fn new() -> Self {
        Self {
            stage: Stage::AwaitingKeyframe,
        }
    }

    pub fn admit(&mut self, keyframe: bool) -> bool {
        self.stage = match (self.stage, keyframe) {
            (Stage::AwaitingKeyframe, true) => Stage::TryingKeyframe,
            (Stage::AwaitingKeyframe, false) => return false,
            (Stage::TryingKeyframe | Stage::Decoding, _) => Stage::Decoding,
        };
        true
    }

    pub fn failed(&mut self) -> AfterFailure {
        let tried_a_keyframe = self.stage == Stage::TryingKeyframe;
        self.stage = Stage::AwaitingKeyframe;
        if tried_a_keyframe {
            AfterFailure::GiveUp
        } else {
            AfterFailure::RequestKeyframe
        }
    }

    pub fn await_keyframe(&mut self) {
        self.stage = Stage::AwaitingKeyframe;
    }

    pub fn awaits_keyframe(&self) -> bool {
        self.stage == Stage::AwaitingKeyframe
    }
}

impl AfterFailure {
    pub fn tell(self, sink: &dyn PresenterSink, error: CallError) {
        match self {
            Self::RequestKeyframe => sink.request_keyframe(),
            Self::GiveUp => sink.failed(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    const KEY: bool = true;
    const DELTA: bool = false;

    fn admitted(gate: &mut KeyframeGate, frames: &[bool]) -> Vec<bool> {
        frames.iter().map(|&keyframe| gate.admit(keyframe)).collect()
    }

    #[test]
    fn a_fresh_decoder_skips_delta_frames_until_the_first_keyframe() {
        let mut gate = KeyframeGate::default();
        assert!(gate.awaits_keyframe());
        assert_eq!(
            admitted(&mut gate, &[DELTA, DELTA, KEY, DELTA, DELTA]),
            [false, false, true, true, true]
        );
        assert!(!gate.awaits_keyframe());
    }

    #[test]
    fn a_failed_delta_frame_asks_for_a_keyframe_and_skips_until_it_comes() {
        let mut gate = KeyframeGate::default();
        admitted(&mut gate, &[KEY, DELTA]);
        assert_eq!(gate.failed(), AfterFailure::RequestKeyframe);
        assert_eq!(admitted(&mut gate, &[DELTA, DELTA, KEY]), [false, false, true]);
    }

    #[test]
    fn only_a_failure_of_the_keyframe_that_ended_the_wait_gives_up() {
        let cases: [(&[bool], AfterFailure); 5] = [
            (&[KEY], AfterFailure::GiveUp),
            (&[DELTA, KEY], AfterFailure::GiveUp),
            (&[KEY, DELTA], AfterFailure::RequestKeyframe),
            (&[KEY, KEY], AfterFailure::RequestKeyframe),
            (&[KEY, DELTA, KEY], AfterFailure::RequestKeyframe),
        ];
        for (frames, after) in cases {
            let mut gate = KeyframeGate::default();
            admitted(&mut gate, frames);
            assert_eq!(gate.failed(), after, "{frames:?}");
        }
    }

    #[test]
    fn the_keyframe_asked_for_after_a_failure_gives_up_when_it_fails_too() {
        let mut gate = KeyframeGate::default();
        admitted(&mut gate, &[KEY, DELTA]);
        assert_eq!(gate.failed(), AfterFailure::RequestKeyframe);
        gate.admit(KEY);
        assert_eq!(gate.failed(), AfterFailure::GiveUp);
    }

    #[test]
    fn a_decoder_that_lost_its_references_waits_for_the_next_keyframe() {
        let mut gate = KeyframeGate::default();
        admitted(&mut gate, &[KEY, DELTA]);
        gate.await_keyframe();
        assert_eq!(admitted(&mut gate, &[DELTA, KEY, DELTA]), [false, true, true]);
    }

    #[derive(Default)]
    struct Told(Mutex<Vec<Option<CallError>>>);

    impl PresenterSink for Told {
        fn failed(&self, error: CallError) {
            self.0.lock().unwrap().push(Some(error));
        }

        fn request_keyframe(&self) {
            self.0.lock().unwrap().push(None);
        }
    }

    #[test]
    fn the_outcome_reaches_the_sink_as_a_keyframe_request_or_the_failure() {
        let told = Told::default();
        AfterFailure::RequestKeyframe.tell(&told, CallError::Unsupported);
        AfterFailure::GiveUp.tell(&told, CallError::Unsupported);
        assert_eq!(*told.0.lock().unwrap(), [None, Some(CallError::Unsupported)]);
    }
}
