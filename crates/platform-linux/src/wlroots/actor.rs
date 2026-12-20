use std::os::fd::OwnedFd;
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

use openremote_media::CallError;
use rustix::event::{EventfdFlags, PollFd, PollFlags, eventfd, poll};
use rustix::io::Errno;
use wayland_client::backend::{ReadEventsGuard, WaylandError};
use wayland_client::{Connection, EventQueue, QueueHandle};

use crate::error::LinuxError;

const REPLY_TIMEOUT: Duration = Duration::from_secs(10);

type Job<S> = Box<dyn FnOnce(&mut S, &QueueHandle<S>) + Send>;

#[derive(Debug)]
pub(crate) struct Reply<R>(mpsc::Sender<R>);

impl<R> Reply<R> {
    pub(crate) fn send(self, value: R) {
        let _ = self.0.send(value);
    }
}

#[derive(Debug)]
pub(crate) struct Actor<S> {
    jobs: Option<mpsc::Sender<Job<S>>>,
    wake: Arc<OwnedFd>,
    thread: Option<JoinHandle<()>>,
}

impl<S: 'static> Actor<S> {
    pub(crate) fn spawn(
        name: &str,
        connection: Connection,
        setup: impl FnOnce(&Connection) -> Result<(EventQueue<S>, S), LinuxError> + Send + 'static,
    ) -> Result<Self, LinuxError> {
        let wake = Arc::new(
            eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK).map_err(std::io::Error::from)?,
        );
        let (jobs, inbox) = mpsc::channel::<Job<S>>();
        let (ready, started) = mpsc::channel();
        let thread = std::thread::Builder::new().name(name.to_owned()).spawn({
            let wake = Arc::clone(&wake);
            move || match setup(&connection) {
                Ok((queue, state)) => {
                    let _ = ready.send(Ok(()));
                    run(queue, state, &inbox, &wake);
                }
                Err(error) => {
                    let _ = ready.send(Err(error));
                }
            }
        })?;
        let outcome = started.recv().unwrap_or_else(|_| {
            Err(LinuxError::failed(
                "the wayland thread",
                "it stopped while starting",
            ))
        });
        match outcome {
            Ok(()) => Ok(Self {
                jobs: Some(jobs),
                wake,
                thread: Some(thread),
            }),
            Err(error) => {
                let _ = thread.join();
                Err(error)
            }
        }
    }

    pub(crate) fn request<R: Send + 'static>(
        &self,
        job: impl FnOnce(&mut S, &QueueHandle<S>, Reply<R>) + Send + 'static,
    ) -> Result<R, CallError> {
        let (reply, answer) = mpsc::channel();
        let jobs = self.jobs.as_ref().ok_or(CallError::Disconnected)?;
        jobs.send(Box::new(move |state, queue| job(state, queue, Reply(reply))))
            .map_err(|_| CallError::Disconnected)?;
        rustix::io::write(&*self.wake, &1u64.to_ne_bytes()).map_err(|_| CallError::Disconnected)?;
        answer.recv_timeout(REPLY_TIMEOUT).map_err(|error| match error {
            mpsc::RecvTimeoutError::Timeout => CallError::TimedOut,
            mpsc::RecvTimeoutError::Disconnected => CallError::Disconnected,
        })
    }

    pub(crate) fn call<R: Send + 'static>(
        &self,
        job: impl FnOnce(&mut S, &QueueHandle<S>) -> R + Send + 'static,
    ) -> Result<R, CallError> {
        self.request(move |state, queue, reply| reply.send(job(state, queue)))
    }
}

impl<S> Drop for Actor<S> {
    fn drop(&mut self) {
        self.jobs = None;
        let _ = rustix::io::write(&*self.wake, &1u64.to_ne_bytes());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run<S>(mut queue: EventQueue<S>, mut state: S, inbox: &mpsc::Receiver<Job<S>>, wake: &OwnedFd) {
    loop {
        if let Err(error) = queue.dispatch_pending(&mut state) {
            tracing::warn!(%error, "the wayland connection broke");
            return;
        }
        loop {
            match inbox.try_recv() {
                Ok(job) => job(&mut state, &queue.handle()),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return,
            }
        }
        if let Err(error) = queue.flush() {
            tracing::warn!(%error, "flushing to the compositor failed");
            return;
        }
        let Some(guard) = queue.prepare_read() else {
            continue;
        };
        let readiness = {
            let socket = guard.connection_fd();
            let mut fds = [
                PollFd::new(&socket, PollFlags::IN),
                PollFd::new(wake, PollFlags::IN),
            ];
            match poll(&mut fds, None) {
                Ok(_) => Ok((
                    fds[0]
                        .revents()
                        .intersects(PollFlags::IN | PollFlags::ERR | PollFlags::HUP),
                    fds[1].revents().contains(PollFlags::IN),
                )),
                Err(error) => Err(error),
            }
        };
        match readiness {
            Ok((from_compositor, woken)) => {
                if from_compositor {
                    if !read_events(guard) {
                        return;
                    }
                } else {
                    drop(guard);
                }
                if woken {
                    let _ = rustix::io::read(wake, &mut [0u8; 8]);
                }
            }
            Err(Errno::INTR) => drop(guard),
            Err(error) => {
                tracing::warn!(%error, "waiting for the compositor failed");
                return;
            }
        }
    }
}

fn read_events(guard: ReadEventsGuard) -> bool {
    match guard.read() {
        Ok(_) => true,
        Err(WaylandError::Io(error)) if error.kind() == std::io::ErrorKind::WouldBlock => true,
        Err(error) => {
            tracing::warn!(%error, "reading from the compositor failed");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;

    use super::*;

    struct Counter(u32);

    fn counting_actor() -> (Actor<Counter>, UnixStream) {
        let (client, server) = UnixStream::pair().expect("a socket pair opens");
        let connection = Connection::from_socket(client).expect("a connection starts on the socket");
        let actor = Actor::spawn("test-actor", connection, |connection| {
            Ok((connection.new_event_queue(), Counter(0)))
        })
        .expect("the actor starts");
        (actor, server)
    }

    #[test]
    fn jobs_run_in_order_on_the_actor_thread_and_answer_the_caller() {
        let (actor, _server) = counting_actor();
        let caller = std::thread::current().id();
        assert_eq!(
            actor.call(move |counter, _| {
                counter.0 += 1;
                std::thread::current().id() != caller
            }),
            Ok(true)
        );
        assert_eq!(
            actor.call(|counter, _| {
                counter.0 += 1;
                counter.0
            }),
            Ok(2)
        );
    }

    #[test]
    fn a_deferred_reply_reaches_the_caller_when_the_job_answers_later() {
        let (actor, _server) = counting_actor();
        let answer = actor.request(|counter, _, reply: Reply<u32>| {
            counter.0 = 7;
            reply.send(counter.0 * 2);
        });
        assert_eq!(answer, Ok(14));
    }

    #[test]
    fn a_job_that_drops_its_reply_reports_a_disconnect() {
        let (actor, _server) = counting_actor();
        assert_eq!(
            actor.request(|_, _, _reply: Reply<()>| {}),
            Err(CallError::Disconnected)
        );
    }

    #[test]
    fn a_failing_setup_is_reported_to_the_spawner() {
        let (client, _server) = UnixStream::pair().expect("a socket pair opens");
        let connection = Connection::from_socket(client).expect("a connection starts on the socket");
        let started = Actor::<Counter>::spawn("test-actor", connection, |_| {
            Err(LinuxError::Unavailable("a test compositor"))
        });
        assert!(matches!(
            started,
            Err(LinuxError::Unavailable("a test compositor"))
        ));
    }
}
