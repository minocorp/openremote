use std::{
    os::{fd::OwnedFd, unix::net::UnixStream},
    process::{Child, Command, Stdio},
    sync::{Arc, mpsc},
    thread,
    time::Duration,
};

use openremote_media::{AudioBackend, AudioOutputFactory, AudioSink, Rect, Size};

use super::{PipeWireAudio, PipeWireAudioOutputFactory, start_video};
use crate::{
    capture::{CaptureEvent, CaptureEvents},
    frame::{Pixels, XRGB8888},
    pcm::FRAME_SAMPLES,
};

const WAIT: Duration = Duration::from_secs(10);
const SOURCE_NAME: &str = "openremote-test-video";

struct KillOnDrop(Child);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn daemon_connection() -> OwnedFd {
    let runtime = std::env::var("XDG_RUNTIME_DIR").unwrap();
    let remote = std::env::var("PIPEWIRE_REMOTE").unwrap_or_else(|_| "pipewire-0".into());
    UnixStream::connect(format!("{runtime}/{remote}")).unwrap().into()
}

fn node_id_named(name: &str) -> Option<u32> {
    let dump = Command::new("pw-dump").output().ok()?;
    let objects: serde_json::Value = serde_json::from_slice(&dump.stdout).ok()?;
    objects.as_array()?.iter().find_map(|object| {
        let props = &object["info"]["props"];
        (props["node.name"] == name).then(|| u32::try_from(object["id"].as_u64()?).ok())?
    })
}

fn wait_for_node(name: &str) -> u32 {
    for _ in 0..100 {
        if let Some(id) = node_id_named(name) {
            return id;
        }
        thread::sleep(Duration::from_millis(100));
    }
    panic!("the node {name} never appeared");
}

struct Collect(mpsc::Sender<(u64, Vec<f32>)>);

impl AudioSink for Collect {
    fn pcm(&self, capture_us: u64, samples: &[f32]) {
        let _ = self.0.send((capture_us, samples.to_vec()));
    }
}

#[test]
#[ignore = "needs a running PipeWire daemon and gst-launch-1.0 with the gstreamer pipewire plugin"]
fn a_pipewire_video_source_is_captured_as_memory_frames_of_the_whole_screen() {
    let source = Command::new("gst-launch-1.0")
        .args([
            "-q",
            "videotestsrc",
            "is-live=true",
            "!",
            "video/x-raw,format=BGRx,width=320,height=240,framerate=30/1",
            "!",
            "pipewiresink",
            "mode=provide",
            &format!("stream-properties=props,node.name={SOURCE_NAME}"),
        ])
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let _source = KillOnDrop(source);
    let node = wait_for_node(SOURCE_NAME);
    let (sender, received) = mpsc::channel();
    let events: CaptureEvents = Arc::new(move |event| {
        let _ = sender.send(event);
    });
    let mut capture = start_video(daemon_connection(), node, 30, events).unwrap();
    let mut frames = 0;
    while frames < 5 {
        match received.recv_timeout(WAIT).unwrap() {
            CaptureEvent::Frame(frame) => {
                let Pixels::Memory(memory) = frame.pixels.as_ref() else {
                    panic!("a software source delivers memory frames");
                };
                assert_eq!(memory.size, Size::new(320, 240));
                assert_eq!(memory.fourcc, XRGB8888);
                assert_eq!(frame.dirty, vec![Rect::new(0, 0, 320, 240)]);
                frames += 1;
            }
            CaptureEvent::Stopped => panic!("the capture stopped"),
            CaptureEvent::CursorShape(_) | CaptureEvent::CursorMoved { .. } => {}
        }
    }
    capture.set_fps(5);
    drop(capture);
}

#[test]
#[ignore = "needs a running PipeWire daemon with wireplumber and a null sink as the default sink"]
fn a_tone_played_to_the_default_sink_is_captured_in_ten_millisecond_frames() {
    let (sender, received) = mpsc::channel();
    let mut capture = PipeWireAudio::new();
    capture.start(Box::new(Collect(sender))).unwrap();
    let mut output = PipeWireAudioOutputFactory::new().open().unwrap();
    let tone: Vec<f32> = (0..FRAME_SAMPLES / 2)
        .flat_map(|frame| {
            let sample =
                (f32::from(u16::try_from(frame).unwrap()) * 440.0 * std::f32::consts::TAU / 48_000.0).sin()
                    * 0.5;
            [sample, sample]
        })
        .collect();
    let feeder_stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let feeding = Arc::clone(&feeder_stop);
    let feeder = thread::spawn(move || {
        while !feeding.load(std::sync::atomic::Ordering::Relaxed) {
            output.play(&tone);
            thread::sleep(Duration::from_millis(10));
        }
    });
    let mut loud_frames = 0;
    while loud_frames < 20 {
        let (_, samples) = received.recv_timeout(WAIT).unwrap();
        assert_eq!(samples.len(), FRAME_SAMPLES);
        if samples.iter().any(|sample| sample.abs() > 0.1) {
            loud_frames += 1;
        }
    }
    feeder_stop.store(true, std::sync::atomic::Ordering::Relaxed);
    feeder.join().unwrap();
    capture.stop();
}

#[test]
#[ignore = "needs a running PipeWire daemon"]
fn opening_the_audio_output_twice_gives_two_independent_streams() {
    let factory = PipeWireAudioOutputFactory::new();
    let mut first = factory.open().unwrap();
    let mut second = factory.open().unwrap();
    first.play(&[0.0; FRAME_SAMPLES]);
    second.play(&[0.0; FRAME_SAMPLES]);
}
