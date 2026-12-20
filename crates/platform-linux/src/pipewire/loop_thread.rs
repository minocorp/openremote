use std::{
    sync::mpsc,
    thread::{self, JoinHandle},
};

use ::pipewire as pw;
use pw::{channel, main_loop::MainLoopRc};

use crate::{error::LinuxError, rtkit};

pub(super) struct LoopThread {
    quit: channel::Sender<()>,
    thread: Option<JoinHandle<()>>,
}

impl LoopThread {
    pub(super) fn spawn<Running: 'static>(
        name: &'static str,
        build: impl FnOnce(&MainLoopRc) -> Result<Running, LinuxError> + Send + 'static,
    ) -> Result<Self, LinuxError> {
        let (quit, quit_receiver) = channel::channel::<()>();
        let (ready_sender, ready) = mpsc::sync_channel(1);
        let thread = thread::Builder::new()
            .name(name.into())
            .spawn(move || run(quit_receiver, build, &ready_sender))?;
        ready
            .recv()
            .map_err(|_| LinuxError::failed(name, "the media thread ended before it was ready"))??;
        Ok(Self {
            quit,
            thread: Some(thread),
        })
    }
}

impl Drop for LoopThread {
    fn drop(&mut self) {
        let _ = self.quit.send(());
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::warn!("a pipewire media thread panicked");
        }
    }
}

fn run<Running>(
    quit: channel::Receiver<()>,
    build: impl FnOnce(&MainLoopRc) -> Result<Running, LinuxError>,
    ready: &mpsc::SyncSender<Result<(), LinuxError>>,
) {
    rtkit::raise_current_thread();
    pw::init();
    let main_loop = match MainLoopRc::new(None) {
        Ok(main_loop) => main_loop,
        Err(error) => {
            let _ = ready.send(Err(LinuxError::failed("pipewire main loop", error)));
            return;
        }
    };
    let stopper = main_loop.clone();
    let _quit = quit.attach(main_loop.loop_(), move |()| stopper.quit());
    match build(&main_loop) {
        Ok(running) => {
            let _ = ready.send(Ok(()));
            main_loop.run();
            drop(running);
        }
        Err(error) => {
            let _ = ready.send(Err(error));
        }
    }
}
