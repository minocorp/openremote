#![allow(unsafe_code)]

use std::{io, os::fd::BorrowedFd, ptr};

use rustix::mm::{MapFlags, ProtFlags, mmap, munmap};

pub(super) fn read_dmabuf(fd: BorrowedFd<'_>, length: usize) -> io::Result<Vec<u8>> {
    let mapping = unsafe { mmap(ptr::null_mut(), length, ProtFlags::READ, MapFlags::SHARED, fd, 0) }
        .map_err(io::Error::from)?;
    let bytes = unsafe { std::slice::from_raw_parts(mapping.cast::<u8>(), length) }.to_vec();
    unsafe { munmap(mapping, length) }.map_err(io::Error::from)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use std::{fs::File, io::Write, os::fd::AsFd};

    use super::*;

    #[test]
    fn a_mapped_file_is_copied_out() {
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(&[1, 2, 3, 4, 5, 6, 7, 8]).unwrap();
        assert_eq!(
            read_dmabuf(file.as_fd(), 8).unwrap(),
            vec![1, 2, 3, 4, 5, 6, 7, 8]
        );
    }

    #[test]
    fn a_descriptor_that_cannot_be_mapped_is_an_error() {
        let device = File::open("/dev/null").unwrap();
        assert!(read_dmabuf(device.as_fd(), 16).is_err());
    }
}
