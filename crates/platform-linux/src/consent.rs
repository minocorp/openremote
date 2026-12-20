#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Attempt {
    Unattended,
    Attended,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Outcome {
    Started { restore_token: Option<String> },
    Refused,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TokenChange {
    Replace(String),
    Remove,
    Keep,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Verdict {
    pub(crate) consent_required: Option<bool>,
    pub(crate) token: TokenChange,
}

pub(crate) const fn may_attempt(attempt: Attempt, has_token: bool) -> bool {
    matches!(attempt, Attempt::Attended) || has_token
}

pub(crate) fn verdict(outcome: Outcome) -> Verdict {
    match outcome {
        Outcome::Started {
            restore_token: Some(token),
        } => Verdict {
            consent_required: Some(false),
            token: TokenChange::Replace(token),
        },
        Outcome::Started { restore_token: None } => Verdict {
            consent_required: Some(false),
            token: TokenChange::Remove,
        },
        Outcome::Refused => Verdict {
            consent_required: Some(true),
            token: TokenChange::Remove,
        },
        Outcome::Failed => Verdict {
            consent_required: None,
            token: TokenChange::Keep,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_at_the_screen_means_no_dialog_without_a_token() {
        assert!(!may_attempt(Attempt::Unattended, false));
        assert!(may_attempt(Attempt::Unattended, true));
        assert!(may_attempt(Attempt::Attended, false));
    }

    #[test]
    fn every_start_replaces_the_single_use_token() {
        assert_eq!(
            verdict(Outcome::Started {
                restore_token: Some("fresh".to_owned())
            }),
            Verdict {
                consent_required: Some(false),
                token: TokenChange::Replace("fresh".to_owned())
            }
        );
    }

    #[test]
    fn a_start_without_a_new_token_forgets_the_used_one() {
        assert_eq!(
            verdict(Outcome::Started { restore_token: None }).token,
            TokenChange::Remove
        );
    }

    #[test]
    fn a_refused_or_unanswered_token_means_consent_is_needed_again() {
        assert_eq!(
            verdict(Outcome::Refused),
            Verdict {
                consent_required: Some(true),
                token: TokenChange::Remove
            }
        );
    }

    #[test]
    fn a_broken_portal_changes_nothing() {
        assert_eq!(
            verdict(Outcome::Failed),
            Verdict {
                consent_required: None,
                token: TokenChange::Keep
            }
        );
    }
}
