#[cfg(windows)]
mod descriptor;
mod sddl;

#[cfg(windows)]
pub(crate) use self::descriptor::SecurityDescriptor;
#[cfg(windows)]
pub(crate) use self::sddl::{AGENT_PIPE_SDDL, APP_PIPE_SDDL, HOST_KEY_FILE_SDDL};
