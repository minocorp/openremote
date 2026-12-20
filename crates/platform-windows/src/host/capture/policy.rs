const E_ACCESSDENIED: u32 = 0x8007_0005;
const DXGI_ERROR_UNSUPPORTED: u32 = 0x887a_0004;
const DXGI_ERROR_NOT_CURRENTLY_AVAILABLE: u32 = 0x887a_0022;
const DXGI_ERROR_ACCESS_LOST: u32 = 0x887a_0026;
const DXGI_ERROR_SESSION_DISCONNECTED: u32 = 0x887a_0028;
pub(crate) const DUPLICATION_ATTEMPTS: u32 = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AfterDuplicationFailed {
    RetryDuplication,
    UseGraphicsCapture,
}

pub(crate) const fn after_duplication_failed(code: i32, attempts: u32) -> AfterDuplicationFailed {
    match code.cast_unsigned() {
        E_ACCESSDENIED
        | DXGI_ERROR_NOT_CURRENTLY_AVAILABLE
        | DXGI_ERROR_ACCESS_LOST
        | DXGI_ERROR_SESSION_DISCONNECTED
            if attempts < DUPLICATION_ATTEMPTS =>
        {
            AfterDuplicationFailed::RetryDuplication
        }
        _ => AfterDuplicationFailed::UseGraphicsCapture,
    }
}

pub(crate) const fn is_access_lost(code: i32) -> bool {
    code.cast_unsigned() == DXGI_ERROR_ACCESS_LOST
}

pub(crate) const fn is_unsupported(code: i32) -> bool {
    code.cast_unsigned() == DXGI_ERROR_UNSUPPORTED
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transient_duplication_failures_are_retried_before_falling_back() {
        let transient = [
            E_ACCESSDENIED,
            DXGI_ERROR_NOT_CURRENTLY_AVAILABLE,
            DXGI_ERROR_ACCESS_LOST,
            DXGI_ERROR_SESSION_DISCONNECTED,
        ];
        for code in transient {
            let code = code.cast_signed();
            assert_eq!(
                after_duplication_failed(code, 0),
                AfterDuplicationFailed::RetryDuplication
            );
            assert_eq!(
                after_duplication_failed(code, DUPLICATION_ATTEMPTS - 1),
                AfterDuplicationFailed::RetryDuplication
            );
            assert_eq!(
                after_duplication_failed(code, DUPLICATION_ATTEMPTS),
                AfterDuplicationFailed::UseGraphicsCapture
            );
        }
    }

    #[test]
    fn unsupported_or_unknown_duplication_failures_fall_back_at_once() {
        for code in [DXGI_ERROR_UNSUPPORTED, 0x8000_4005] {
            assert_eq!(
                after_duplication_failed(code.cast_signed(), 0),
                AfterDuplicationFailed::UseGraphicsCapture
            );
        }
        assert!(is_unsupported(DXGI_ERROR_UNSUPPORTED.cast_signed()));
    }

    #[test]
    fn only_access_lost_asks_for_the_duplication_to_be_recreated() {
        assert!(is_access_lost(DXGI_ERROR_ACCESS_LOST.cast_signed()));
        assert!(!is_access_lost(E_ACCESSDENIED.cast_signed()));
    }
}
