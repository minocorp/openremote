use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use super::rotation::{file_name, needs_rotation, shifts};

const MAX_BYTES: u64 = 4 * 1024 * 1024;
const KEEP: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LogLimits {
    pub max_bytes: u64,
    pub keep: usize,
}

impl Default for LogLimits {
    fn default() -> Self {
        Self {
            max_bytes: MAX_BYTES,
            keep: KEEP,
        }
    }
}

#[derive(Debug)]
pub struct RotatingLog {
    state: Mutex<State>,
}

#[derive(Debug)]
struct State {
    dir: PathBuf,
    stem: String,
    limits: LogLimits,
    file: File,
    written: u64,
}

impl RotatingLog {
    pub fn open(dir: &Path, stem: &str, limits: LogLimits) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join(file_name(stem, 0)))?;
        let written = file.metadata()?.len();
        Ok(Self {
            state: Mutex::new(State {
                dir: dir.to_owned(),
                stem: stem.to_owned(),
                limits,
                file,
                written,
            }),
        })
    }

    fn with_state<T>(&self, action: impl FnOnce(&mut State) -> T) -> T {
        action(&mut self.state.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl State {
    fn append(&mut self, line: &[u8]) -> io::Result<usize> {
        if needs_rotation(self.written, line.len(), self.limits.max_bytes) {
            if let Ok(file) = self.rotate() {
                self.file = file;
            }
            self.written = 0;
        }
        self.file.write_all(line)?;
        self.written = self
            .written
            .saturating_add(u64::try_from(line.len()).unwrap_or(u64::MAX));
        Ok(line.len())
    }

    fn rotate(&self) -> io::Result<File> {
        for (from, to) in shifts(&self.stem, self.limits.keep) {
            match fs::rename(self.dir.join(from), self.dir.join(to)) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(self.dir.join(file_name(&self.stem, 0)))
    }
}

impl Write for &RotatingLog {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.with_state(|state| state.append(buf))
    }

    fn flush(&mut self) -> io::Result<()> {
        self.with_state(|state| state.file.flush())
    }
}

#[cfg(windows)]
impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for RotatingLog {
    type Writer = &'a RotatingLog;

    fn make_writer(&'a self) -> Self::Writer {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("openremote-rotating-log-{}-{tag}", std::process::id()));
            fs::remove_dir_all(&dir).ok();
            Self(dir)
        }

        fn read(&self, name: &str) -> Option<String> {
            fs::read_to_string(self.0.join(name)).ok()
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).ok();
        }
    }

    const SMALL: LogLimits = LogLimits {
        max_bytes: 8,
        keep: 3,
    };

    #[test]
    fn full_files_roll_over_and_only_the_newest_ones_are_kept() {
        let scratch = Scratch::new("roll");
        let log = RotatingLog::open(&scratch.0, "app", SMALL).unwrap();
        for line in ["one\n", "two\n", "three\n", "four\n"] {
            (&log).write_all(line.as_bytes()).unwrap();
        }

        assert_eq!(scratch.read("app.log").as_deref(), Some("four\n"));
        assert_eq!(scratch.read("app.1.log").as_deref(), Some("three\n"));
        assert_eq!(scratch.read("app.2.log").as_deref(), Some("one\ntwo\n"));
        assert_eq!(scratch.read("app.3.log"), None);
    }

    #[test]
    fn reopening_keeps_appending_and_counts_what_is_already_there() {
        let scratch = Scratch::new("reopen");
        let first = RotatingLog::open(&scratch.0, "app", SMALL).unwrap();
        (&first).write_all(b"seven\n").unwrap();
        drop(first);
        let second = RotatingLog::open(&scratch.0, "app", SMALL).unwrap();
        (&second).write_all(b"x\n").unwrap();
        (&second).write_all(b"y\n").unwrap();

        assert_eq!(scratch.read("app.log").as_deref(), Some("y\n"));
        assert_eq!(scratch.read("app.1.log").as_deref(), Some("seven\nx\n"));
    }
}
