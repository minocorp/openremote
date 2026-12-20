use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::time::Duration;

use openremote_media::{
    CallError, ClipboardBackend, ClipboardData, ClipboardFormat, ClipboardProvider, ClipboardSink,
};

use super::GtkClipboard;
use crate::gtk_thread::on_gtk;

const EXTERNAL_WAIT: Duration = Duration::from_secs(5);

fn clipboard_to_myself() -> MutexGuard<'static, ()> {
    static CLIPBOARD: Mutex<()> = Mutex::new(());
    on_gtk(|| ());
    CLIPBOARD.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Changes(mpsc::Sender<Vec<ClipboardFormat>>);

impl ClipboardSink for Changes {
    fn changed(&self, formats: Vec<ClipboardFormat>) {
        let _ = self.0.send(formats);
    }
}

fn watched() -> (GtkClipboard, mpsc::Receiver<Vec<ClipboardFormat>>) {
    let (sender, changes) = mpsc::channel();
    let mut clipboard = GtkClipboard::new();
    clipboard
        .watch(Box::new(Changes(sender)))
        .expect("watching the clipboard");
    (clipboard, changes)
}

struct Counted {
    calls: Arc<AtomicUsize>,
    data: ClipboardData,
}

impl ClipboardProvider for Counted {
    fn provide(&self, format: ClipboardFormat) -> Result<ClipboardData, CallError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if format == self.data.format() {
            Ok(self.data.clone())
        } else {
            Err(CallError::NotFound)
        }
    }
}

fn text(value: &str) -> ClipboardData {
    ClipboardData::Text(value.to_owned())
}

fn every_format() -> Vec<ClipboardData> {
    vec![
        text("안녕 hello \u{1F600}"),
        ClipboardData::Html("<p>안녕 <b>hello</b></p>".to_owned()),
        ClipboardData::Png(vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 255].into()),
        ClipboardData::Files(vec![
            PathBuf::from("/home/alice/notes.txt"),
            PathBuf::from("/home/alice/my photos/a#1.png"),
        ]),
    ]
}

mod in_process {
    use super::*;

    #[test]
    #[ignore = "needs a display: run under Xvfb or a headless Wayland compositor"]
    fn text_written_by_one_backend_is_read_by_another() {
        let _clipboard = clipboard_to_myself();
        GtkClipboard::new()
            .write(&[text("copied on the viewer")])
            .expect("writing");
        assert_eq!(
            GtkClipboard::new().read(ClipboardFormat::Text),
            Ok(text("copied on the viewer"))
        );
    }

    #[test]
    #[ignore = "needs a display: run under Xvfb or a headless Wayland compositor"]
    fn every_format_round_trips_through_the_clipboard() {
        let _clipboard = clipboard_to_myself();
        let items = every_format();
        GtkClipboard::new().write(&items).expect("writing");
        let mut reader = GtkClipboard::new();
        for item in items {
            assert_eq!(reader.read(item.format()), Ok(item.clone()), "{item:?}");
        }
    }

    #[test]
    #[ignore = "needs a display: run under Xvfb or a headless Wayland compositor"]
    fn a_promise_is_provided_only_when_someone_pastes() {
        let _clipboard = clipboard_to_myself();
        let calls = Arc::new(AtomicUsize::new(0));
        let provider = Counted {
            calls: Arc::clone(&calls),
            data: ClipboardData::Html("<i>from the host</i>".to_owned()),
        };
        GtkClipboard::new()
            .promise(&[ClipboardFormat::Html], Box::new(provider))
            .expect("promising");
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert_eq!(
            GtkClipboard::new().read(ClipboardFormat::Html),
            Ok(ClipboardData::Html("<i>from the host</i>".to_owned()))
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    #[ignore = "needs a display: run under Xvfb or a headless Wayland compositor"]
    fn the_watcher_hears_other_writers_but_not_its_own_writes() {
        let _clipboard = clipboard_to_myself();
        let (mut watcher, changes) = watched();
        watcher.write(&[text("echo")]).expect("writing our own");
        GtkClipboard::new()
            .write(&[text("new"), ClipboardData::Png(vec![1, 2, 3].into())])
            .expect("writing another");
        assert_eq!(
            changes.try_iter().collect::<Vec<_>>(),
            vec![vec![ClipboardFormat::Text, ClipboardFormat::Png]]
        );
    }

    #[test]
    #[ignore = "needs a display: run under Xvfb or a headless Wayland compositor"]
    fn an_unwatched_backend_hears_nothing() {
        let _clipboard = clipboard_to_myself();
        let (mut watcher, changes) = watched();
        watcher.unwatch();
        GtkClipboard::new().write(&[text("unheard")]).expect("writing");
        assert_eq!(changes.try_iter().count(), 0);
    }

    #[test]
    #[ignore = "needs a display: run under Xvfb or a headless Wayland compositor"]
    fn a_format_that_is_not_on_offer_is_not_found() {
        let _clipboard = clipboard_to_myself();
        GtkClipboard::new().write(&[text("only text")]).expect("writing");
        assert_eq!(
            GtkClipboard::new().read(ClipboardFormat::Png),
            Err(CallError::NotFound)
        );
    }

    #[test]
    #[ignore = "needs a display: run under Xvfb or a headless Wayland compositor"]
    fn the_content_outlives_the_backend_that_wrote_it() {
        let _clipboard = clipboard_to_myself();
        let mut writer = GtkClipboard::new();
        writer.write(&[text("diagnostics")]).expect("writing");
        drop(writer);
        assert_eq!(
            GtkClipboard::new().read(ClipboardFormat::Text),
            Ok(text("diagnostics"))
        );
    }
}

mod x11 {
    use super::*;

    fn paste_elsewhere(target: &str) -> String {
        let output = Command::new("xclip")
            .args(["-selection", "clipboard", "-o", "-t", target])
            .output()
            .expect("xclip is installed");
        assert!(output.status.success(), "xclip could not paste {target}");
        String::from_utf8(output.stdout).expect("xclip prints text")
    }

    fn copy_elsewhere(text: &str) {
        let mut child = Command::new("xclip")
            .args(["-selection", "clipboard", "-i"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .expect("xclip is installed");
        child
            .stdin
            .take()
            .expect("xclip reads its input")
            .write_all(text.as_bytes())
            .expect("xclip takes the input");
        assert!(child.wait().expect("xclip finishes").success());
    }

    #[test]
    #[ignore = "needs an X display and xclip"]
    fn another_program_pastes_what_the_viewer_wrote() {
        let _clipboard = clipboard_to_myself();
        GtkClipboard::new()
            .write(&[
                text("policy line"),
                ClipboardData::Html("<b>policy</b>".to_owned()),
            ])
            .expect("writing");
        assert_eq!(paste_elsewhere("UTF8_STRING"), "policy line");
        assert_eq!(paste_elsewhere("text/html"), "<b>policy</b>");
        assert!(paste_elsewhere("TARGETS").contains("text/html"));
    }

    #[test]
    #[ignore = "needs an X display and xclip"]
    fn another_program_pastes_a_promise_from_the_provider() {
        let _clipboard = clipboard_to_myself();
        let calls = Arc::new(AtomicUsize::new(0));
        let provider = Counted {
            calls: Arc::clone(&calls),
            data: text("from the host"),
        };
        GtkClipboard::new()
            .promise(&[ClipboardFormat::Text], Box::new(provider))
            .expect("promising");
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert_eq!(paste_elsewhere("UTF8_STRING"), "from the host");
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    #[ignore = "needs an X display and xclip"]
    fn a_copy_in_another_program_is_heard_and_read() {
        let _clipboard = clipboard_to_myself();
        let (_watcher, changes) = watched();
        copy_elsewhere("copied elsewhere");
        let heard = changes.recv_timeout(EXTERNAL_WAIT).expect("the copy is heard");
        assert!(heard.contains(&ClipboardFormat::Text), "{heard:?}");
        assert_eq!(
            GtkClipboard::new().read(ClipboardFormat::Text),
            Ok(text("copied elsewhere"))
        );
    }
}
