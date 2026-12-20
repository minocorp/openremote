use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use openremote_media::{AudioOutput, AudioOutputFactory, Clock, HandoffDone};
use openremote_proto::datagram::AudioPacket;
use rusty_opus::OpusDecoder;

use crate::audio::AudioOrder;
use crate::error::ViewerError;

const SAMPLE_RATE: i32 = 48_000;
const CHANNELS: usize = 2;
const PACKET_SAMPLES: usize = 480;
const MAX_SAMPLES: usize = 5_760;

#[derive(Debug, Clone)]
pub(crate) struct AudioThread {
    packets: Sender<(AudioPacket, HandoffDone)>,
    clock: Clock,
}

impl AudioThread {
    pub(crate) fn spawn(factory: Arc<dyn AudioOutputFactory>, clock: Clock) -> Result<Self, ViewerError> {
        let (packets, received) = mpsc::channel();
        thread::Builder::new()
            .name("openremote-audio".into())
            .spawn(move || run(&received, factory.as_ref()))?;
        Ok(Self { packets, clock })
    }

    pub(crate) fn play(&self, packet: AudioPacket) {
        let (handoff, done) = self.clock.hand_off();
        let _ = self.packets.send((packet, done));
        handoff.wait();
    }
}

fn run(packets: &Receiver<(AudioPacket, HandoffDone)>, factory: &dyn AudioOutputFactory) {
    let (Ok(mut decoder), Ok(mut output)) = (OpusDecoder::new(SAMPLE_RATE, CHANNELS), factory.open()) else {
        return;
    };
    let mut order = AudioOrder::default();
    let mut pcm = vec![0.0; MAX_SAMPLES * CHANNELS];
    while let Ok((packet, done)) = packets.recv() {
        if let Some(missing) = order.accept(packet.audio_seq) {
            for _ in 0..missing {
                play(&mut decoder, output.as_mut(), &[], PACKET_SAMPLES, &mut pcm);
            }
            play(
                &mut decoder,
                output.as_mut(),
                &packet.payload,
                MAX_SAMPLES,
                &mut pcm,
            );
        }
        done.finish();
    }
}

fn play(
    decoder: &mut OpusDecoder,
    output: &mut dyn AudioOutput,
    packet: &[u8],
    samples: usize,
    pcm: &mut [f32],
) {
    if let Ok(decoded) = decoder.decode(packet, samples, pcm)
        && let Some(interleaved) = pcm.get(..decoded * CHANNELS)
    {
        output.play(interleaved);
    }
}
