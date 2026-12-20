use std::{path::Path, process::Command};

use anyhow::{Context, Result, bail};

use crate::{check_strings, generate, layers};

pub(crate) fn run(root: &Path) -> Result<()> {
    cargo(root, &["fmt", "--all", "--check"])?;
    cargo(
        root,
        &["clippy", "--workspace", "--all-targets", "--", "-D", "warnings"],
    )?;
    cargo(root, &["test", "--workspace", "--quiet"])?;
    generate::run(root, generate::Mode::Check)?;
    layers::run(root)?;
    check_strings::run(root)?;
    tool(root, "buf", &["lint"], "proto")?;
    tool(root, "cargo", &["deny", "--log-level", "error", "check"], ".")?;
    Ok(())
}

fn cargo(root: &Path, args: &[&str]) -> Result<()> {
    tool(root, "cargo", args, ".")
}

fn tool(root: &Path, program: &str, args: &[&str], dir: &str) -> Result<()> {
    println!("xtask: {program} {}", args.join(" "));
    let status = Command::new(program)
        .args(args)
        .current_dir(root.join(dir))
        .status()
        .with_context(|| format!("running {program}; install the pinned tools with `mise install`"))?;
    if !status.success() {
        bail!("{program} {} failed", args.join(" "));
    }
    Ok(())
}
