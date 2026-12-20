use std::{
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, bail};

use super::{Output, list, scratch};

pub(super) fn rust(root: &Path) -> Result<Output> {
    let proto = root.join("proto");
    let sources = ["wire/v1/wire.proto", "ipc/v1/ipc.proto", "ui/v1/ui.proto"]
        .map(|path| proto.join("openremote").join(path));
    let out = scratch(root, "proto-rust")?;
    prost_build::Config::new()
        .out_dir(&out)
        .disable_comments(["."])
        .bytes(["."])
        .compile_protos(&sources, &[&proto])
        .context("protoc failed; install the pinned tools with `mise install`")?;
    Ok(Output {
        dir: PathBuf::from("crates/proto/src/generated"),
        files: list(&out)?,
    })
}

const SHELL_SOURCES: [&str; 3] = [
    "openremote/ui/v1/ui.proto",
    "openremote/wire/v1/wire.proto",
    "openremote/ipc/v1/ipc.proto",
];

pub(super) fn swift(root: &Path) -> Result<Output> {
    shell(
        root,
        "swift",
        &["Visibility=Internal", "FileNaming=PathToUnderscores"],
        "apps/apple/Shared/Sources/Core/generated",
    )
}

pub(super) fn csharp(root: &Path) -> Result<Output> {
    shell(root, "csharp", &[], "apps/windows/App/generated/Proto")
}

fn shell(root: &Path, language: &str, options: &[&str], dir: &str) -> Result<Output> {
    let out = scratch(root, &format!("proto-{language}"))?;
    let status = Command::new("protoc")
        .arg("-I.")
        .arg(format!("--{language}_out={}", out.display()))
        .args(options.iter().map(|option| format!("--{language}_opt={option}")))
        .args(SHELL_SOURCES)
        .current_dir(root.join("proto"))
        .status()
        .context("running protoc; install the pinned tools with mise install")?;
    if !status.success() {
        bail!("protoc --{language}_out failed; install the pinned tools with mise install");
    }
    Ok(Output {
        dir: PathBuf::from(dir),
        files: list(&out)?,
    })
}
