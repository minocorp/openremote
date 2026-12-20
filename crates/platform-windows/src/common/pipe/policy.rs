use std::io;
use std::time::Duration;

use openremote_ipc::{Access, Refusal};

pub(crate) const APP_PIPE: &str = r"\\.\pipe\openremote";
const AGENT_PIPE_PREFIX: &str = r"\\.\pipe\openremote-agent-";
const NO_CONSOLE_SESSION: u32 = u32::MAX;
const SERVICE_SESSION: u32 = 0;
const ERROR_PIPE_BUSY: i32 = 231;
const ERROR_NO_DATA: i32 = 232;
const BUSY_RETRY_DELAY: Duration = Duration::from_millis(50);
const BUSY_WAIT_LIMIT: Duration = Duration::from_secs(5);

pub(crate) fn agent_pipe(session: u32) -> String {
    format!("{AGENT_PIPE_PREFIX}{session}")
}

pub(crate) fn authorize(access: Access, client: Option<u32>, required: u32) -> Result<(), Refusal> {
    match access {
        Access::Observe | Access::Manage => match client {
            Some(session) if session == required && required != NO_CONSOLE_SESSION => Ok(()),
            _ => Err(Refusal::NotConsoleSession),
        },
    }
}

pub(crate) fn trusts_server(server: Option<u32>) -> bool {
    server == Some(SERVICE_SESSION)
}

pub(crate) fn busy_retry(error: &io::Error, waited: Duration) -> Option<Duration> {
    (error.raw_os_error() == Some(ERROR_PIPE_BUSY) && waited < BUSY_WAIT_LIMIT).then_some(BUSY_RETRY_DELAY)
}

pub(crate) fn client_vanished(error: &io::Error) -> bool {
    error.raw_os_error() == Some(ERROR_NO_DATA)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_pipe_and_each_sessions_agent_pipe_have_the_documented_names() {
        assert_eq!(APP_PIPE, r"\\.\pipe\openremote");
        assert_eq!(agent_pipe(1), r"\\.\pipe\openremote-agent-1");
        assert_eq!(agent_pipe(27), r"\\.\pipe\openremote-agent-27");
    }

    #[test]
    fn only_a_client_in_the_required_session_may_observe_or_manage() {
        let cases = [
            (Access::Observe, Some(1), 1, Ok(())),
            (Access::Manage, Some(1), 1, Ok(())),
            (Access::Observe, Some(2), 1, Err(Refusal::NotConsoleSession)),
            (Access::Manage, Some(2), 1, Err(Refusal::NotConsoleSession)),
            (Access::Manage, Some(0), 1, Err(Refusal::NotConsoleSession)),
            (Access::Observe, None, 1, Err(Refusal::NotConsoleSession)),
            (Access::Manage, None, 1, Err(Refusal::NotConsoleSession)),
        ];
        for (access, client, required, expected) in cases {
            assert_eq!(
                authorize(access, client, required),
                expected,
                "{access:?} from {client:?} needing {required}"
            );
        }
    }

    #[test]
    fn nobody_is_admitted_while_no_session_is_attached_to_the_console() {
        for access in [Access::Observe, Access::Manage] {
            assert_eq!(
                authorize(access, Some(NO_CONSOLE_SESSION), NO_CONSOLE_SESSION),
                Err(Refusal::NotConsoleSession)
            );
        }
    }

    #[test]
    fn clients_trust_only_a_pipe_served_from_the_service_session() {
        let cases = [(Some(0), true), (Some(1), false), (Some(5), false), (None, false)];
        for (server, expected) in cases {
            assert_eq!(trusts_server(server), expected, "{server:?}");
        }
    }

    #[test]
    fn busy_pipes_are_retried_for_a_while_and_other_failures_are_not() {
        let busy = io::Error::from_raw_os_error(ERROR_PIPE_BUSY);
        let missing = io::Error::from_raw_os_error(2);
        let cases = [
            (&busy, Duration::ZERO, Some(BUSY_RETRY_DELAY)),
            (
                &busy,
                BUSY_WAIT_LIMIT.saturating_sub(BUSY_RETRY_DELAY),
                Some(BUSY_RETRY_DELAY),
            ),
            (&busy, BUSY_WAIT_LIMIT, None),
            (&missing, Duration::ZERO, None),
        ];
        for (error, waited, expected) in cases {
            assert_eq!(busy_retry(error, waited), expected, "{error} after {waited:?}");
        }
    }

    #[test]
    fn a_client_that_left_before_being_accepted_is_skipped_rather_than_fatal() {
        assert!(client_vanished(&io::Error::from_raw_os_error(ERROR_NO_DATA)));
        assert!(!client_vanished(&io::Error::from_raw_os_error(ERROR_PIPE_BUSY)));
        assert!(!client_vanished(&io::Error::from(io::ErrorKind::BrokenPipe)));
    }
}
