use openremote_proto::wire;

use openremote_media::CallError;

use super::{Command, Phase, Session, SessionAction, SurfaceChange, Update};
use crate::probe::DIRECTORY_WAIT_US;
use crate::problem::{EndCause, present_problem};
use crate::stream::{PlaybackEvent, PresentCommand};
use crate::transfer::TransferEvent;

const LINGER_US: u64 = 10_000_000;
const GOODBYE_GRACE_US: u64 = 1_000_000;

impl Session {
    pub(super) fn command(&mut self, now_us: u64, command: Command, out: &mut Vec<SessionAction>) {
        match command {
            Command::Preconnect => self.preconnect(out),
            Command::FocusLeft => {
                if matches!(self.phase, Phase::Preconnecting | Phase::Ready) {
                    self.linger_until = Some(now_us + LINGER_US);
                }
            }
            Command::Start { view_only } => self.start(view_only, out),
            Command::Cancel => self.cancel(out),
            Command::TakeOver => {
                if matches!(self.phase, Phase::AwaitingTakeOver { .. }) {
                    self.take_over = Some(true);
                    self.set_phase(Phase::Starting, out);
                    self.send_start(out);
                }
            }
            Command::Disconnect => self.disconnect(now_us, out),
            Command::SwitchDisplay(display_id) => {
                self.configure
                    .change(now_us, |wanted| wanted.display_id = display_id);
                self.record.last_display = display_id;
                self.remember(out);
            }
            Command::SetFollowWindow(on) => self.configure.change(now_us, |wanted| wanted.follow_window = on),
            Command::SetSeparateDisplay(on) => self
                .configure
                .change(now_us, |wanted| wanted.separate_display = on),
            Command::SetMaxFps(fps) => self.configure.change(now_us, |wanted| wanted.max_fps = fps),
            Command::SetDataSaver(on) => self.configure.change(now_us, |wanted| wanted.data_saver = on),
            Command::SetKeyboard(prefs) => {
                self.record.keyboard = Some(prefs);
                self.input.set_prefs(prefs);
                self.remember(out);
            }
            Command::SendCtrlAltDel => {
                let mut items = Vec::new();
                self.input.secure_attention(&mut items);
                self.route_input(items, out);
            }
            Command::SendFiles(paths) => self.route_transfers(now_us, TransferEvent::SendFiles(paths), out),
            Command::ReceiveFiles(folder) => {
                self.route_transfers(now_us, TransferEvent::ReceiveFiles(folder), out);
            }
            Command::PasteToRemote(items) => self.route_transfers(now_us, TransferEvent::Pasted(items), out),
            Command::Path(route) => {
                self.path = Some(route);
                self.play(now_us, PlaybackEvent::Path(route), out);
            }
            Command::RequestDirectory => self.request_directory(now_us, out),
        }
    }

    fn request_directory(&mut self, now_us: u64, out: &mut Vec<SessionAction>) {
        if self.directory_due.is_some() {
            return;
        }
        if self
            .link
            .as_ref()
            .is_some_and(|link| link.open && link.welcome.is_some())
        {
            self.directory_due = Some(now_us + DIRECTORY_WAIT_US);
            self.send(
                wire::client_message::Msg::DirectoryRequest(wire::DirectoryRequest::default()),
                out,
            );
        } else {
            out.push(SessionAction::Update(Update::Directory(None)));
        }
    }

    fn preconnect(&mut self, out: &mut Vec<SessionAction>) {
        match self.phase {
            Phase::Idle { .. } | Phase::Ended(_) => {
                self.set_phase(Phase::Preconnecting, out);
                self.connect(out);
            }
            Phase::Preconnecting | Phase::Ready => self.linger_until = None,
            _ => {}
        }
    }

    fn start(&mut self, view_only: bool, out: &mut Vec<SessionAction>) {
        let waiting = self
            .link
            .as_ref()
            .is_some_and(|link| link.open && link.welcome.is_none());
        match self.phase {
            Phase::Idle { .. } | Phase::Ended(_) => {
                self.begin(view_only, out);
                self.connect(out);
            }
            Phase::Preconnecting => {
                self.begin(view_only, out);
                if waiting && !self.record.biometric_required {
                    self.send_start(out);
                }
            }
            Phase::Ready => {
                self.begin(view_only, out);
                self.begin_start(out);
            }
            _ => {}
        }
    }

    fn begin(&mut self, view_only: bool, out: &mut Vec<SessionAction>) {
        self.view_only = view_only;
        self.linger_until = None;
        self.rate_limited = 0;
        self.take_over = Some(false);
        self.set_phase(Phase::Starting, out);
    }

    fn cancel(&mut self, out: &mut Vec<SessionAction>) {
        match self.phase {
            Phase::Preconnecting | Phase::Ready => self.idle(None, out),
            Phase::Starting
            | Phase::Authenticating
            | Phase::AwaitingApproval { .. }
            | Phase::AwaitingTakeOver { .. }
            | Phase::Reconnecting => self.end(EndCause::quiet(), out),
            Phase::Idle { .. } | Phase::Ended(_) | Phase::Streaming => {}
        }
    }

    fn disconnect(&mut self, now_us: u64, out: &mut Vec<SessionAction>) {
        if self.phase != Phase::Streaming {
            self.cancel(out);
            return;
        }
        self.leave(now_us, EndCause::quiet(), out);
    }

    fn leave(&mut self, now_us: u64, cause: EndCause, out: &mut Vec<SessionAction>) {
        self.send(wire::client_message::Msg::Goodbye(wire::Goodbye {}), out);
        if let Some(link) = self.link.take() {
            self.closing.push((link.id, now_us + GOODBYE_GRACE_US));
        }
        self.end(cause, out);
    }

    pub(super) fn present_failed(&mut self, now_us: u64, error: &CallError, out: &mut Vec<SessionAction>) {
        let cause = EndCause::Problem(present_problem(error));
        match self.phase {
            Phase::Streaming => self.leave(now_us, cause, out),
            Phase::Idle { .. } | Phase::Ended(_) => {}
            _ => self.end(cause, out),
        }
    }

    pub(super) fn surface(&mut self, now_us: u64, change: SurfaceChange, out: &mut Vec<SessionAction>) {
        match change {
            SurfaceChange::Attached {
                size,
                scale_milli,
                refresh_millihz,
            } => {
                self.input.set_surface(Some(size), refresh_millihz);
                self.window(now_us, size, scale_milli);
                self.play(now_us, PlaybackEvent::SurfaceAttached, out);
            }
            SurfaceChange::Resized { size, scale_milli } => {
                self.input.resize_surface(size);
                self.window(now_us, size, scale_milli);
                out.push(SessionAction::Present(PresentCommand::Resize {
                    size,
                    scale_milli,
                }));
            }
            SurfaceChange::Detached => self.input.resize_surface_away(),
        }
    }

    fn window(&mut self, now_us: u64, size: openremote_media::Size, scale_milli: u32) {
        let scale = scale_milli.max(1);
        let logical =
            |pixels: u32| u32::try_from(u64::from(pixels) * 1_000 / u64::from(scale)).unwrap_or(u32::MAX);
        self.configure.change(now_us, |wanted| {
            wanted.window_size = Some(wire::Size {
                width: logical(size.w),
                height: logical(size.h),
            });
            wanted.window_scale_milli = scale_milli;
            if let Some(width) = shaped_width() {
                let points = width.max(1);
                wanted.window_size = Some(wire::Size {
                    width: points,
                    height: u32::try_from(u64::from(points) * u64::from(size.h) / u64::from(size.w.max(1)))
                        .unwrap_or(points)
                        & !1,
                });
                wanted.window_scale_milli = 2_000;
                wanted.separate_display = true;
                wanted.follow_window = true;
            }
        });
    }
}

fn shaped_width() -> Option<u32> {
    std::env::var("OPENREMOTE_SHAPE").ok()?.parse().ok()
}
