use std::{
    ptr::NonNull,
    sync::mpsc::{self, RecvTimeoutError},
    thread::JoinHandle,
    time::Duration,
};

use block2::RcBlock;
use objc2::{rc::Retained, runtime::ProtocolObject};
use objc2_foundation::{
    NSDistributedNotificationCenter, NSNotification, NSObjectProtocol, NSOperationQueue, NSString,
};
use openremote_media::{SystemSink, SystemState};
use std::sync::Arc;

use crate::{error::AppleError, latest::Latest, system};

const POLL: Duration = Duration::from_secs(2);
const LOCK_NOTIFICATIONS: [&str; 2] = ["com.apple.screenIsLocked", "com.apple.screenIsUnlocked"];

enum Signal {
    Recheck,
    Stop,
}

#[derive(Debug)]
pub(crate) struct SystemWatch {
    signals: mpsc::Sender<Signal>,
    thread: Option<JoinHandle<()>>,
    observers: Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>>,
}

unsafe impl Send for SystemWatch {}

impl SystemWatch {
    pub(crate) fn start(sink: Arc<dyn SystemSink>, read: fn() -> SystemState) -> Result<Self, AppleError> {
        let (signals, received) = mpsc::channel();
        let thread = system::spawn_interactive("openremote-system", move || run(&*sink, read, &received))
            .map_err(|_| AppleError::Unavailable("system watch thread"))?;
        let observers = LOCK_NOTIFICATIONS
            .iter()
            .map(|name| observe(name, signals.clone()))
            .collect();
        Ok(Self {
            signals,
            thread: Some(thread),
            observers,
        })
    }
}

impl Drop for SystemWatch {
    fn drop(&mut self) {
        let center = NSDistributedNotificationCenter::defaultCenter();
        for observer in self.observers.drain(..) {
            unsafe { center.removeObserver(observer.as_ref()) };
        }
        let _ = self.signals.send(Signal::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn observe(name: &str, signals: mpsc::Sender<Signal>) -> Retained<ProtocolObject<dyn NSObjectProtocol>> {
    let block = RcBlock::new(move |_: NonNull<NSNotification>| {
        let _ = signals.send(Signal::Recheck);
    });
    let queue = NSOperationQueue::new();
    unsafe {
        NSDistributedNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(&NSString::from_str(name)),
            None,
            Some(&queue),
            &block,
        )
    }
}

fn run(sink: &dyn SystemSink, read: fn() -> SystemState, signals: &mpsc::Receiver<Signal>) {
    let mut latest = Latest::default();
    loop {
        if let Some(state) = latest.fresh(read()) {
            sink.changed(state);
        }
        match signals.recv_timeout(POLL) {
            Ok(Signal::Recheck) | Err(RecvTimeoutError::Timeout) => {}
            Ok(Signal::Stop) | Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}
