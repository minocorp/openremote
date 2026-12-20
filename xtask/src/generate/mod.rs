mod ffi;
mod fixtures;
mod icon;
mod json;
mod proto;
mod shader;
pub(crate) mod strings;
mod tokens;

use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use anyhow::{Context, Result, bail};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    Write,
    Check,
}

pub(crate) struct Output {
    pub(crate) dir: PathBuf,
    pub(crate) files: BTreeMap<String, Vec<u8>>,
}

pub(crate) fn run(root: &Path, mode: Mode) -> Result<()> {
    let mut stale = Vec::new();
    sync_all(root, code(root)?, mode, &mut stale)?;
    if stale.is_empty() {
        sync_all(root, fixtures::states(root)?, mode, &mut stale)?;
    }
    if stale.is_empty() {
        return Ok(());
    }
    let list = stale
        .iter()
        .map(|path| format!("  {}", path.display()))
        .collect::<Vec<_>>()
        .join("\n");
    bail!("generated files are out of date; run `cargo xtask gen`:\n{list}");
}

fn code(root: &Path) -> Result<Vec<Output>> {
    let mut outputs = vec![
        proto::rust(root)?,
        proto::swift(root)?,
        proto::csharp(root)?,
        strings::rust(root)?,
        strings::apple(root)?,
        strings::apple_info_plist(root)?,
        strings::windows(root, "en")?,
        strings::windows(root, "ko")?,
        tokens::swift(root)?,
        tokens::xaml(root)?,
        tokens::rust(root)?,
        icon::apple_catalog(),
        icon::apple_icon(root)?,
        icon::windows(root)?,
        icon::linux(root)?,
        ffi::header(root)?,
    ];
    outputs.extend(shader::present(root)?);
    Ok(outputs)
}

fn sync_all(root: &Path, outputs: Vec<Output>, mode: Mode, stale: &mut Vec<PathBuf>) -> Result<()> {
    for output in &merge(outputs) {
        sync(root, output, mode, stale)?;
    }
    Ok(())
}

fn sync(root: &Path, output: &Output, mode: Mode, stale: &mut Vec<PathBuf>) -> Result<()> {
    let dir = root.join(&output.dir);
    let existing = list(&dir)?;
    for (name, content) in &output.files {
        if existing.get(name) == Some(content) {
            continue;
        }
        match mode {
            Mode::Write => {
                fs::create_dir_all(&dir)?;
                fs::write(dir.join(name), content)?;
            }
            Mode::Check => stale.push(output.dir.join(name)),
        }
    }
    for name in existing.keys().filter(|name| !output.files.contains_key(*name)) {
        match mode {
            Mode::Write => fs::remove_file(dir.join(name))?,
            Mode::Check => stale.push(output.dir.join(name)),
        }
    }
    Ok(())
}

pub(crate) fn list(dir: &Path) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut files = BTreeMap::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return Ok(files);
    };
    for entry in entries {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            let name = entry.file_name().to_string_lossy().into_owned();
            files.insert(name, fs::read(entry.path())?);
        }
    }
    Ok(files)
}

pub(crate) fn scratch(root: &Path, name: &str) -> Result<PathBuf> {
    let dir = root.join("target/xtask").join(name);
    if dir.exists() {
        fs::remove_dir_all(&dir)?;
    }
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn merge(outputs: Vec<Output>) -> Vec<Output> {
    let mut by_dir: BTreeMap<PathBuf, BTreeMap<String, Vec<u8>>> = BTreeMap::new();
    for output in outputs {
        by_dir.entry(output.dir).or_default().extend(output.files);
    }
    by_dir
        .into_iter()
        .map(|(dir, files)| Output { dir, files })
        .collect()
}

pub(crate) fn rustfmt(root: &Path, source: &str) -> Result<String> {
    let mut child = Command::new("rustfmt")
        .arg("--edition=2024")
        .arg("--config-path")
        .arg(root.join("rustfmt.toml"))
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .context("running rustfmt")?;
    child
        .stdin
        .take()
        .context("rustfmt has no stdin")?
        .write_all(source.as_bytes())?;
    let output = child.wait_with_output()?;
    if !output.status.success() {
        bail!("rustfmt rejected generated code");
    }
    Ok(String::from_utf8(output.stdout)?)
}
