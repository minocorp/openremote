use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use openremote_media::{CallError, Clock, HandoffDone, Presenter, PresenterFactory, PresenterSink, Surface};
use tokio::sync::mpsc::UnboundedSender;

use super::link::Internal;
use crate::error::ViewerError;
use crate::session::SessionEvent;
use crate::stream::{PresentCommand, PresentReport};

const THUMBNAIL_EDGE: u32 = 2000;
const NOBODY: u64 = 0;

enum MediaInput {
    Attach(Box<dyn Presenter>),
    Detach,
    Command(PresentCommand),
}

#[derive(Debug, Clone)]
pub(crate) struct MediaThread {
    inputs: Sender<(MediaInput, HandoffDone)>,
    depth: Arc<AtomicU32>,
    internal: UnboundedSender<Internal>,
    attachments: Arc<AtomicU64>,
    speaking: Arc<AtomicU64>,
    clock: Clock,
}

impl MediaThread {
    pub(crate) fn spawn(internal: UnboundedSender<Internal>, clock: Clock) -> Result<Self, ViewerError> {
        let (inputs, received) = mpsc::channel();
        let depth = Arc::new(AtomicU32::new(0));
        let counter = Arc::clone(&depth);
        let events = internal.clone();
        thread::Builder::new()
            .name("openremote-present".into())
            .spawn(move || run(&received, &counter, &events))?;
        Ok(Self {
            inputs,
            depth,
            internal,
            attachments: Arc::new(AtomicU64::new(NOBODY)),
            speaking: Arc::new(AtomicU64::new(NOBODY)),
            clock,
        })
    }

    fn hand(&self, input: MediaInput) {
        let (handoff, done) = self.clock.hand_off();
        let _ = self.inputs.send((input, done));
        handoff.wait();
    }

    pub(crate) fn attach(&self, factory: &dyn PresenterFactory, surface: Surface) -> Result<(), CallError> {
        let attachment = self.attachments.fetch_add(1, Ordering::Relaxed) + 1;
        let previous = self.speaking.swap(attachment, Ordering::Relaxed);
        let feedback = Feedback {
            attachment,
            speaking: Arc::clone(&self.speaking),
            internal: self.internal.clone(),
        };
        let presenter = factory
            .create(surface, Box::new(feedback))
            .inspect_err(|_| self.speaking.store(previous, Ordering::Relaxed))?;
        self.hand(MediaInput::Attach(presenter));
        Ok(())
    }

    pub(crate) fn detach(&self) {
        self.speaking.store(NOBODY, Ordering::Relaxed);
        self.hand(MediaInput::Detach);
    }

    pub(crate) fn present(&self, command: PresentCommand) {
        self.depth.fetch_add(1, Ordering::Relaxed);
        self.hand(MediaInput::Command(command));
    }
}

struct Feedback {
    attachment: u64,
    speaking: Arc<AtomicU64>,
    internal: UnboundedSender<Internal>,
}

impl Feedback {
    fn tell(&self, event: SessionEvent) {
        if self.speaking.load(Ordering::Relaxed) == self.attachment {
            let _ = self.internal.send(Internal::event(event));
        }
    }
}

impl PresenterSink for Feedback {
    fn failed(&self, error: CallError) {
        self.tell(SessionEvent::PresentFailed(error));
    }

    fn request_keyframe(&self) {
        self.tell(SessionEvent::KeyframeWanted);
    }
}

fn run(
    inputs: &Receiver<(MediaInput, HandoffDone)>,
    depth: &AtomicU32,
    internal: &UnboundedSender<Internal>,
) {
    let mut presenter: Option<Box<dyn Presenter>> = None;
    let mut backlog_max = 0;
    while let Ok((input, done)) = inputs.recv() {
        let event = match input {
            MediaInput::Attach(next) => {
                presenter = Some(next);
                None
            }
            MediaInput::Detach => presenter
                .take()
                .and_then(|mut detached| detached.thumbnail(THUMBNAIL_EDGE))
                .map(SessionEvent::Thumbnail),
            MediaInput::Command(command) => {
                backlog_max = backlog_max.max(depth.fetch_sub(1, Ordering::Relaxed));
                presenter
                    .as_deref_mut()
                    .and_then(|presenter| apply(presenter, command, &mut backlog_max))
            }
        };
        if let Some(event) = event {
            let _ = internal.send(Internal::event(event));
        }
        done.finish();
    }
}

fn apply(
    presenter: &mut dyn Presenter,
    command: PresentCommand,
    backlog_max: &mut u32,
) -> Option<SessionEvent> {
    match command {
        PresentCommand::Configure(params) => presenter
            .configure(&params)
            .err()
            .map(SessionEvent::PresentFailed),
        PresentCommand::Frame(frame) => {
            presenter.submit(frame);
            None
        }
        PresentCommand::Refine(tile) => {
            presenter.refine(tile);
            None
        }
        PresentCommand::Invalidate(rects) => {
            presenter.invalidate(&rects);
            None
        }
        PresentCommand::Resize { size, scale_milli } => {
            presenter.resize(size, scale_milli);
            None
        }
        PresentCommand::Report => Some(SessionEvent::Presented(PresentReport {
            stats: presenter.take_stats(),
            backlog_max: std::mem::take(backlog_max),
        })),
        PresentCommand::Thumbnail => presenter.thumbnail(THUMBNAIL_EDGE).map(SessionEvent::Thumbnail),
    }
}

#[cfg(test)]
mod tests {
    use openremote_media::Size;
    use openremote_testkit::FakePresenterFactory;
    use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

    use super::*;

    const SURFACE: Surface = Surface {
        handle: 7,
        size: Size::new(800, 600),
        scale_milli: 2_000,
    };

    fn heard(inbox: &mut UnboundedReceiver<Internal>) -> Vec<SessionEvent> {
        std::iter::from_fn(|| inbox.try_recv().ok())
            .filter_map(|item| match item {
                Internal::Event(event) => Some(*event),
                _ => None,
            })
            .collect()
    }

    fn media() -> (MediaThread, UnboundedReceiver<Internal>) {
        let (internal, inbox) = unbounded_channel();
        (MediaThread::spawn(internal, Clock::new(|| 0)).unwrap(), inbox)
    }

    #[test]
    fn the_attached_presenter_reaches_the_session_through_its_sink() {
        let (media, mut inbox) = media();
        let factory = FakePresenterFactory::default();
        media.attach(&factory, SURFACE).unwrap();
        let presenter = &factory.presenters()[0];
        presenter.request_keyframe();
        presenter.fail(CallError::Unsupported);
        assert_eq!(
            heard(&mut inbox),
            [
                SessionEvent::KeyframeWanted,
                SessionEvent::PresentFailed(CallError::Unsupported)
            ]
        );
    }

    #[test]
    fn a_replaced_or_detached_presenter_is_no_longer_heard() {
        let (media, mut inbox) = media();
        let factory = FakePresenterFactory::default();
        media.attach(&factory, SURFACE).unwrap();
        media.attach(&factory, SURFACE).unwrap();
        let [first, second] = factory.presenters().try_into().unwrap();
        first.fail(CallError::TimedOut);
        second.request_keyframe();
        assert_eq!(heard(&mut inbox), [SessionEvent::KeyframeWanted]);
        media.detach();
        second.fail(CallError::TimedOut);
        assert_eq!(heard(&mut inbox), []);
    }

    #[test]
    fn a_surface_that_cannot_be_attached_leaves_the_attached_presenter_heard() {
        let (media, mut inbox) = media();
        let factory = FakePresenterFactory::default();
        media.attach(&factory, SURFACE).unwrap();
        factory.set_create_error(Some(CallError::Unsupported));
        assert_eq!(media.attach(&factory, SURFACE), Err(CallError::Unsupported));
        factory.presenters()[0].request_keyframe();
        assert_eq!(heard(&mut inbox), [SessionEvent::KeyframeWanted]);
    }
}
