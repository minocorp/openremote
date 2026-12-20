use arbitrary::{Arbitrary, Unstructured};
use bytes::Bytes;
use openremote_proto::StateMachine;
use openremote_proto::datagram::{
    FragmentHeader, FrameFlags, FrameTiming, HostDatagram, HostPayload, ParityFragment, VideoFragment,
};
use openremote_transport::{ReceivedFrame, Receiver, ReceiverAction, ReceiverEvent};

const INITIAL_SRTT_US: u64 = 20_000;
const WAIT_STEP_US: u64 = 10;

#[derive(Debug, Arbitrary)]
enum Step {
    Video(Fragment),
    Parity(Fragment),
    Raw(Vec<u8>),
    StreamStarted(u8),
    Rtt(u16),
    Wait(u16),
}

#[derive(Debug, Arbitrary)]
struct Fragment {
    tseq: u16,
    flags: u8,
    epoch: u8,
    frame: u8,
    frag: u8,
    count: u8,
    payload: Vec<u8>,
}

impl Fragment {
    fn header(&self) -> FragmentHeader {
        FragmentHeader {
            flags: FrameFlags::from_bits(self.flags),
            epoch: u16::from(self.epoch),
            frame: u32::from(self.frame),
            frag: u16::from(self.frag),
            count: u16::from(self.count),
        }
    }

    fn video(self) -> HostDatagram {
        let header = self.header();
        let timing = (header.frag == 0).then_some(FrameTiming::default());
        HostDatagram {
            tseq: u32::from(self.tseq),
            payload: HostPayload::Video(VideoFragment {
                header,
                timing,
                payload: Bytes::from(self.payload),
            }),
        }
    }

    fn parity(self) -> HostDatagram {
        HostDatagram {
            tseq: u32::from(self.tseq),
            payload: HostPayload::Parity(ParityFragment {
                header: self.header(),
                payload: Bytes::from(self.payload),
            }),
        }
    }
}

#[derive(Debug, Default)]
struct Viewer {
    started: Option<u16>,
    last: Option<u32>,
}

impl Viewer {
    fn start(&mut self, epoch: u16) {
        if self.started != Some(epoch) {
            self.started = Some(epoch);
            self.last = None;
        }
    }

    fn present(&mut self, frame: &ReceivedFrame) {
        assert_eq!(Some(frame.epoch), self.started, "a frame of another epoch");
        match self.last {
            Some(last) => assert!(frame.frame > last, "frame {} after {last}", frame.frame),
            None => assert!(
                frame.flags.is_entry_point(),
                "a stream began without an entry point"
            ),
        }
        self.last = Some(frame.frame);
    }
}

fn event(step: Step, now_us: &mut u64, viewer: &mut Viewer) -> Option<ReceiverEvent> {
    match step {
        Step::Video(fragment) => Some(ReceiverEvent::Datagram(fragment.video())),
        Step::Parity(fragment) => Some(ReceiverEvent::Datagram(fragment.parity())),
        Step::Raw(bytes) => HostDatagram::parse(Bytes::from(bytes))
            .ok()
            .map(ReceiverEvent::Datagram),
        Step::StreamStarted(epoch) => {
            viewer.start(u16::from(epoch));
            Some(ReceiverEvent::StreamStarted {
                epoch: u16::from(epoch),
            })
        }
        Step::Rtt(srtt_us) => Some(ReceiverEvent::Rtt {
            srtt_us: u64::from(srtt_us) * WAIT_STEP_US,
        }),
        Step::Wait(wait) => {
            *now_us += u64::from(wait) * WAIT_STEP_US;
            Some(ReceiverEvent::Tick)
        }
    }
}

pub(crate) fn run(data: &[u8]) {
    let Ok(steps) = Vec::<Step>::arbitrary_take_rest(Unstructured::new(data)) else {
        return;
    };
    let mut receiver = Receiver::new(INITIAL_SRTT_US);
    let mut viewer = Viewer::default();
    let mut now_us = 0;
    let mut out = Vec::new();
    for step in steps {
        let Some(event) = event(step, &mut now_us, &mut viewer) else {
            continue;
        };
        receiver.handle(now_us, event, &mut out);
        for action in out.drain(..) {
            if let ReceiverAction::Frame(frame) = action {
                viewer.present(&frame);
            }
        }
    }
}
