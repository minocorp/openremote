use std::fmt;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Redacted<T>(pub(crate) T);

impl<T: AsRef<[u8]>> fmt::Debug for Redacted<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<{} bytes>", self.0.as_ref().len())
    }
}

impl<T: AsRef<[u8]>> fmt::Display for Redacted<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacted_values_print_only_their_length() {
        let secret = Redacted("hunter2 typed on the host");
        assert_eq!(format!("{secret:?}"), "<25 bytes>");
        assert_eq!(secret.to_string(), "<25 bytes>");
    }
}
