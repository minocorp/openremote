use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
    time::Duration,
};

use adw::prelude::*;
use gtk::{gdk, glib};
use openremote_proto::ui;

use crate::{
    capsule::Capsule,
    cursor::RemoteCursor,
    generated::tokens::{capsule as capsule_tokens, notice, session as session_tokens, space},
    input::{self, Keys, Scale, Scrolling, Unit},
    link::Link,
    platform::milli,
    problem::px,
    tools::Tools,
    words::Words,
};

const WIDTH: i32 = 1280;
const HEIGHT: i32 = 800;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Starting,
    Authenticating,
    Approval,
    TakeOver,
    Streaming,
    Reconnecting,
}

impl Stage {
    fn of(session: &ui::SessionView) -> Self {
        match session.phase.as_ref().and_then(|phase| phase.phase.as_ref()) {
            Some(ui::session_phase::Phase::Starting(())) | None => Self::Starting,
            Some(ui::session_phase::Phase::Authenticating(())) => Self::Authenticating,
            Some(ui::session_phase::Phase::AwaitingApproval(_)) => Self::Approval,
            Some(ui::session_phase::Phase::AwaitingTakeOver(_)) => Self::TakeOver,
            Some(ui::session_phase::Phase::Streaming(())) => Self::Streaming,
            Some(ui::session_phase::Phase::Reconnecting(())) => Self::Reconnecting,
        }
    }
}

pub(crate) struct SessionWindow {
    id: u64,
    words: Words,
    link: Link,
    window: adw::ApplicationWindow,
    toolbar: adw::ToolbarView,
    header: adw::HeaderBar,
    title: adw::WindowTitle,
    surface: gtk::Overlay,
    picture: gtk::Picture,
    offload: gtk::GraphicsOffload,
    stage_box: gtk::Box,
    notice: gtk::Revealer,
    notice_label: gtk::Label,
    disconnect: gtk::Button,
    tools: Tools,
    stage: RefCell<Option<(Stage, ui::StageView)>>,
    notice_shown: RefCell<Option<ui::Problem>>,
    handle: Cell<Option<usize>>,
    keys: RefCell<Keys>,
    scrolling: RefCell<Scrolling>,
    pointer: Cell<(f64, f64)>,
    capsule: RefCell<Capsule>,
    inputs: Cell<bool>,
    full_keyboard: Cell<bool>,
    incoming: Cell<u32>,
    close: RefCell<Option<ui::intent::Intent>>,
    closing: Cell<bool>,
    cursor: RefCell<RemoteCursor>,
}

impl SessionWindow {
    pub(crate) fn open(
        app: &adw::Application,
        words: Words,
        link: &Link,
        session: &ui::SessionView,
        thumbnail: Option<PathBuf>,
    ) -> Rc<Self> {
        let title = adw::WindowTitle::new("", "");
        let header = adw::HeaderBar::new();
        header.set_title_widget(Some(&title));
        let picture = gtk::Picture::new();
        picture.set_can_shrink(true);
        picture.set_content_fit(gtk::ContentFit::Contain);
        picture.set_can_target(false);
        if let Some(path) = thumbnail {
            picture.set_filename(Some(path));
        }
        let offload = gtk::GraphicsOffload::new(Some(&picture));
        offload.set_can_target(false);
        let sizer = gtk::DrawingArea::new();
        sizer.set_hexpand(true);
        sizer.set_vexpand(true);
        let surface = gtk::Overlay::new();
        surface.add_css_class("remote-surface");
        surface.set_child(Some(&sizer));
        surface.add_overlay(&offload);
        surface.set_focusable(true);
        let stage_box = gtk::Box::new(gtk::Orientation::Vertical, px(space::M));
        stage_box.set_halign(gtk::Align::Center);
        stage_box.set_valign(gtk::Align::Center);
        surface.add_overlay(&stage_box);
        let notice_label = gtk::Label::new(None);
        notice_label.add_css_class("notice-pill");
        let notice = gtk::Revealer::new();
        notice.set_child(Some(&notice_label));
        notice.set_halign(gtk::Align::Center);
        notice.set_valign(gtk::Align::Start);
        notice.set_margin_top(px(space::M));
        notice.set_transition_type(gtk::RevealerTransitionType::Crossfade);
        surface.add_overlay(&notice);
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&surface));
        let window = adw::ApplicationWindow::builder()
            .application(app)
            .default_width(WIDTH)
            .default_height(HEIGHT)
            .content(&toolbar)
            .build();
        let tools = Tools::new(words, link, session.id, &window);
        let fullscreen = gtk::Button::from_icon_name("view-fullscreen-symbolic");
        let disconnect = gtk::Button::from_icon_name("window-close-symbolic");
        disconnect.set_tooltip_text(Some(&words.get("session.tools.disconnect")));
        disconnect.add_css_class("destructive-action");
        disconnect.set_visible(false);
        header.pack_end(&disconnect);
        header.pack_end(&fullscreen);
        header.pack_end(&tools.connection);
        header.pack_end(&tools.files);
        header.pack_end(&tools.view_only);
        header.pack_end(&tools.keyboard);
        header.pack_end(&tools.display);
        let cursor = RefCell::new(RemoteCursor::over(&surface));
        let shown = Rc::new(Self {
            id: session.id,
            words,
            link: link.clone(),
            window,
            toolbar,
            header,
            title,
            surface,
            picture,
            offload,
            stage_box,
            notice,
            notice_label,
            disconnect,
            tools,
            stage: RefCell::default(),
            notice_shown: RefCell::default(),
            handle: Cell::new(None),
            keys: RefCell::default(),
            scrolling: RefCell::default(),
            pointer: Cell::new((0.0, 0.0)),
            capsule: RefCell::default(),
            inputs: Cell::new(false),
            full_keyboard: Cell::new(false),
            incoming: Cell::new(0),
            close: RefCell::default(),
            closing: Cell::new(false),
            cursor,
        });
        shown.connect_window(&fullscreen);
        shown.connect_surface(&sizer);
        shown.connect_keys();
        shown
    }

    pub(crate) fn window(&self) -> &adw::ApplicationWindow {
        &self.window
    }

    pub(crate) fn present(&self) {
        self.window.present();
        self.surface.grab_focus();
    }

    pub(crate) fn close(&self) {
        self.closing.set(true);
        self.window.close();
    }

    pub(crate) fn render(self: &Rc<Self>, session: &ui::SessionView) {
        self.title.set_title(&session.title);
        self.window.set_title(Some(&session.title));
        self.picture
            .update_property(&[gtk::accessible::Property::Label(&session.screen_label)]);
        self.tools.update(session, &self.window);
        let stage = (Stage::of(session), session.stage.clone().unwrap_or_default());
        self.close
            .replace(session.close.clone().and_then(|close| close.intent));
        self.inputs
            .set(session.capture() != ui::InputCapture::Unspecified);
        if self.stage.borrow().as_ref() != Some(&stage) {
            self.show_stage(stage.0, &stage.1);
            self.stage.replace(Some(stage));
        }
        self.show_notice(session.notice.as_ref());
        self.keyboard_grab(session.capture() == ui::InputCapture::FullKeyboard);
        let badge = session.tools.as_ref().map_or(0, |tools| tools.files_badge);
        if badge > self.incoming.get() && self.window.is_fullscreen() {
            self.flash_capsule();
        }
        self.incoming.set(badge);
    }

    pub(crate) fn cursor(&self, update: &ui::cursor_update::Update) {
        self.cursor.borrow_mut().apply(&self.surface, update);
    }

    fn show_stage(self: &Rc<Self>, stage: Stage, view: &ui::StageView) {
        while let Some(child) = self.stage_box.first_child() {
            self.stage_box.remove(&child);
        }
        for class in ["blurred", "faded"] {
            self.offload.remove_css_class(class);
        }
        match view.backdrop() {
            ui::StageBackdrop::Blurred => self.offload.add_css_class("blurred"),
            ui::StageBackdrop::Faded => self.offload.add_css_class("faded"),
            ui::StageBackdrop::Clear | ui::StageBackdrop::Unspecified => {}
        }
        self.stage_box.remove_css_class("osd");
        match stage {
            Stage::Starting => self.delayed_spinner(&view.text),
            Stage::Authenticating => {
                self.stage_box.append(&spinner(&view.text));
                self.stage_box.append(&label(&view.text));
                self.stage_box.add_css_class("osd");
            }
            Stage::Approval => {
                self.stage_box.add_css_class("osd");
                self.stage_box.append(&label(&view.text));
                let code = view.code.clone().unwrap_or_default();
                let digits = label(&code.grouped);
                digits.add_css_class("title-1");
                digits.add_css_class("numeric");
                digits.add_css_class("monospace");
                digits.update_property(&[gtk::accessible::Property::Label(&code.spoken)]);
                self.stage_box.append(&digits);
                self.stage_box
                    .append(&self.button("phase.awaiting_approval.action", false, self.closer()));
            }
            Stage::TakeOver => {
                self.stage_box.add_css_class("osd");
                self.stage_box.append(&label(&view.text));
                let row = gtk::Box::new(gtk::Orientation::Horizontal, px(space::S));
                row.set_halign(gtk::Align::Center);
                row.append(&self.button("phase.awaiting_take_over.cancel", false, self.closer()));
                let (link, id) = (self.link.clone(), self.id);
                row.append(&self.button("phase.awaiting_take_over.action", true, move || {
                    link.send(ui::intent::Intent::TakeOver(id));
                }));
                self.stage_box.append(&row);
            }
            Stage::Reconnecting => {
                self.stage_box.add_css_class("osd");
                self.stage_box.append(&spinner(&view.text));
                self.stage_box.append(&label(&view.text));
                self.stage_box
                    .append(&self.button("phase.reconnecting.action", false, self.closer()));
            }
            Stage::Streaming => {}
        }
    }

    fn delayed_spinner(self: &Rc<Self>, text: &str) {
        let weak = Rc::downgrade(self);
        let text = text.to_owned();
        glib::timeout_add_local_once(
            Duration::from_millis(u64::from(session_tokens::PROGRESS_DELAY_MS)),
            move || {
                if let Some(shown) = weak.upgrade()
                    && shown.stage.borrow().as_ref().map(|(stage, _)| *stage) == Some(Stage::Starting)
                    && shown.stage_box.first_child().is_none()
                {
                    shown.stage_box.append(&spinner(&text));
                }
            },
        );
    }

    fn button(&self, key: &str, suggested: bool, pressed: impl Fn() + 'static) -> gtk::Button {
        let button = gtk::Button::with_label(&self.words.get(key));
        button.add_css_class("pill");
        if suggested {
            button.add_css_class("suggested-action");
        }
        button.set_halign(gtk::Align::Center);
        button.connect_clicked(move |_| pressed());
        button
    }

    fn closer(self: &Rc<Self>) -> impl Fn() + 'static {
        let weak = Rc::downgrade(self);
        move || {
            if let Some(shown) = weak.upgrade() {
                shown.send_close();
            }
        }
    }

    fn send_close(&self) {
        if let Some(close) = self.close.borrow().clone() {
            self.link.send(close);
        }
    }

    fn show_notice(self: &Rc<Self>, problem: Option<&ui::Problem>) {
        let problem = problem.cloned();
        if *self.notice_shown.borrow() == problem {
            return;
        }
        self.tools.warn(problem.is_some());
        let title = problem.as_ref().map_or_default(|problem| problem.title.clone());
        self.notice_shown.replace(problem);
        if title.is_empty() {
            self.notice.set_reveal_child(false);
            return;
        }
        self.notice_label.set_label(&title);
        self.notice.set_reveal_child(true);
        let weak = Rc::downgrade(self);
        let shown_title = title.clone();
        glib::timeout_add_local_once(Duration::from_millis(u64::from(notice::COLLAPSE_MS)), move || {
            if let Some(shown) = weak.upgrade()
                && shown.notice_label.label() == shown_title
            {
                shown.notice.set_reveal_child(false);
            }
        });
    }

    fn keyboard_grab(&self, full: bool) {
        if self.full_keyboard.replace(full) == full {
            return;
        }
        let toplevel = self.window.surface().and_downcast::<gdk::Toplevel>();
        if let Some(toplevel) = toplevel {
            if full {
                toplevel.inhibit_system_shortcuts(None::<&gdk::Event>);
            } else {
                toplevel.restore_system_shortcuts();
            }
        }
    }

    fn flash_capsule(self: &Rc<Self>) {
        self.toolbar.set_reveal_top_bars(true);
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(
            Duration::from_millis(u64::from(capsule_tokens::FILES_REVEAL_MS)),
            move || {
                if let Some(shown) = weak.upgrade()
                    && shown.window.is_fullscreen()
                {
                    let visible = shown.capsule.borrow_mut().tick(now_ms());
                    shown.toolbar.set_reveal_top_bars(visible);
                }
            },
        );
    }

    fn connect_window(self: &Rc<Self>, fullscreen: &gtk::Button) {
        let window = self.window.clone();
        fullscreen.connect_clicked(move |_| {
            if window.is_fullscreen() {
                window.unfullscreen();
            } else {
                window.fullscreen();
            }
        });
        let weak = Rc::downgrade(self);
        self.window.connect_fullscreened_notify(move |window| {
            if let Some(shown) = weak.upgrade() {
                let full = window.is_fullscreen();
                shown.capsule.borrow_mut().hide();
                shown.toolbar.set_extend_content_to_top_edge(full);
                shown.toolbar.set_reveal_top_bars(!full);
                shown.disconnect.set_visible(full);
                if full {
                    shown.header.add_css_class("capsule");
                } else {
                    shown.header.remove_css_class("capsule");
                }
            }
        });
        self.disconnect.connect_clicked({
            let closer = self.closer();
            move |_| closer()
        });
        let weak = Rc::downgrade(self);
        self.window.connect_close_request(move |_| {
            if let Some(shown) = weak.upgrade() {
                if !shown.closing.get() {
                    shown.send_close();
                }
                if let Some(handle) = shown.handle.take() {
                    shown.link.detach(shown.id, handle);
                }
            }
            glib::Propagation::Proceed
        });
        let weak = Rc::downgrade(self);
        self.window.connect_is_active_notify(move |window| {
            if let Some(shown) = weak.upgrade()
                && !window.is_active()
            {
                let release = shown.keys.borrow_mut().release_all();
                shown.link.input(shown.id, release);
            }
        });
    }

    fn connect_surface(self: &Rc<Self>, sizer: &gtk::DrawingArea) {
        let weak = Rc::downgrade(self);
        sizer.connect_resize(move |_, width, height| {
            if let Some(shown) = weak.upgrade() {
                shown.resized(width, height);
            }
        });
        let weak = Rc::downgrade(self);
        sizer.connect_scale_factor_notify(move |area| {
            if let Some(shown) = weak.upgrade() {
                shown.resized(area.width(), area.height());
            }
        });
        let motion = gtk::EventControllerMotion::new();
        let weak = Rc::downgrade(self);
        motion.connect_motion(move |_, x, y| {
            if let Some(shown) = weak.upgrade() {
                shown.moved(x, y);
            }
        });
        self.surface.add_controller(motion);
        let click = gtk::GestureClick::new();
        click.set_button(0);
        let weak = Rc::downgrade(self);
        click.connect_pressed(move |gesture, _, x, y| {
            if let Some(shown) = weak.upgrade() {
                shown.surface.grab_focus();
                shown.send_button(gesture.current_button(), true, (x, y));
            }
        });
        let weak = Rc::downgrade(self);
        click.connect_released(move |gesture, _, x, y| {
            if let Some(shown) = weak.upgrade() {
                shown.send_button(gesture.current_button(), false, (x, y));
            }
        });
        self.surface.add_controller(click);
        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
        let weak = Rc::downgrade(self);
        scroll.connect_scroll_begin(move |_| {
            if let Some(shown) = weak.upgrade() {
                shown.scrolling.borrow_mut().begin();
            }
        });
        let weak = Rc::downgrade(self);
        scroll.connect_scroll(move |controller, dx, dy| {
            let Some(shown) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let unit = unit(controller);
            let (dx, dy) = shown.scale().delta((dx, dy), unit);
            let input = shown
                .scrolling
                .borrow_mut()
                .scroll(dx, dy, unit, shown.pointer.get());
            shown.send(input);
            glib::Propagation::Stop
        });
        let weak = Rc::downgrade(self);
        scroll.connect_scroll_end(move |controller| {
            if let Some(shown) = weak.upgrade()
                && let Some(input) = shown
                    .scrolling
                    .borrow_mut()
                    .end(unit(controller), shown.pointer.get())
            {
                shown.send(input);
            }
        });
        self.surface.add_controller(scroll);
    }

    fn connect_keys(self: &Rc<Self>) {
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, _, keycode, _| {
            let Some(shown) = weak.upgrade().filter(|shown| shown.inputs.get()) else {
                return glib::Propagation::Proceed;
            };
            if let Some(input) = shown.keys.borrow_mut().press(keycode) {
                shown.link.input(shown.id, input);
            }
            glib::Propagation::Stop
        });
        let weak = Rc::downgrade(self);
        keys.connect_key_released(move |_, _, keycode, _| {
            if let Some(shown) = weak.upgrade().filter(|shown| shown.inputs.get())
                && let Some(input) = shown.keys.borrow_mut().release(keycode)
            {
                shown.link.input(shown.id, input);
            }
        });
        self.window.add_controller(keys);
    }

    fn scale(&self) -> Scale {
        Scale(
            self.surface
                .native()
                .and_then(|native| native.surface())
                .map_or(f64::from(self.surface.scale_factor()), |surface| surface.scale()),
        )
    }

    fn resized(&self, width: i32, height: i32) {
        let scale = self.scale();
        let size = scale.size(width, height);
        let scale_milli = milli(scale.0);
        match self.handle.get() {
            Some(_) => self.link.resize(self.id, size, scale_milli),
            None => self
                .handle
                .set(self.link.attach(self.id, &self.picture, size, scale_milli)),
        }
    }

    fn moved(self: &Rc<Self>, x: f64, y: f64) {
        let at = self.scale().point((x, y));
        self.pointer.set(at);
        if self.window.is_fullscreen() {
            let bar = f64::from(self.header.height());
            let shown = self.capsule.borrow_mut().pointer(y, bar, now_ms());
            self.toolbar.set_reveal_top_bars(shown);
            if !shown && y <= capsule_tokens::REVEAL_EDGE {
                self.recheck_capsule();
            }
        }
        self.send(input::pointer(at));
    }

    fn recheck_capsule(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(
            Duration::from_millis(u64::from(capsule_tokens::REVEAL_DWELL_MS)),
            move || {
                if let Some(shown) = weak.upgrade()
                    && shown.window.is_fullscreen()
                {
                    let visible = shown.capsule.borrow_mut().tick(now_ms());
                    shown.toolbar.set_reveal_top_bars(visible);
                }
            },
        );
    }

    fn send_button(&self, button: u32, down: bool, at: (f64, f64)) {
        if let Some(input) = input::button(button, down, self.scale().point(at)) {
            self.send(input);
        }
    }

    fn send(&self, input: ui::input::Input) {
        if self.inputs.get() {
            self.link.input(self.id, input);
        }
    }
}

fn unit(controller: &gtk::EventControllerScroll) -> Unit {
    match controller.unit() {
        gdk::ScrollUnit::Surface => Unit::Surface,
        _ => Unit::Wheel,
    }
}

fn spinner(name: &str) -> gtk::Spinner {
    let spinner = gtk::Spinner::new();
    spinner.set_spinning(true);
    spinner.update_property(&[gtk::accessible::Property::Label(name)]);
    spinner
}

fn label(text: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_wrap(true);
    label.set_justify(gtk::Justification::Center);
    label
}

#[allow(clippy::cast_sign_loss)]
fn now_ms() -> u64 {
    (glib::monotonic_time() / 1000).max(0) as u64
}
