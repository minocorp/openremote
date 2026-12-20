mod agent;
mod agents;
mod logging;
mod service;

use std::process::ExitCode;

use crate::command::{Command, USAGE};

pub(crate) fn run(command: Command) -> ExitCode {
    match command {
        Command::Service => service::run(),
        Command::Agent => agent::run(),
        Command::UserDaemon | Command::SystemDaemon => ExitCode::from(USAGE),
    }
}
