use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

use openremote_media::DisplayMode;
use serde::Deserialize;

use crate::error::LinuxError;

const SWAY_MAGIC: &[u8; 6] = b"i3-ipc";
const SWAY_HEADER_LEN: usize = 14;
const SWAY_RUN_COMMAND: u32 = 0;
const SWAY_GET_OUTPUTS: u32 = 3;
const MAX_REPLY_LEN: usize = 1 << 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Compositor {
    Sway { socket: PathBuf },
    Hyprland { socket: PathBuf },
}

#[derive(Deserialize)]
struct Named {
    name: String,
}

#[derive(Deserialize)]
struct SwayAnswer {
    success: bool,
}

pub(crate) fn detect(env: impl Fn(&str) -> Option<String>) -> Option<Compositor> {
    if let Some(socket) = env("SWAYSOCK").filter(|path| !path.is_empty()) {
        return Some(Compositor::Sway {
            socket: socket.into(),
        });
    }
    let runtime = env("XDG_RUNTIME_DIR").filter(|path| !path.is_empty())?;
    let instance = env("HYPRLAND_INSTANCE_SIGNATURE").filter(|name| !name.is_empty())?;
    Some(Compositor::Hyprland {
        socket: PathBuf::from(runtime)
            .join("hypr")
            .join(instance)
            .join(".socket.sock"),
    })
}

pub(crate) fn sway_frame(kind: u32, payload: &str) -> Vec<u8> {
    let length = u32::try_from(payload.len()).unwrap_or(u32::MAX);
    let mut frame = Vec::with_capacity(SWAY_HEADER_LEN + payload.len());
    frame.extend_from_slice(SWAY_MAGIC);
    frame.extend_from_slice(&length.to_ne_bytes());
    frame.extend_from_slice(&kind.to_ne_bytes());
    frame.extend_from_slice(payload.as_bytes());
    frame
}

pub(crate) fn sway_payload_len(header: &[u8; SWAY_HEADER_LEN]) -> Option<usize> {
    let (magic, rest) = header.split_at(SWAY_MAGIC.len());
    if magic != SWAY_MAGIC {
        return None;
    }
    let length = u32::from_ne_bytes(rest[..4].try_into().ok()?);
    usize::try_from(length)
        .ok()
        .filter(|&length| length <= MAX_REPLY_LEN)
}

pub(crate) fn output_names(json: &str) -> Vec<String> {
    let outputs: Vec<Named> = serde_json::from_str(json).unwrap_or_default();
    outputs.into_iter().map(|output| output.name).collect()
}

pub(crate) fn appeared(before: &[String], after: &[String]) -> Option<String> {
    after.iter().find(|name| !before.contains(name)).cloned()
}

pub(crate) fn sway_succeeded(json: &str) -> bool {
    serde_json::from_str::<Vec<SwayAnswer>>(json)
        .is_ok_and(|answers| !answers.is_empty() && answers.iter().all(|answer| answer.success))
}

fn hertz(mode: DisplayMode) -> String {
    if mode.refresh_millihz == 0 {
        String::new()
    } else {
        format!("@{:.3}Hz", f64::from(mode.refresh_millihz) / 1000.0)
    }
}

fn scale(mode: DisplayMode) -> f64 {
    if mode.scale_milli == 0 {
        1.0
    } else {
        f64::from(mode.scale_milli) / 1000.0
    }
}

pub(crate) fn sway_mode_command(name: &str, mode: DisplayMode) -> String {
    format!(
        "output {name} mode --custom {}x{}{}; output {name} scale {}",
        mode.pixel_size.w,
        mode.pixel_size.h,
        hertz(mode),
        scale(mode)
    )
}

pub(crate) fn hyprland_mode_command(name: &str, mode: DisplayMode) -> String {
    format!(
        "keyword monitor {name},{}x{}{},auto,{}",
        mode.pixel_size.w,
        mode.pixel_size.h,
        hertz(mode),
        scale(mode)
    )
}

impl Compositor {
    pub(crate) fn from_env() -> Option<Self> {
        detect(|key| std::env::var(key).ok())
    }

    pub(crate) fn outputs(&self) -> Result<Vec<String>, LinuxError> {
        let json = match self {
            Self::Sway { socket } => sway_exchange(socket, SWAY_GET_OUTPUTS, "")?,
            Self::Hyprland { socket } => hyprland_exchange(socket, "j/monitors")?,
        };
        Ok(output_names(&json))
    }

    pub(crate) fn create_headless(&self) -> Result<(), LinuxError> {
        match self {
            Self::Sway { socket } => sway_run(socket, "create_output"),
            Self::Hyprland { socket } => hyprland_run(socket, "output create headless"),
        }
    }

    pub(crate) fn set_mode(&self, name: &str, mode: DisplayMode) -> Result<(), LinuxError> {
        match self {
            Self::Sway { socket } => sway_run(socket, &sway_mode_command(name, mode)),
            Self::Hyprland { socket } => hyprland_run(socket, &hyprland_mode_command(name, mode)),
        }
    }

    pub(crate) fn remove(&self, name: &str) -> Result<(), LinuxError> {
        match self {
            Self::Sway { socket } => sway_run(socket, &format!("output {name} unplug")),
            Self::Hyprland { socket } => hyprland_run(socket, &format!("output remove {name}")),
        }
    }
}

fn sway_exchange(socket: &Path, kind: u32, payload: &str) -> Result<String, LinuxError> {
    let mut stream = UnixStream::connect(socket)?;
    stream.write_all(&sway_frame(kind, payload))?;
    let mut header = [0u8; SWAY_HEADER_LEN];
    stream.read_exact(&mut header)?;
    let length =
        sway_payload_len(&header).ok_or_else(|| LinuxError::failed("the sway socket", "bad reply header"))?;
    let mut body = vec![0u8; length];
    stream.read_exact(&mut body)?;
    Ok(String::from_utf8_lossy(&body).into_owned())
}

fn sway_run(socket: &Path, command: &str) -> Result<(), LinuxError> {
    let answer = sway_exchange(socket, SWAY_RUN_COMMAND, command)?;
    if sway_succeeded(&answer) {
        Ok(())
    } else {
        Err(LinuxError::failed("a sway command", answer))
    }
}

fn hyprland_exchange(socket: &Path, command: &str) -> Result<String, LinuxError> {
    let mut stream = UnixStream::connect(socket)?;
    stream.write_all(command.as_bytes())?;
    let mut answer = String::new();
    stream.take(MAX_REPLY_LEN as u64).read_to_string(&mut answer)?;
    Ok(answer)
}

fn hyprland_run(socket: &Path, command: &str) -> Result<(), LinuxError> {
    let answer = hyprland_exchange(socket, command)?;
    if answer.trim() == "ok" {
        Ok(())
    } else {
        Err(LinuxError::failed("a Hyprland command", answer))
    }
}

#[cfg(test)]
mod tests {
    use openremote_media::Size;

    use super::*;

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |key| {
            pairs
                .iter()
                .find(|(name, _)| *name == key)
                .map(|(_, value)| (*value).to_owned())
        }
    }

    fn mode(w: u32, h: u32, millihz: u32, scale_milli: u32) -> DisplayMode {
        DisplayMode {
            pixel_size: Size::new(w, h),
            scale_milli,
            refresh_millihz: millihz,
        }
    }

    #[test]
    fn sway_is_found_through_its_socket_variable() {
        assert_eq!(
            detect(env(&[("SWAYSOCK", "/run/user/1000/sway.sock")])),
            Some(Compositor::Sway {
                socket: "/run/user/1000/sway.sock".into()
            })
        );
    }

    #[test]
    fn hyprland_is_found_through_its_instance_signature() {
        assert_eq!(
            detect(env(&[
                ("XDG_RUNTIME_DIR", "/run/user/1000"),
                ("HYPRLAND_INSTANCE_SIGNATURE", "abc_123")
            ])),
            Some(Compositor::Hyprland {
                socket: "/run/user/1000/hypr/abc_123/.socket.sock".into()
            })
        );
    }

    #[test]
    fn other_compositors_are_not_detected() {
        assert_eq!(detect(env(&[("XDG_RUNTIME_DIR", "/run/user/1000")])), None);
        assert_eq!(detect(env(&[("SWAYSOCK", "")])), None);
    }

    #[test]
    fn a_sway_frame_is_magic_length_type_and_payload() {
        let frame = sway_frame(SWAY_RUN_COMMAND, "create_output");
        assert_eq!(&frame[..6], b"i3-ipc");
        assert_eq!(
            u32::from_ne_bytes(frame[6..10].try_into().unwrap_or_default()),
            13
        );
        assert_eq!(
            u32::from_ne_bytes(frame[10..14].try_into().unwrap_or_default()),
            0
        );
        assert_eq!(&frame[14..], b"create_output");
    }

    #[test]
    fn a_sway_header_yields_the_payload_length_unless_it_is_foreign_or_huge() {
        let frame = sway_frame(SWAY_GET_OUTPUTS, "[]");
        let header: [u8; 14] = frame[..14].try_into().unwrap_or_default();
        assert_eq!(sway_payload_len(&header), Some(2));
        let mut foreign = header;
        foreign[0] = b'x';
        assert_eq!(sway_payload_len(&foreign), None);
        let mut huge = header;
        huge[6..10].copy_from_slice(&u32::MAX.to_ne_bytes());
        assert_eq!(sway_payload_len(&huge), None);
    }

    #[test]
    fn the_new_output_is_the_name_that_was_not_there_before() {
        let before = output_names(r#"[{"name":"eDP-1"}]"#);
        let after = output_names(r#"[{"name":"eDP-1"},{"name":"HEADLESS-1"}]"#);
        assert_eq!(appeared(&before, &after), Some("HEADLESS-1".to_owned()));
        assert_eq!(appeared(&after, &after), None);
        assert_eq!(output_names("not json"), Vec::<String>::new());
    }

    #[test]
    fn sway_answers_count_only_when_every_command_succeeded() {
        assert!(sway_succeeded(r#"[{"success":true},{"success":true}]"#));
        assert!(!sway_succeeded(
            r#"[{"success":true},{"success":false,"error":"x"}]"#
        ));
        assert!(!sway_succeeded("[]"));
        assert!(!sway_succeeded("oops"));
    }

    #[test]
    fn mode_commands_carry_size_refresh_and_scale() {
        assert_eq!(
            sway_mode_command("HEADLESS-1", mode(2560, 1440, 59_940, 1500)),
            "output HEADLESS-1 mode --custom 2560x1440@59.940Hz; output HEADLESS-1 scale 1.5"
        );
        assert_eq!(
            sway_mode_command("HEADLESS-1", mode(1280, 720, 0, 0)),
            "output HEADLESS-1 mode --custom 1280x720; output HEADLESS-1 scale 1"
        );
        assert_eq!(
            hyprland_mode_command("HEADLESS-2", mode(1920, 1080, 60_000, 2000)),
            "keyword monitor HEADLESS-2,1920x1080@60.000Hz,auto,2"
        );
    }
}
