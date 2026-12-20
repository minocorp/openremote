use openremote_proto::{
    ipc::ApprovalRequest,
    ui::{Notice, notice},
};
use openremote_text::{Language, present_notice};

use crate::indicator::word;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ApprovalText {
    language: Language,
    pub(super) open: String,
}

impl ApprovalText {
    pub(super) fn title(&self, request: &ApprovalRequest) -> String {
        let mut shown = Notice {
            notice: Some(notice::Notice::ApprovalRequested(request.clone())),
            ..Notice::default()
        };
        present_notice(&mut shown, self.language);
        shown.title
    }
}

pub(super) fn approval_text(language: Language) -> ApprovalText {
    ApprovalText {
        language,
        open: word(language, "host.open"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_approval_notification_names_the_person_the_device_and_the_grouped_code() {
        let request = ApprovalRequest {
            device_name: "iPad".to_owned(),
            user_name: "alice@example.com".to_owned(),
            code: "482913".to_owned(),
            ..ApprovalRequest::default()
        };
        let english = approval_text(Language::En);
        assert_eq!(
            english.title(&request),
            "alice@example.com’s iPad wants to connect · 482 913"
        );
        assert_eq!(english.open, "Open OpenRemote");
        assert_eq!(
            approval_text(Language::Ko).title(&request),
            "alice@example.com의 iPad에서 들어오려고 해요 · 482 913"
        );
    }
}
