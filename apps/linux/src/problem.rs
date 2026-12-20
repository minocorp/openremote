use adw::prelude::*;
use openremote_proto::ui;

use crate::{generated::tokens::space, link::Link, words::Words};

const FORGET: &str = "forget";
const CLOSE: &str = "close";
const TITLE_WIDTH_CHARS: i32 = 36;

pub(crate) fn content(
    words: Words,
    link: &Link,
    title: &str,
    remedy: Option<&ui::Remedy>,
    done: impl Fn() + Clone + 'static,
) -> gtk::Box {
    let column = gtk::Box::new(gtk::Orientation::Vertical, px(space::M));
    column.set_margin_top(px(space::M));
    column.set_margin_bottom(px(space::M));
    column.set_margin_start(px(space::M));
    column.set_margin_end(px(space::M));
    let label = gtk::Label::new(Some(title));
    label.set_wrap(true);
    label.set_max_width_chars(TITLE_WIDTH_CHARS);
    label.set_justify(gtk::Justification::Center);
    column.append(&label);
    if let Some(remedy) = remedy.filter(|remedy| remedy.action.is_some()) {
        let button = gtk::Button::with_label(&remedy.text);
        button.add_css_class("pill");
        button.add_css_class("suggested-action");
        button.set_halign(gtk::Align::Center);
        let link = link.clone();
        let remedy = remedy.clone();
        button.connect_clicked(move |button| {
            perform(words, &link, &remedy, button.upcast_ref());
            done();
        });
        column.append(&button);
    }
    column
}

pub(crate) fn popover(
    words: Words,
    link: &Link,
    anchor: &impl IsA<gtk::Widget>,
    title: &str,
    remedy: Option<&ui::Remedy>,
    closed: impl Fn() + 'static,
) -> gtk::Popover {
    let popover = gtk::Popover::new();
    let weak = popover.downgrade();
    let body = content(words, link, title, remedy, move || {
        if let Some(popover) = weak.upgrade() {
            popover.popdown();
        }
    });
    popover.set_child(Some(&body));
    popover.set_parent(anchor);
    popover.connect_closed(move |popover| {
        closed();
        let popover = popover.clone();
        gtk::glib::idle_add_local_once(move || popover.unparent());
    });
    popover.popup();
    popover
}

pub(crate) fn perform(words: Words, link: &Link, remedy: &ui::Remedy, parent: &gtk::Widget) {
    match &remedy.action {
        Some(ui::remedy::Action::Send(intent)) => {
            if let Some(intent) = intent.intent.clone() {
                link.send(intent);
            }
        }
        Some(ui::remedy::Action::HostKey(details)) => host_key(words, link, details, parent),
        Some(ui::remedy::Action::Close(())) | None => {}
    }
}

fn host_key(words: Words, link: &Link, details: &ui::HostKeyDetails, parent: &gtk::Widget) {
    let dialog = adw::AlertDialog::new(
        Some(&words.get("problem.host_key_changed.action")),
        Some(&details.pinned),
    );
    dialog.add_response(CLOSE, &words.get("common.close"));
    dialog.add_response(FORGET, &words.get("card.menu.forget_host_key"));
    dialog.set_response_appearance(FORGET, adw::ResponseAppearance::Destructive);
    dialog.set_close_response(CLOSE);
    let forget = details.forget.clone().and_then(|intent| intent.intent);
    let link = link.clone();
    dialog.connect_response(Some(FORGET), move |_, _| {
        if let Some(intent) = forget.clone() {
            link.send(intent);
        }
    });
    dialog.present(Some(parent));
}

#[allow(clippy::cast_possible_truncation)]
pub(crate) fn px(value: f64) -> i32 {
    value.round() as i32
}
