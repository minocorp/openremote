use std::os::fd::OwnedFd;
use std::time::{Duration, Instant};

use openremote_media::CallError;
use rustix::event::{PollFd, PollFlags, poll};
use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
use rustix::io::Errno;
use rustix::time::Timespec;

const READ_CHUNK: usize = 64 << 10;

fn failed(what: &str, error: Errno) -> CallError {
    CallError::Failed(format!("{what} failed: {error}"))
}

fn nonblocking(fd: &OwnedFd) -> Result<(), CallError> {
    let flags = fcntl_getfl(fd).map_err(|error| failed("preparing the clipboard pipe", error))?;
    fcntl_setfl(fd, flags | OFlags::NONBLOCK).map_err(|error| failed("preparing the clipboard pipe", error))
}

fn wait(fd: &OwnedFd, events: PollFlags, deadline: Instant) -> Result<(), CallError> {
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(CallError::TimedOut);
        }
        let timeout = Timespec {
            tv_sec: i64::try_from(remaining.as_secs()).unwrap_or(i64::MAX),
            tv_nsec: i64::from(remaining.subsec_nanos()),
        };
        let mut fds = [PollFd::new(fd, events)];
        match poll(&mut fds, Some(&timeout)) {
            Ok(0) | Err(Errno::INTR) => {}
            Ok(_) => return Ok(()),
            Err(error) => return Err(failed("waiting for the clipboard pipe", error)),
        }
    }
}

pub(super) fn read_all(fd: &OwnedFd, limit: usize, timeout: Duration) -> Result<Vec<u8>, CallError> {
    nonblocking(fd)?;
    let deadline = Instant::now() + timeout;
    let mut data = Vec::new();
    let mut chunk = vec![0u8; READ_CHUNK];
    loop {
        wait(fd, PollFlags::IN, deadline)?;
        match rustix::io::read(fd, &mut chunk) {
            Ok(0) => return Ok(data),
            Ok(count) => {
                data.extend_from_slice(&chunk[..count]);
                if data.len() > limit {
                    return Err(CallError::Failed("the clipboard content is too large".to_owned()));
                }
            }
            Err(Errno::INTR | Errno::AGAIN) => {}
            Err(error) => return Err(failed("reading the clipboard", error)),
        }
    }
}

pub(super) fn write_all(fd: &OwnedFd, bytes: &[u8], timeout: Duration) -> Result<(), CallError> {
    nonblocking(fd)?;
    let deadline = Instant::now() + timeout;
    let mut written = 0;
    while written < bytes.len() {
        wait(fd, PollFlags::OUT, deadline)?;
        match rustix::io::write(fd, &bytes[written..]) {
            Ok(count) => written += count,
            Err(Errno::INTR | Errno::AGAIN) => {}
            Err(error) => return Err(failed("writing the clipboard", error)),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use rustix::pipe::{PipeFlags, pipe_with};

    use super::*;

    const LONG: Duration = Duration::from_secs(30);

    fn pipe() -> (OwnedFd, OwnedFd) {
        pipe_with(PipeFlags::CLOEXEC).unwrap()
    }

    #[test]
    fn everything_written_before_the_writer_closes_is_read() {
        let (reader, writer) = pipe();
        write_all(&writer, b"hello clipboard", LONG).unwrap();
        drop(writer);
        assert_eq!(read_all(&reader, 1024, LONG).unwrap(), b"hello clipboard");
    }

    #[test]
    fn content_larger_than_the_limit_is_refused() {
        let (reader, writer) = pipe();
        write_all(&writer, &[7; 100], LONG).unwrap();
        drop(writer);
        assert!(matches!(read_all(&reader, 10, LONG), Err(CallError::Failed(_))));
    }

    #[test]
    fn a_writer_that_stays_silent_times_out() {
        let (reader, _writer) = pipe();
        assert_eq!(read_all(&reader, 1024, Duration::ZERO), Err(CallError::TimedOut));
    }

    #[test]
    fn data_larger_than_the_pipe_buffer_is_written_while_the_reader_drains_it() {
        let (reader, writer) = pipe();
        let payload: Vec<u8> = (0..300_000u32).map(|value| value.to_le_bytes()[0]).collect();
        let expected = payload.clone();
        let sender = std::thread::spawn(move || write_all(&writer, &payload, LONG));
        assert_eq!(read_all(&reader, 1 << 20, LONG).unwrap(), expected);
        sender.join().unwrap().unwrap();
    }

    #[test]
    fn writing_to_a_pipe_nobody_reads_times_out() {
        let (_reader, writer) = pipe();
        let payload = vec![1u8; 1 << 20];
        assert_eq!(
            write_all(&writer, &payload, Duration::from_millis(1)),
            Err(CallError::TimedOut)
        );
    }

    #[test]
    fn writing_to_a_closed_pipe_fails() {
        let (reader, writer) = pipe();
        drop(reader);
        assert!(matches!(
            write_all(&writer, b"x", LONG),
            Err(CallError::Failed(_))
        ));
    }
}
