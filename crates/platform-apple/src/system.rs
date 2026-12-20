use std::{ffi::CString, io, thread};

pub fn monotonic_us() -> u64 {
    uptime_raw_ns() / 1_000
}

pub(crate) fn spawn_interactive<F, T>(name: &str, work: F) -> io::Result<thread::JoinHandle<T>>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    thread::Builder::new().name(name.to_owned()).spawn(move || {
        raise_current_thread_to_user_interactive();
        work()
    })
}

pub(crate) fn raise_current_thread_to_user_interactive() {
    let status =
        unsafe { libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE, 0) };
    if status != 0 {
        tracing::warn!(status, "could not raise thread QoS to user-interactive");
    }
}

pub(crate) fn probe_key() -> String {
    let chip = sysctl_string("machdep.cpu.brand_string").or_else(|| sysctl_string("hw.machine"));
    let build = sysctl_string("kern.osversion");
    format!(
        "{} / {}",
        chip.as_deref().unwrap_or("unknown chip"),
        build.as_deref().unwrap_or("unknown build")
    )
}

fn uptime_raw_ns() -> u64 {
    let mut now = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    let status = unsafe { libc::clock_gettime(libc::CLOCK_UPTIME_RAW, &raw mut now) };
    if status != 0 {
        return 0;
    }
    u64::try_from(now.tv_sec).unwrap_or(0) * 1_000_000_000 + u64::try_from(now.tv_nsec).unwrap_or(0)
}

fn sysctl_string(name: &str) -> Option<String> {
    let name = CString::new(name).ok()?;
    let mut length = 0usize;
    sysctl_by_name_into(&name, None, &mut length)?;
    let mut buffer = vec![0u8; length];
    sysctl_by_name_into(&name, Some(&mut buffer), &mut length)?;
    buffer.truncate(length);
    let text = String::from_utf8(buffer).ok()?;
    let text = text.trim_end_matches('\0').trim();
    (!text.is_empty()).then(|| text.to_owned())
}

fn sysctl_by_name_into(name: &CString, buffer: Option<&mut [u8]>, length: &mut usize) -> Option<()> {
    let pointer = buffer.map_or(std::ptr::null_mut(), |buffer| buffer.as_mut_ptr().cast());
    let status = unsafe { libc::sysctlbyname(name.as_ptr(), pointer, length, std::ptr::null_mut(), 0) };
    (status == 0).then_some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_monotonic_clock_never_goes_backwards() {
        let first = monotonic_us();
        let second = monotonic_us();
        assert!(first > 0);
        assert!(second >= first);
    }

    #[test]
    fn the_probe_key_names_a_chip_and_an_os_build() {
        let key = probe_key();
        let (chip, build) = key.split_once(" / ").unwrap();
        assert!(!chip.is_empty() && chip != "unknown chip");
        assert!(!build.is_empty() && build != "unknown build");
    }
}
