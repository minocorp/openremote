use openremote_auth::BiometricError;

const SUCCESS: i32 = 0;
const NOT_FOUND: i32 = 2;
const USER_CANCELED: i32 = 3;
const USER_PREFERS_PASSWORD: i32 = 4;
const SECURITY_DEVICE_LOCKED: i32 = 6;

pub(crate) fn outcome(status: i32) -> Result<(), BiometricError> {
    match status {
        SUCCESS => Ok(()),
        USER_CANCELED | USER_PREFERS_PASSWORD => Err(BiometricError::Canceled),
        NOT_FOUND | SECURITY_DEVICE_LOCKED => Err(BiometricError::Unavailable),
        other => Err(BiometricError::Failed(format!(
            "Windows Hello returned status {other}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(result: &Result<(), BiometricError>) -> &'static str {
        match result {
            Ok(()) => "ok",
            Err(BiometricError::Canceled) => "canceled",
            Err(BiometricError::Unavailable) => "unavailable",
            Err(BiometricError::Failed(_)) => "failed",
        }
    }

    #[test]
    fn key_credential_statuses_become_biometric_outcomes() {
        let cases = [
            (0, "ok"),
            (1, "failed"),
            (2, "unavailable"),
            (3, "canceled"),
            (4, "canceled"),
            (5, "failed"),
            (6, "unavailable"),
        ];
        for (status, expected) in cases {
            assert_eq!(kind(&outcome(status)), expected, "status {status}");
        }
    }

    #[test]
    fn an_unexpected_status_is_reported_with_its_number() {
        let Err(BiometricError::Failed(text)) = outcome(1) else {
            panic!("status 1 should fail");
        };
        assert_eq!(text, "Windows Hello returned status 1");
    }
}
