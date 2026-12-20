use std::sync::{OnceLock, mpsc};

use gtk4::glib;

pub(crate) fn on_gtk<T: Send + 'static>(job: impl FnOnce() -> T + Send + 'static) -> T {
    static GTK: OnceLock<()> = OnceLock::new();
    GTK.get_or_init(|| {
        let (ready, started) = mpsc::channel();
        std::thread::Builder::new()
            .name("gtk".to_owned())
            .spawn(move || {
                gtk4::init().expect("GTK needs a display: run under Xvfb or a headless Wayland compositor");
                let main_loop = glib::MainLoop::new(None, false);
                ready.send(()).expect("the test waits for GTK");
                main_loop.run();
            })
            .expect("the GTK thread starts");
        started.recv().expect("GTK started");
    });
    let (reply, answer) = mpsc::channel();
    glib::idle_add_once(move || {
        let _ = reply.send(job());
    });
    answer.recv().expect("the GTK thread answers")
}
