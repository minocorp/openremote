#![forbid(unsafe_code)]
#![allow(clippy::print_stderr, clippy::print_stdout)]

mod apple;
mod check;
mod check_strings;
mod generate;
mod layers;
mod linux;
mod windows;

use std::{
    env,
    path::{Path, PathBuf},
    process::ExitCode,
};

use anyhow::{Result, bail};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("xtask: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let root = workspace_root();
    let args: Vec<String> = env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["gen"] => generate::run(&root, generate::Mode::Write),
        ["gen", "--check"] => generate::run(&root, generate::Mode::Check),
        ["check-layers"] => layers::run(&root),
        ["check-strings"] => check_strings::run(&root),
        ["check"] => check::run(&root),
        ["apple"] => apple::run(&root),
        ["linux"] => linux::run(&root),
        ["windows"] => windows::run(&root),
        _ => {
            bail!(
                "usage: cargo xtask <gen [--check] | check-layers | check-strings | check | apple | linux | windows>"
            )
        }
    }
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}
