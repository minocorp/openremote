use openremote_media::CallError;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WindowsError {
    #[error("{call} failed with {code:#010x}")]
    Os { call: &'static str, code: i32 },
    #[error("{0} is not supported on this device")]
    Unsupported(&'static str),
    #[error("{0} is unavailable")]
    Unavailable(&'static str),
    #[error("timed out waiting for {0}")]
    TimedOut(&'static str),
    #[error("access to {0} was denied")]
    AccessDenied(&'static str),
    #[error("the bitstream is malformed")]
    Bitstream,
}

#[cfg(any(windows, test))]
const DEVICE_LOST: [u32; 4] = [0x887A_0005, 0x887A_0006, 0x887A_0007, 0x887A_0020];

#[cfg(any(windows, test))]
impl WindowsError {
    pub(crate) fn device_lost(&self) -> bool {
        matches!(self, Self::Os { code, .. } if DEVICE_LOST.contains(&code.cast_unsigned()))
    }
}

impl From<WindowsError> for CallError {
    fn from(error: WindowsError) -> Self {
        match error {
            WindowsError::Unsupported(_) => Self::Unsupported,
            WindowsError::AccessDenied(_) => Self::PermissionDenied,
            WindowsError::TimedOut(_) => Self::TimedOut,
            other => Self::Failed(other.to_string()),
        }
    }
}

#[cfg(windows)]
pub(crate) trait OsContext<T> {
    fn os(self, call: &'static str) -> Result<T, WindowsError>;
}

#[cfg(windows)]
impl<T> OsContext<T> for windows_core::Result<T> {
    fn os(self, call: &'static str) -> Result<T, WindowsError> {
        self.map_err(|error| WindowsError::Os {
            call,
            code: error.code().0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_map_onto_the_call_errors_the_core_understands() {
        let cases = [
            (WindowsError::Unsupported("HEVC 4:4:4"), CallError::Unsupported),
            (
                WindowsError::AccessDenied("the clipboard"),
                CallError::PermissionDenied,
            ),
            (WindowsError::TimedOut("the encoder"), CallError::TimedOut),
            (
                WindowsError::Os {
                    call: "SendInput",
                    code: 5,
                },
                CallError::Failed("SendInput failed with 0x00000005".to_owned()),
            ),
            (
                WindowsError::Bitstream,
                CallError::Failed("the bitstream is malformed".to_owned()),
            ),
        ];
        for (error, expected) in cases {
            assert_eq!(CallError::from(error.clone()), expected, "{error:?}");
        }
    }

    #[test]
    fn a_removed_hung_reset_or_broken_device_is_lost_and_other_failures_are_not() {
        let os = |code: u32| WindowsError::Os {
            call: "IDXGISwapChain::Present",
            code: code.cast_signed(),
        };
        let cases = [
            (os(0x887A_0005), true),
            (os(0x887A_0006), true),
            (os(0x887A_0007), true),
            (os(0x887A_0020), true),
            (os(0x887A_0001), false),
            (os(0x8007_000E), false),
            (WindowsError::TimedOut("the GPU"), false),
            (WindowsError::Bitstream, false),
        ];
        for (error, lost) in cases {
            assert_eq!(error.device_lost(), lost, "{error:?}");
        }
    }
}
