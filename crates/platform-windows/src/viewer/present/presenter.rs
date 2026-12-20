use std::{
    sync::{
        Arc, Mutex,
        mpsc::{self, RecvTimeoutError, Sender},
    },
    thread::JoinHandle,
    time::Duration,
};

use openremote_media::{
    Bytes, CallError, EncodedFrame, PresentStats, Presenter, Rect, RefineTile, Size, StreamParams,
};

use crate::{
    error::WindowsError,
    viewer::present::{
        screen::{self, Job, Parts, locked},
        signals,
        stats::Meter,
    },
    win::{
        handle::OwnedHandle,
        thread::{MediaTask, join_current_thread, spawn_media},
    },
};

const CONFIGURE_WAIT: Duration = Duration::from_secs(5);
const THUMBNAIL_WAIT: Duration = Duration::from_secs(1);

#[derive(Debug)]
pub(crate) struct D3d12Presenter {
    jobs: Option<Sender<Job>>,
    wake: Arc<OwnedHandle>,
    meter: Arc<Mutex<Meter>>,
    thread: Option<JoinHandle<()>>,
}

impl D3d12Presenter {
    pub(crate) fn start(parts: Parts) -> Result<Self, WindowsError> {
        let wake = Arc::new(signals::event()?);
        let meter = Arc::clone(&parts.meter);
        let (jobs, inbox) = mpsc::channel();
        let thread_wake = Arc::clone(&wake);
        let thread = spawn_media("openremote-present", MediaTask::Playback, move || {
            screen::run(parts, &inbox, &thread_wake);
        })?;
        Ok(Self {
            jobs: Some(jobs),
            wake,
            meter,
            thread: Some(thread),
        })
    }

    fn send(&self, job: Job) {
        if self.jobs.as_ref().is_some_and(|jobs| jobs.send(job).is_ok()) {
            signals::raise(&self.wake);
        }
    }
}

impl Presenter for D3d12Presenter {
    fn configure(&mut self, params: &StreamParams) -> Result<(), CallError> {
        let (reply, answer) = mpsc::channel();
        self.send(Job::Configure(*params, reply));
        match answer.recv_timeout(CONFIGURE_WAIT) {
            Ok(configured) => configured.map_err(CallError::from),
            Err(RecvTimeoutError::Timeout) => Err(CallError::TimedOut),
            Err(RecvTimeoutError::Disconnected) => {
                Err(WindowsError::Unavailable("the present thread").into())
            }
        }
    }

    fn submit(&mut self, frame: EncodedFrame) {
        join_current_thread(MediaTask::Playback);
        self.send(Job::Frame(frame));
    }

    fn refine(&mut self, tile: RefineTile) {
        self.send(Job::Refine(tile));
    }

    fn invalidate(&mut self, rects: &[Rect]) {
        self.send(Job::Invalidate(rects.to_vec()));
    }

    fn resize(&mut self, size: Size, scale_milli: u32) {
        self.send(Job::Resize(size, scale_milli));
    }

    fn thumbnail(&mut self, max_edge: u32) -> Option<Bytes> {
        if max_edge == 0 {
            return None;
        }
        let (reply, answer) = mpsc::channel();
        self.send(Job::Thumbnail(max_edge, reply));
        answer
            .recv_timeout(THUMBNAIL_WAIT)
            .ok()
            .flatten()
            .map(Bytes::from)
    }

    fn take_stats(&mut self) -> PresentStats {
        locked(&self.meter).take()
    }
}

impl Drop for D3d12Presenter {
    fn drop(&mut self) {
        self.jobs = None;
        signals::raise(&self.wake);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
