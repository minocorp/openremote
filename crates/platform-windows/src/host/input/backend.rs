use std::{
    sync::mpsc::{self, Receiver, Sender},
    thread::{self, JoinHandle},
};

use openremote_media::{CallError, HostInput, InputBackend, InputPolicy, PointerAt};
use windows::Win32::UI::Input::KeyboardAndMouse::INPUT;

use super::{
    inject,
    keys::{PASTE_SHORTCUT, stroke},
    monitors,
    pointer::{DeskPoint, desk_point},
    pressed::{Held, Pressed},
    settings,
    text::text_strokes,
    wheel::WheelCarry,
};
use crate::{error::WindowsError, win::desktop::Desktop};

enum Job {
    Inject(HostInput),
    Type(String),
    ReleaseAll,
}

type Reply = Sender<Result<(), WindowsError>>;

#[derive(Debug)]
pub struct WindowsInputBackend {
    jobs: Option<Sender<(Job, Reply)>>,
    thread: Option<JoinHandle<()>>,
}

impl WindowsInputBackend {
    pub fn new() -> Result<Self, WindowsError> {
        let (jobs, received) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("openremote-input".to_owned())
            .spawn(move || Injector::default().run(&received))
            .map_err(|_| WindowsError::Unavailable("an input thread"))?;
        Ok(Self {
            jobs: Some(jobs),
            thread: Some(thread),
        })
    }

    fn submit(&self, job: Job) -> Result<(), WindowsError> {
        let (reply, answer) = mpsc::channel();
        self.jobs
            .as_ref()
            .ok_or(WindowsError::Unavailable("the input thread"))?
            .send((job, reply))
            .map_err(|_| WindowsError::Unavailable("the input thread"))?;
        answer
            .recv()
            .map_err(|_| WindowsError::Unavailable("the input thread"))?
    }
}

impl InputBackend for WindowsInputBackend {
    fn policy(&self) -> InputPolicy {
        InputPolicy {
            repeat: settings::keyboard_repeat(),
            paste_shortcut: PASTE_SHORTCUT.to_vec(),
        }
    }

    fn inject(&mut self, input: &HostInput) -> Result<(), CallError> {
        Ok(self.submit(Job::Inject(*input))?)
    }

    fn type_text(&mut self, text: &str) -> Result<(), CallError> {
        Ok(self.submit(Job::Type(text.to_owned()))?)
    }

    fn release_all(&mut self) {
        if let Err(error) = self.submit(Job::ReleaseAll) {
            tracing::warn!(%error, "releasing held keys and buttons failed");
        }
    }

    fn secure_attention(&mut self) -> Result<(), CallError> {
        Err(CallError::Unsupported)
    }
}

impl Drop for WindowsInputBackend {
    fn drop(&mut self) {
        drop(self.jobs.take());
        if let Some(thread) = self.thread.take() {
            thread.join().ok();
        }
    }
}

#[derive(Default)]
struct Injector {
    desktop: Option<(Desktop, String)>,
    pressed: Pressed,
    wheel: WheelCarry,
}

impl Injector {
    fn run(mut self, jobs: &Receiver<(Job, Reply)>) {
        for (job, reply) in jobs {
            reply.send(self.perform(job)).ok();
        }
        self.perform(Job::ReleaseAll).ok();
    }

    fn perform(&mut self, job: Job) -> Result<(), WindowsError> {
        if let Err(error) = self.follow_input_desktop() {
            tracing::debug!(%error, "injecting on the current desktop");
        }
        match job {
            Job::Inject(input) => self.inject(input),
            Job::Type(text) => inject::send(&inject::typed(&text_strokes(&text), stroke)),
            Job::ReleaseAll => inject::send(&self.release_all()),
        }
    }

    fn follow_input_desktop(&mut self) -> Result<(), WindowsError> {
        let desktop = Desktop::input()?;
        let name = desktop.name()?;
        if self.desktop.as_ref().is_some_and(|(_, current)| *current == name) {
            return Ok(());
        }
        desktop.attach_current_thread()?;
        self.desktop = Some((desktop, name));
        Ok(())
    }

    fn inject(&mut self, input: HostInput) -> Result<(), WindowsError> {
        match input {
            HostInput::Key { usage, down } => {
                let Some(stroke) = stroke(usage) else {
                    return Ok(());
                };
                self.pressed.update(Held::Key(usage), down);
                inject::send(&[inject::key(stroke, down)])
            }
            HostInput::Button { button, down, at } => {
                let point = locate(at)?;
                self.pressed.update(Held::Button(button), down);
                inject::send(&[inject::move_to(point), inject::button(button, down)])
            }
            HostInput::Scroll { dx, dy, unit, at, .. } => {
                let point = locate(at)?;
                let deltas = self.wheel.deltas(dx, dy, unit, settings::wheel());
                let mut inputs = vec![inject::move_to(point)];
                inputs.extend(inject::wheels(deltas));
                inject::send(&inputs)
            }
            HostInput::PointerMove(at) => inject::send(&[inject::move_to(locate(at)?)]),
        }
    }

    fn release_all(&mut self) -> Vec<INPUT> {
        self.pressed
            .release_all()
            .into_iter()
            .filter_map(|held| match held {
                Held::Key(usage) => stroke(usage).map(|stroke| inject::key(stroke, false)),
                Held::Button(button) => Some(inject::button(button, false)),
            })
            .collect()
    }
}

fn locate(at: PointerAt) -> Result<DeskPoint, WindowsError> {
    Ok(desk_point(
        at,
        monitors::display_rect(at.display)?,
        monitors::virtual_desk(),
    ))
}
