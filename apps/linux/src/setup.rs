use adw::prelude::*;
use openremote_proto::ui;

use crate::{link::Link, words::Words};

const LATER: &str = "later";
const ENABLE: &str = "enable";

pub(crate) fn ask(words: Words, link: &Link, parent: &adw::ApplicationWindow) {
    let dialog = adw::AlertDialog::new(
        Some(&words.get("onboarding.title")),
        Some(&words.get("onboarding.ask")),
    );
    dialog.add_response(LATER, &words.get("onboarding.later"));
    dialog.add_response(ENABLE, &words.get("onboarding.enable"));
    dialog.set_response_appearance(ENABLE, adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some(ENABLE));
    dialog.set_close_response(LATER);
    let (link, window) = (link.clone(), parent.clone());
    dialog.connect_response(None, move |_, response| {
        let enable = response == ENABLE;
        link.send(ui::intent::Intent::AnswerHostQuestion(enable));
        if enable {
            WidgetExt::activate_action(&window, "app.settings", None).ok();
        }
    });
    dialog.present(Some(parent));
}

pub(crate) fn step_row(words: Words, link: &Link, item: &ui::SetupItem) -> adw::ActionRow {
    let row = adw::ActionRow::builder().title(&item.title).build();
    if item.done {
        let granted = gtk::Image::from_icon_name("object-select-symbolic");
        granted.set_tooltip_text(Some(&words.get("settings.permission_granted")));
        row.add_suffix(&granted);
        return row;
    }
    row.set_subtitle(&item.sentence);
    if item.warning {
        row.add_prefix(&gtk::Image::from_icon_name("dialog-warning-symbolic"));
    }
    if let Some(intent) = item.action.clone().and_then(|action| action.intent) {
        let button = gtk::Button::with_label(&item.button);
        button.set_valign(gtk::Align::Center);
        let link = link.clone();
        button.connect_clicked(move |_| link.send(intent.clone()));
        row.add_suffix(&button);
    }
    row
}
