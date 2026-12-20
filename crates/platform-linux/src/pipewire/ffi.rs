#![allow(unsafe_code)]

use std::os::fd::{BorrowedFd, OwnedFd, RawFd};

pub(super) fn duplicate(fd: RawFd) -> Option<OwnedFd> {
    if fd < 0 {
        return None;
    }
    let borrowed = unsafe { BorrowedFd::borrow_raw(fd) };
    borrowed.try_clone_to_owned().ok()
}

#[cfg(test)]
mod tests {
    use std::{io::Read, os::fd::AsRawFd};

    use super::*;

    #[test]
    fn a_duplicated_descriptor_outlives_the_original() {
        let (mut reader, writer) = std::io::pipe().unwrap();
        let duplicate = duplicate(writer.as_raw_fd()).unwrap();
        drop(writer);
        let mut writer = std::fs::File::from(duplicate);
        std::io::Write::write_all(&mut writer, b"x").unwrap();
        drop(writer);
        let mut text = String::new();
        reader.read_to_string(&mut text).unwrap();
        assert_eq!(text, "x");
    }

    #[test]
    fn a_negative_descriptor_is_refused() {
        assert!(duplicate(-1).is_none());
    }
}
