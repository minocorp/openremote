use std::{
    io,
    sync::mpsc::{self, Receiver, Sender},
    thread::JoinHandle,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Control {
    Fps(u32),
    Stop,
}

#[derive(Debug)]
pub(crate) struct Worker {
    control: Sender<Control>,
    join: Option<JoinHandle<()>>,
}

impl Worker {
    pub(crate) fn spawn(
        name: &str,
        body: impl FnOnce(Receiver<Control>) + Send + 'static,
    ) -> io::Result<Self> {
        let (control, inbox) = mpsc::channel();
        let join = std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || body(inbox))?;
        Ok(Self {
            control,
            join: Some(join),
        })
    }

    pub(crate) fn send(&self, control: Control) {
        let _ = self.control.send(control);
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.send(Control::Stop);
        if let Some(join) = self.join.take()
            && join.join().is_err()
        {
            tracing::warn!("a system mode worker panicked");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    #[test]
    fn a_worker_receives_controls_and_is_stopped_and_joined_on_drop() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let record = Arc::clone(&seen);
        let worker = Worker::spawn("test-worker", move |inbox| {
            while let Ok(control) = inbox.recv() {
                record.lock().unwrap().push(control);
                if control == Control::Stop {
                    break;
                }
            }
        })
        .unwrap();
        worker.send(Control::Fps(30));
        drop(worker);
        assert_eq!(*seen.lock().unwrap(), vec![Control::Fps(30), Control::Stop]);
    }
}
