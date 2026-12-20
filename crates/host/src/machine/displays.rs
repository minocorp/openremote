use openremote_media::{CallError, DisplayInfo, DisplayMode, Size};
use openremote_proto::wire::{Configure, DisplaysChanged, HostEvent, host_event};

use super::{DisplayOp, HostCommand, HostMachine, Resident, Save, VirtualPurpose};
use crate::config::ResidentDisplay;
use crate::media::MediaSignal;

const DEFAULT_REFRESH_MILLIHZ: u32 = 60_000;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Written {
    #[default]
    No,
    Writing,
    Yes,
}

#[derive(Debug, Default)]
pub(super) struct Journal {
    written: Written,
    pending: Vec<DisplayOp>,
}

impl Journal {
    fn guard(&mut self, op: DisplayOp, out: &mut Vec<HostCommand>) {
        match self.written {
            Written::Yes => out.push(HostCommand::Display(op)),
            Written::Writing => self.pending.push(op),
            Written::No => {
                self.written = Written::Writing;
                self.pending.push(op);
                out.push(HostCommand::Display(DisplayOp::WriteJournal));
            }
        }
    }

    fn result(&mut self, ok: bool, out: &mut Vec<HostCommand>) {
        if self.written != Written::Writing {
            return;
        }
        if ok {
            self.written = Written::Yes;
            out.extend(self.pending.drain(..).map(HostCommand::Display));
        } else {
            self.written = Written::No;
            self.pending.clear();
        }
    }

    pub(super) fn take_written(&mut self) -> bool {
        self.pending.clear();
        std::mem::take(&mut self.written) != Written::No
    }
}

impl HostMachine {
    pub(super) fn journaled(&mut self, ok: bool, out: &mut Vec<HostCommand>) {
        self.journal.result(ok, out);
    }

    pub(super) fn keep_resident(&mut self, out: &mut Vec<HostCommand>) {
        let headless = !self.displays.iter().any(|display| !display.is_virtual);
        let wanted = self.config.enabled && headless;
        match self.resident {
            Resident::Absent if wanted => {
                self.resident = Resident::Creating;
                out.push(HostCommand::Display(DisplayOp::CreateVirtual(
                    self.config.resident_mode(),
                    VirtualPurpose::Resident,
                )));
            }
            Resident::Present(id) if !wanted => {
                self.resident = Resident::Absent;
                out.push(HostCommand::Display(DisplayOp::Destroy(id)));
            }
            _ => {}
        }
    }

    pub(super) fn virtual_created(
        &mut self,
        purpose: VirtualPurpose,
        result: Result<u32, CallError>,
        out: &mut Vec<HostCommand>,
    ) {
        let created = result.ok();
        match (purpose, created) {
            (VirtualPurpose::Resident, None) => self.resident = Resident::Absent,
            (VirtualPurpose::Session, None) => {}
            (VirtualPurpose::Resident, Some(id)) => {
                self.resident = Resident::Present(id);
                self.keep_resident(out);
            }
            (VirtualPurpose::Session, Some(id)) => {
                let Some(session) = self.session.as_mut() else {
                    out.push(HostCommand::Display(DisplayOp::Destroy(id)));
                    return;
                };
                session.virtual_display = Some(id);
                session.display = id;
                out.push(HostCommand::Display(DisplayOp::JournalVirtual(Some(id))));
                self.restart_stream(out);
            }
        }
    }

    pub(super) fn displays_changed(&mut self, displays: Vec<DisplayInfo>, out: &mut Vec<HostCommand>) {
        if displays == self.displays {
            return;
        }
        self.displays = displays;
        self.keep_resident(out);
        let Some(session) = self.session.as_ref() else {
            return;
        };
        if session.conn.is_some() {
            out.push(HostCommand::Event(HostEvent {
                event: Some(host_event::Event::DisplaysChanged(DisplaysChanged {
                    displays: self.wire_displays(),
                })),
            }));
        }
        let source = self
            .displays
            .iter()
            .find(|display| display.id == session.display)
            .map(|display| display.pixel_size);
        let idle = self.starting.is_none() && session.retry.at_us.is_none();
        if idle && source != Some(session.source) {
            self.restart_stream(out);
        }
    }

    pub(super) fn configure(
        &mut self,
        conn_id: super::ConnId,
        configure: Configure,
        out: &mut Vec<HostCommand>,
    ) {
        let chosen = self.pick_display(configure.display_id).map(|display| display.id);
        let Some(session) = self
            .session
            .as_mut()
            .filter(|session| session.conn == Some(conn_id) && session.control())
        else {
            return;
        };
        let old = std::mem::replace(&mut session.configure, configure);
        if old.data_saver != configure.data_saver {
            out.push(HostCommand::Media(MediaSignal::DataSaver(configure.data_saver)));
        }
        let mut restart = old.max_fps != configure.max_fps;
        if old.separate_display
            && !configure.separate_display
            && let Some(id) = session.virtual_display.take()
        {
            out.push(HostCommand::Display(DisplayOp::Destroy(id)));
            out.push(HostCommand::Display(DisplayOp::JournalVirtual(None)));
            session.fitted = None;
            session.display = chosen.unwrap_or(session.display);
            restart = true;
        }
        if session.virtual_display.is_none() && configure.display_id != old.display_id {
            session.display = chosen.unwrap_or(session.display);
            session.fitted = None;
            restart = true;
        }
        if restart && self.starting.is_none() {
            self.restart_stream(out);
        } else {
            self.fit_display(out);
        }
    }

    pub(super) fn fit_display(&mut self, out: &mut Vec<HostCommand>) {
        let resident = self.resident.id();
        let Some(session) = self.session.as_mut() else {
            return;
        };
        if !session.shown || !session.control() || session.conn.is_none() {
            return;
        }
        let Some(mode) = window_mode(
            &session.configure,
            session.viewer.screen.map(|screen| screen.refresh_millihz),
        ) else {
            return;
        };
        if session.configure.separate_display && session.virtual_display.is_none() {
            if session.fitted != Some(mode) {
                session.fitted = Some(mode);
                self.journal
                    .guard(DisplayOp::CreateVirtual(mode, VirtualPurpose::Session), out);
            }
            return;
        }
        if !session.configure.follow_window || session.fitted == Some(mode) {
            return;
        }
        session.fitted = Some(mode);
        let display = session.display;
        if Some(display) == session.virtual_display {
            out.push(HostCommand::Display(DisplayOp::ResizeVirtual(display, mode)));
        } else if Some(display) == resident {
            out.push(HostCommand::Display(DisplayOp::ResizeVirtual(display, mode)));
            self.config.resident_display = Some(ResidentDisplay::from(mode));
            out.push(HostCommand::Save(Save::Config(self.config.clone())));
        } else {
            self.journal.guard(DisplayOp::SetMode(display, mode), out);
        }
    }
}

pub(super) fn window_mode(configure: &Configure, viewer_refresh_millihz: Option<u32>) -> Option<DisplayMode> {
    let window = configure.window_size?;
    let scale_milli = if configure.window_scale_milli == 0 {
        1_000
    } else {
        configure.window_scale_milli
    };
    let pixels =
        |logical: u32| u32::try_from(u64::from(logical) * u64::from(scale_milli) / 1_000).unwrap_or(u32::MAX);
    let pixel_size = Size::new(pixels(window.width), pixels(window.height));
    (pixel_size.w > 0 && pixel_size.h > 0).then_some(DisplayMode {
        pixel_size,
        scale_milli,
        refresh_millihz: viewer_refresh_millihz
            .filter(|&millihz| millihz > 0)
            .unwrap_or(DEFAULT_REFRESH_MILLIHZ),
    })
}
