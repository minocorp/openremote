use gtk::{gio, glib, prelude::*};
use openremote_proto::ui;
use prost::Message;

pub(crate) const INTENT_ACTION: &str = "intent";

pub(crate) fn post(app: &adw::Application, notice: &ui::Notice) {
    let notification = gio::Notification::new(&notice.title);
    if notice.urgent {
        notification.set_priority(gio::NotificationPriority::High);
    }
    for action in &notice.actions {
        notification.add_button_with_target_value(
            &action.text,
            &format!("app.{INTENT_ACTION}"),
            Some(&target(&action.send.clone().unwrap_or_default())),
        );
    }
    app.send_notification(Some(&notice.id), &notification);
}

pub(crate) fn intent(target: &glib::Variant) -> Option<ui::intent::Intent> {
    let bytes = target.fixed_array::<u8>().ok()?;
    ui::Intent::decode(bytes).ok()?.intent
}

fn target(intent: &ui::Intent) -> glib::Variant {
    glib::Variant::array_from_fixed_array(&intent.encode_to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notification_button_hands_back_the_intent_the_core_gave_it() {
        let decide = ui::Intent {
            intent: Some(ui::intent::Intent::DecideApproval(ui::DecideApproval {
                key_sha256: vec![7; 32].into(),
                approve: true,
            })),
        };
        let carried = target(&decide);
        assert_eq!(carried.type_(), glib::VariantTy::BYTE_STRING);
        assert_eq!(intent(&carried), decide.intent);
    }

    #[test]
    fn a_button_target_that_is_not_an_intent_sends_nothing() {
        assert_eq!(
            intent(&glib::Variant::array_from_fixed_array(&[0xff, 0xff])),
            None
        );
        assert_eq!(intent(&"approve".to_variant()), None);
    }
}
