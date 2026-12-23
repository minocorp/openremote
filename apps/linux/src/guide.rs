use adw::prelude::*;
use gtk::glib;
use openremote_proto::ui;

use crate::{generated::tokens::space, link::Link, problem::px, words::Words};

const CLOSE: &str = "close";

pub(crate) struct GuideDialog {
    key: String,
    dialog: adw::AlertDialog,
    closed: glib::SignalHandlerId,
}

impl GuideDialog {
    pub(crate) fn open(words: Words, link: &Link, guide: &ui::Guide, parent: &gtk::Widget) -> Self {
        let dialog = adw::AlertDialog::new(Some(&guide.title), None);
        dialog.set_extra_child(Some(&steps(&guide.steps)));
        dialog.add_response(CLOSE, &words.get("common.close"));
        dialog.set_default_response(Some(CLOSE));
        dialog.set_close_response(CLOSE);
        let link = link.clone();
        let closed = dialog.connect_closed(move |_| link.send(ui::intent::Intent::CloseGuide(())));
        dialog.present(Some(parent));
        Self {
            key: guide.key.clone(),
            dialog,
            closed,
        }
    }

    pub(crate) fn key(&self) -> &str {
        &self.key
    }

    pub(crate) fn close(self) {
        self.dialog.disconnect(self.closed);
        if self.dialog.is_mapped() {
            self.dialog.force_close();
        }
    }
}

fn steps(texts: &[String]) -> gtk::Box {
    let list = gtk::Box::new(gtk::Orientation::Vertical, px(space::M));
    for (number, text) in (1..).zip(texts) {
        list.append(&step(number, text));
    }
    list
}

fn step(number: usize, text: &str) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, px(space::M));
    let mark = gtk::Label::builder()
        .label(number.to_string())
        .valign(gtk::Align::Start)
        .css_classes(["heading", "dim-label"])
        .build();
    let words = gtk::Label::builder()
        .label(text)
        .wrap(true)
        .xalign(0.0)
        .hexpand(true)
        .build();
    row.append(&mark);
    row.append(&words);
    row
}
