#![forbid(unsafe_code)]

#[cfg(any(windows, test))]
mod arrival;
mod command;
#[cfg(any(target_os = "linux", windows))]
mod error;
#[cfg(any(target_os = "linux", windows, test))]
mod indicator;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(windows, test))]
mod relay;
#[cfg(any(target_os = "linux", windows, test))]
mod serve;
#[cfg(any(windows, test))]
mod supervisor;
#[cfg(windows)]
mod windows;

use std::process::ExitCode;

#[cfg(target_os = "linux")]
use linux::run;
#[cfg(windows)]
use windows::run;

fn main() -> ExitCode {
    command::parse(std::env::args_os().skip(1)).map_or(ExitCode::from(command::USAGE), run)
}

#[cfg(not(any(target_os = "linux", windows)))]
fn run(_command: command::Command) -> ExitCode {
    ExitCode::FAILURE
}
