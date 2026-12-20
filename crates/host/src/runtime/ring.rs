use std::collections::VecDeque;
use std::fmt::Write as _;

use openremote_proto::datagram::ViewerDatagram;
use openremote_proto::wire::{ClientMessage, client_message, input_event};
use parking_lot::Mutex;

use crate::input::InputSignal;
use crate::machine::HostSignal;
use crate::media::MediaSignal;
use crate::redacted::Redacted;

const CAPACITY: usize = 512;

pub(crate) trait Summary {
    fn summary(&self) -> Option<String>;
}

#[derive(Debug, Default)]
pub(crate) struct Ring {
    entries: VecDeque<String>,
}

impl Ring {
    pub(crate) fn push(&mut self, now_us: u64, event: &impl Summary) {
        let Some(summary) = event.summary() else {
            return;
        };
        if self.entries.len() == CAPACITY {
            self.entries.pop_front();
        }
        self.entries.push_back(format!("{now_us} {summary}"));
    }
}

#[derive(Debug, Default)]
pub(crate) struct Rings {
    pub(crate) host: Mutex<Ring>,
    pub(crate) media: Mutex<Ring>,
    pub(crate) input: Mutex<Ring>,
}

impl Rings {
    pub(crate) fn text(&self) -> String {
        let mut text = String::new();
        for (name, ring) in [
            ("host", &self.host),
            ("media", &self.media),
            ("input", &self.input),
        ] {
            let _ = writeln!(text, "[{name} events]");
            for entry in &ring.lock().entries {
                let _ = writeln!(text, "{entry}");
            }
        }
        text
    }
}

fn client(message: &ClientMessage) -> String {
    let name = match &message.msg {
        Some(client_message::Msg::Hello(hello)) => return format!("hello purpose {}", hello.purpose),
        Some(client_message::Msg::Start(start)) => return format!("start take_over {}", start.take_over),
        Some(client_message::Msg::Configure(configure)) => return format!("configure {configure:?}"),
        Some(client_message::Msg::KeyframeRequest(request)) => return format!("{request:?}"),
        Some(client_message::Msg::ViewerReport(report)) => return format!("{report:?}"),
        Some(client_message::Msg::ClipboardOffer(offer)) => {
            return format!("clipboard offer {:?}", offer.formats);
        }
        Some(client_message::Msg::FileOffer(offer)) => {
            let count = offer.files.as_ref().map_or(0, |files| files.entries.len());
            return format!("file offer of {count} entries");
        }
        Some(client_message::Msg::DirectoryRequest(_)) => "directory request",
        Some(client_message::Msg::Goodbye(_)) => "goodbye",
        None => "empty",
    };
    name.to_owned()
}

impl Summary for HostSignal {
    fn summary(&self) -> Option<String> {
        Some(match self {
            Self::Tick => return None,
            Self::Client { conn, message } => format!("conn {} {}", conn.0, client(message)),
            Self::WhoIs { conn, peer } => format!("whois conn {} known {}", conn.0, peer.is_some()),
            Self::TailnetUp(node) => format!("tailnet up with {} addresses", node.addresses.len()),
            Self::Accepted { conn, .. } => format!("accepted conn {}", conn.0),
            Self::Displays(displays) => format!("{} displays", displays.len()),
            Self::DirectoryFetched { conn, directory } => {
                format!(
                    "directory for conn {} with {} entries",
                    conn.0,
                    directory.entries.len()
                )
            }
            Self::StreamStarted { epoch, result } => {
                format!("stream {epoch} started {:?}", result.as_ref().err())
            }
            Self::DownloadsListed { transfer_id, names } => {
                format!(
                    "downloads listed for transfer {transfer_id} with {} names",
                    names.len()
                )
            }
            other => format!("{other:?}"),
        })
    }
}

impl Summary for MediaSignal {
    fn summary(&self) -> Option<String> {
        Some(match self {
            Self::Tick(_) => return None,
            Self::Frame(frame) => format!(
                "frame {}/{} key {} {} bytes",
                frame.epoch,
                frame.frame,
                frame.keyframe,
                frame.data.len()
            ),
            Self::Audio { payload, .. } => format!("audio {}", Redacted(payload)),
            Self::Tiles { epoch, frame, tiles } => format!("{} tiles for {epoch}/{frame}", tiles.len()),
            Self::Dirty { epoch, frame, rects } => format!("{} dirty rects in {epoch}/{frame}", rects.len()),
            Self::CursorShape(shape) => format!("cursor shape {}", shape.id),
            Self::CursorPosition(_) => "cursor position".to_owned(),
            Self::Datagram(ViewerDatagram::Feedback(_)) => "feedback".to_owned(),
            Self::Datagram(ViewerDatagram::Nack(nack)) => format!("nack {}/{}", nack.epoch, nack.frame),
            Self::Datagram(other) => format!("{other:?}"),
            other => format!("{other:?}"),
        })
    }
}

impl Summary for InputSignal {
    fn summary(&self) -> Option<String> {
        Some(match self {
            Self::Tick => return None,
            Self::Event(event) => {
                let kind = match &event.event {
                    Some(input_event::Event::Key(_)) => "key <redacted>".to_owned(),
                    Some(input_event::Event::Text(text)) => format!("text {}", Redacted(text.utf8.as_str())),
                    Some(input_event::Event::Button(_)) => "button".to_owned(),
                    Some(input_event::Event::Scroll(_)) => "scroll".to_owned(),
                    Some(input_event::Event::ReleaseAll(_)) => "release all".to_owned(),
                    Some(input_event::Event::SecureAttention(_)) => "secure attention".to_owned(),
                    None => "empty".to_owned(),
                };
                format!("seq {} {kind}", event.seq)
            }
            Self::Pointer(pointer) => format!("pointer seq {}", pointer.seq),
            Self::Typed(result) => format!("typed {:?}", result.as_ref().err()),
            Self::Pasted(result) => format!("pasted {}", result.is_ok()),
            Self::Detach => "detach".to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use openremote_media::CallError;
    use openremote_proto::wire::{InputEvent, Key, Text};

    use super::*;

    #[test]
    fn typed_text_and_key_usages_never_reach_the_ring() {
        let mut ring = Ring::default();
        ring.push(
            1,
            &InputSignal::Event(InputEvent {
                seq: 4,
                event: Some(input_event::Event::Text(Text {
                    utf8: "hunter2".to_owned(),
                })),
            }),
        );
        ring.push(
            2,
            &InputSignal::Event(InputEvent {
                seq: 5,
                event: Some(input_event::Event::Key(Key {
                    usage: 0x0007_0004,
                    down: true,
                    held_modifiers: 0,
                })),
            }),
        );
        ring.push(3, &InputSignal::Typed(Err(CallError::Unsupported)));
        let text: Vec<&String> = ring.entries.iter().collect();
        assert_eq!(
            text,
            [
                "1 seq 4 text <7 bytes>",
                "2 seq 5 key <redacted>",
                "3 typed Some(Unsupported)"
            ]
        );
    }

    #[test]
    fn names_found_in_the_downloads_folder_never_reach_the_ring() {
        let mut ring = Ring::default();
        ring.push(
            4,
            &HostSignal::DownloadsListed {
                transfer_id: 7,
                names: vec!["tax return.pdf".to_owned(), "diary.txt".to_owned()],
            },
        );
        assert_eq!(
            ring.entries.iter().collect::<Vec<_>>(),
            ["4 downloads listed for transfer 7 with 2 names"]
        );
    }

    #[test]
    fn ticks_are_not_recorded_and_old_entries_fall_out() {
        let mut ring = Ring::default();
        ring.push(0, &HostSignal::Tick);
        assert!(ring.entries.is_empty());
        for now_us in 0..=u64::try_from(CAPACITY).unwrap() {
            ring.push(now_us, &HostSignal::NetmapChanged);
        }
        assert_eq!(ring.entries.len(), CAPACITY);
        assert_eq!(ring.entries.front().map(String::as_str), Some("1 NetmapChanged"));
    }
}
