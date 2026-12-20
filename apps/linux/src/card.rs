use std::{
    cell::{Cell, RefCell},
    f64::consts::TAU,
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

use adw::prelude::*;
use openremote_proto::{
    ui::{self, card_face::Mark, card_presence::Face},
    wire,
};

use crate::{
    generated::tokens::{card, presence},
    problem::px,
};

const LOCK_ICON: &str = "system-lock-screen-symbolic";
const LOCK_SIZE: i32 = 32;
const SIZER_WIDTH: f64 = 160.0;

#[derive(Debug, Clone, Default)]
pub(crate) struct Thumbnails(Option<PathBuf>);

impl Thumbnails {
    pub(crate) fn relative_to(base: Option<PathBuf>) -> Self {
        Self(base)
    }

    pub(crate) fn path(&self, thumbnail: &str) -> Option<PathBuf> {
        if thumbnail.is_empty() {
            return None;
        }
        let path = Path::new(thumbnail);
        if path.is_absolute() {
            Some(path.to_owned())
        } else {
            self.0.as_ref().map(|base| base.join(path))
        }
    }
}

#[derive(Clone)]
pub(crate) struct Chip {
    area: gtk::DrawingArea,
    pulse: Rc<Cell<f64>>,
    bright: Rc<Cell<bool>>,
    animation: Rc<RefCell<Option<adw::TimedAnimation>>>,
}

impl Chip {
    pub(crate) fn pulse(&self) {
        let animations = gtk::Settings::default().is_none_or(|settings| settings.is_gtk_enable_animations());
        if animations {
            let pulse = self.pulse.clone();
            let area = self.area.clone();
            let target = adw::CallbackAnimationTarget::new(move |value| {
                pulse.set(value);
                area.queue_draw();
            });
            let animation =
                adw::TimedAnimation::new(&self.area, 0.0, 1.0, presence::pulse::DURATION_MS, target);
            animation.set_easing(adw::Easing::EaseOutCubic);
            animation.play();
            self.animation.replace(Some(animation));
        } else {
            self.bright.set(true);
            self.area.queue_draw();
            let bright = self.bright.clone();
            let area = self.area.clone();
            gtk::glib::timeout_add_local_once(
                Duration::from_millis(u64::from(presence::pulse_reduced::DURATION_MS)),
                move || {
                    bright.set(false);
                    area.queue_draw();
                },
            );
        }
    }
}

pub(crate) struct Card {
    pub(crate) root: gtk::Box,
    pub(crate) chip: Option<Chip>,
}

pub(crate) fn build(machine: &ui::Machine, thumbnails: &Thumbnails) -> Card {
    let face = machine.card.clone().unwrap_or_default();
    let locked = matches!(face.mark, Some(Mark::Locked(())));
    let root = gtk::Box::new(gtk::Orientation::Vertical, px(crate::generated::tokens::space::S));
    root.add_css_class("machine-card");
    root.set_size_request(px(card::MIN_WIDTH), -1);
    let overlay = gtk::Overlay::new();
    overlay.add_css_class("thumb");
    overlay.set_overflow(gtk::Overflow::Hidden);
    overlay.set_child(Some(&sizer()));
    overlay.add_overlay(&thumbnail(machine, locked, thumbnails));
    let mut chip = None;
    match &face.mark {
        Some(Mark::Locked(())) => {
            let lock = gtk::Image::from_icon_name(LOCK_ICON);
            lock.set_pixel_size(LOCK_SIZE);
            lock.set_halign(gtk::Align::Center);
            lock.set_valign(gtk::Align::Center);
            overlay.add_overlay(&lock);
        }
        Some(Mark::Attention(())) => {
            let attention = gtk::Label::new(Some("!"));
            attention.add_css_class("attention");
            attention.set_halign(gtk::Align::Center);
            attention.set_valign(gtk::Align::Center);
            overlay.add_overlay(&attention);
        }
        Some(Mark::Presence(person)) => {
            let (widget, made) = presence_chip(person);
            overlay.add_overlay(&widget);
            chip = Some(made);
        }
        Some(Mark::Dimmed(())) | None => {}
    }
    root.append(&overlay);
    let name = gtk::Label::new(Some(&machine.name));
    name.add_css_class("heading");
    name.set_ellipsize(gtk::pango::EllipsizeMode::End);
    name.set_xalign(0.0);
    root.append(&name);
    if matches!(face.mark, Some(Mark::Dimmed(()))) {
        root.set_opacity(presence::DIM_OFFLINE);
    }
    root.set_tooltip_text(Some(&face.tooltip));
    root.update_property(&[gtk::accessible::Property::Label(&face.label)]);
    Card { root, chip }
}

fn thumbnail(machine: &ui::Machine, locked: bool, thumbnails: &Thumbnails) -> gtk::Widget {
    let path = (!locked)
        .then(|| thumbnails.path(&machine.thumbnail_path))
        .flatten()
        .filter(|path| path.exists());
    if let Some(path) = path {
        let picture = gtk::Picture::for_filename(path);
        picture.set_content_fit(gtk::ContentFit::Cover);
        picture.set_can_shrink(true);
        picture.upcast()
    } else {
        let empty = gtk::Box::new(gtk::Orientation::Vertical, 0);
        empty.add_css_class("thumb-empty");
        empty.upcast()
    }
}

fn presence_chip(person: &ui::CardPresence) -> (gtk::Widget, Chip) {
    let reach = presence::CHIP / 2.0 + presence::RING_GAP + presence::RING;
    let side = px(2.0 * reach * presence::pulse::SCALE).max(px(presence::CHIP));
    let area = gtk::DrawingArea::new();
    area.set_content_width(side);
    area.set_content_height(side);
    area.add_css_class("presence-ring");
    let chip = Chip {
        area: area.clone(),
        pulse: Rc::new(Cell::new(0.0)),
        bright: Rc::new(Cell::new(false)),
        animation: Rc::new(RefCell::new(None)),
    };
    let ring = person.ring;
    let (pulse, bright) = (chip.pulse.clone(), chip.bright.clone());
    area.set_draw_func(move |area, cr, width, height| {
        draw_chip(
            area,
            cr,
            (f64::from(width), f64::from(height)),
            ring,
            pulse.get(),
            bright.get(),
        );
    });
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&area));
    let mark: gtk::Widget = match &person.face {
        Some(Face::Initial(initial)) => {
            let label = gtk::Label::new(Some(initial));
            label.add_css_class("presence-initial");
            label.upcast()
        }
        Some(Face::Device(os)) => {
            gtk::Image::from_icon_name(device_icon(wire::Os::try_from(*os).unwrap_or_default())).upcast()
        }
        None => gtk::Image::from_icon_name(device_icon(wire::Os::Unspecified)).upcast(),
    };
    mark.add_css_class("presence-mark");
    mark.set_halign(gtk::Align::Center);
    mark.set_valign(gtk::Align::Center);
    overlay.add_overlay(&mark);
    overlay.set_halign(gtk::Align::End);
    overlay.set_valign(gtk::Align::Start);
    let margin = (px(presence::INSET + presence::CHIP / 2.0) - side / 2).max(0);
    overlay.set_margin_top(margin);
    overlay.set_margin_end(margin);
    (overlay.upcast(), chip)
}

fn draw_chip(
    area: &gtk::DrawingArea,
    cr: &gtk::cairo::Context,
    (width, height): (f64, f64),
    ring: bool,
    pulse: f64,
    bright: bool,
) {
    let (x, y) = (width / 2.0, height / 2.0);
    let radius = presence::CHIP / 2.0;
    let ring_radius = radius + presence::RING_GAP + presence::RING / 2.0;
    let accent = area.color();
    let (red, green, blue) = (
        f64::from(accent.red()),
        f64::from(accent.green()),
        f64::from(accent.blue()),
    );
    if pulse > 0.0 && pulse < 1.0 {
        cr.set_source_rgba(red, green, blue, presence::pulse::OPACITY_FROM * (1.0 - pulse));
        cr.set_line_width(presence::RING);
        cr.arc(
            x,
            y,
            ring_radius * (1.0 + (presence::pulse::SCALE - 1.0) * pulse),
            0.0,
            TAU,
        );
        cr.stroke().ok();
    }
    if ring {
        let lift = if bright { 0.5 } else { 0.0 };
        cr.set_source_rgba(
            red + (1.0 - red) * lift,
            green + (1.0 - green) * lift,
            blue + (1.0 - blue) * lift,
            1.0,
        );
        cr.set_line_width(presence::RING);
        cr.arc(x, y, ring_radius, 0.0, TAU);
        cr.stroke().ok();
    }
    cr.set_source_rgba(1.0, 1.0, 1.0, 1.0);
    cr.arc(x, y, radius, 0.0, TAU);
    cr.fill_preserve().ok();
    cr.set_source_rgba(0.0, 0.0, 0.0, 0.15);
    cr.set_line_width(1.0);
    cr.stroke().ok();
}

fn device_icon(os: wire::Os) -> &'static str {
    match os {
        wire::Os::Ios | wire::Os::Ipados => "phone-symbolic",
        wire::Os::Macos | wire::Os::Windows | wire::Os::Linux | wire::Os::Unspecified => "computer-symbolic",
    }
}

#[allow(clippy::cast_possible_truncation)]
fn sizer() -> gtk::Picture {
    let height = px(SIZER_WIDTH / card::ASPECT);
    let sizer = gtk::Picture::for_paintable(&gtk::gdk::Paintable::new_empty(px(SIZER_WIDTH), height));
    sizer.set_can_shrink(true);
    sizer.set_content_fit(gtk::ContentFit::Fill);
    sizer
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumbnails_resolve_relative_paths_against_the_fixture_folder() {
        let fixture = Thumbnails::relative_to(Some(PathBuf::from("/states")));
        assert_eq!(
            fixture.path("thumbnails/code.png"),
            Some(PathBuf::from("/states/thumbnails/code.png"))
        );
        assert_eq!(fixture.path("/cache/a.png"), Some(PathBuf::from("/cache/a.png")));
        assert_eq!(fixture.path(""), None);
        assert_eq!(Thumbnails::default().path("thumbnails/code.png"), None);
    }

    #[test]
    fn phones_and_tablets_get_a_phone_and_computers_a_computer() {
        assert_eq!(device_icon(wire::Os::Ipados), "phone-symbolic");
        assert_eq!(device_icon(wire::Os::Macos), "computer-symbolic");
    }
}
