use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use openremote_media::{AudioOutput, AudioOutputFactory};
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
    packets: Sender<AudioPacket>,
}

impl AudioThread {
    pub(crate) fn spawn(factory: Arc<dyn AudioOutputFactory>) -> Result<Self, ViewerError> {
        let (packets, received) = mpsc::channel();
        thread::Builder::new()
            .name("openremote-audio".into())
            .spawn(move || run(&received, factory.as_ref()))?;
        Ok(Self { packets })
    }

    pub(crate) fn play(&self, packet: AudioPacket) {
        let _ = self.packets.send(packet);
    }
}

fn run(packets: &Receiver<AudioPacket>, factory: &dyn AudioOutputFactory) {
    let (Ok(mut decoder), Ok(mut output)) = (OpusDecoder::new(SAMPLE_RATE, CHANNELS), factory.open()) else {
        return;
    };
    let mut order = AudioOrder::default();
    let mut pcm = vec![0.0; MAX_SAMPLES * CHANNELS];
    while let Ok(packet) = packets.recv() {
        let Some(missing) = order.accept(packet.audio_seq) else {
            continue;
        };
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
