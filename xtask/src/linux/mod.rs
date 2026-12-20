mod archive;
mod deb;
mod elf;
mod manifest;
mod pkgbuild;
mod rpm;

use std::{
    collections::BTreeSet,
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, bail};

const OUTPUT: &str = "target/dist/linux";
const SCRATCH: &str = "target/xtask/linux";
const CRATES: [&str; 2] = ["openremote-linux", "openremote-hostd"];
const RELEASE: &str = "1";
const LICENSE: &str = "Apache-2.0";
const HOMEPAGE: &str = "https://minocorp.io/openremote";
const MAINTAINER: &str = "minocorp <openremote@minocorp.io>";
const SOURCE_DATE_EPOCH: &str = "SOURCE_DATE_EPOCH";
const STRIP: &str = "CARGO_PROFILE_RELEASE_STRIP";
const STRIP_DEBUGINFO: &str = "debuginfo";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Target {
    deb: &'static str,
    rpm: &'static str,
    pacman: &'static str,
}

impl Target {
    pub(crate) fn of(arch: &str) -> Result<Self> {
        match arch {
            "x86_64" => Ok(Self {
                deb: "amd64",
                rpm: "x86_64",
                pacman: "x86_64",
            }),
            "aarch64" => Ok(Self {
                deb: "arm64",
                rpm: "aarch64",
                pacman: "aarch64",
            }),
            other => bail!("there are no Linux packages for {other}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Build {
    output: PathBuf,
    version: &'static str,
    target: Target,
    epoch: u64,
}

impl Build {
    fn full_version(&self) -> String {
        format!("{}-{RELEASE}", self.version)
    }
}

pub(crate) fn run(root: &Path) -> Result<()> {
    if env::consts::OS != "linux" {
        bail!("cargo xtask linux builds on Linux");
    }
    let build = Build {
        output: root.join(OUTPUT),
        version: env!("CARGO_PKG_VERSION"),
        target: Target::of(env::consts::ARCH)?,
        epoch: source_date_epoch()?,
    };
    compile(root)?;
    for dir in [&build.output, &root.join(SCRATCH)] {
        if dir.exists() {
            fs::remove_dir_all(dir)?;
        }
        fs::create_dir_all(dir)?;
    }
    let packages = manifest::packages(root, &root.join("target/release"))?;
    let binaries: Vec<PathBuf> = packages
        .iter()
        .filter(|package| package.binaries)
        .flat_map(|package| &package.files)
        .filter(|entry| entry.mode == 0o755)
        .map(|entry| entry.source.clone())
        .collect();
    let depends = deb::app_depends(&deb::shared_library_depends(&root.join(SCRATCH), &binaries)?);
    let sonames = elf::needed(&binaries)?;
    for package in &packages {
        let (depends, sonames) = if package.binaries {
            (depends.clone(), sonames.clone())
        } else {
            (
                format!("{} (= {})", manifest::MAIN, build.full_version()),
                BTreeSet::default(),
            )
        };
        println!(
            "xtask: wrote {}",
            deb::write(&build, package, &depends)?.display()
        );
        println!(
            "xtask: wrote {}",
            rpm::write(&build, package, &sonames)?.display()
        );
    }
    for path in pkgbuild::write(&build, &packages)? {
        println!("xtask: wrote {}", path.display());
    }
    Ok(())
}

fn compile(root: &Path) -> Result<()> {
    let mut command = Command::new("cargo");
    command
        .args(["build", "--release"])
        .env(STRIP, STRIP_DEBUGINFO)
        .current_dir(root);
    for name in CRATES {
        command.args(["-p", name]);
    }
    println!("xtask: cargo build --release -p {}", CRATES.join(" -p "));
    let status = command.status().context("running cargo")?;
    if !status.success() {
        bail!("building the Linux binaries failed");
    }
    Ok(())
}

fn source_date_epoch() -> Result<u64> {
    match env::var(SOURCE_DATE_EPOCH) {
        Ok(value) => value
            .parse()
            .with_context(|| format!("{SOURCE_DATE_EPOCH} is not a number of seconds")),
        Err(_) => Ok(0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_cpu_has_its_name_in_every_package_format() {
        assert_eq!(
            Target::of("x86_64").unwrap(),
            Target {
                deb: "amd64",
                rpm: "x86_64",
                pacman: "x86_64"
            }
        );
        assert_eq!(Target::of("aarch64").unwrap().deb, "arm64");
        assert!(Target::of("riscv64").is_err());
    }

    #[test]
    fn package_versions_carry_the_release() {
        let build = Build {
            output: PathBuf::new(),
            version: "0.1.0",
            target: Target::of("x86_64").unwrap(),
            epoch: 0,
        };
        assert_eq!(build.full_version(), "0.1.0-1");
    }
}
