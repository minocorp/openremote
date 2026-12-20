use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, bail};

const OUTPUT: &str = "target/dist/windows";
const SCRATCH: &str = "target/xtask/windows";
const CRATES: [&str; 2] = ["openremote-hostd", "openremote-windows-bridge"];
const APP: &str = "apps/windows/App/OpenRemote.App.csproj";
const INSTALLER: &str = "apps/windows/Installer/Product.wxs";
const MISE: &str = "mise.toml";
const FIREWALL: &str = "WixToolset.Firewall.wixext";
const ACCEPTED_EULA: &str = "wix7";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Target {
    rust: &'static str,
    platform: &'static str,
    arch: &'static str,
}

impl Target {
    fn of(arch: &str) -> Result<Self> {
        match arch {
            "x86_64" => Ok(Self {
                rust: "x86_64-pc-windows-msvc",
                platform: "x64",
                arch: "x64",
            }),
            "aarch64" => Ok(Self {
                rust: "aarch64-pc-windows-msvc",
                platform: "ARM64",
                arch: "arm64",
            }),
            other => bail!("there is no Windows build for {other}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Build {
    target: Target,
    version: &'static str,
    native: PathBuf,
    app: PathBuf,
    msi: PathBuf,
}

impl Build {
    fn new(root: &Path, target: Target, version: &'static str) -> Self {
        Self {
            target,
            version,
            native: root.join("target").join(target.rust).join("release"),
            app: root.join(SCRATCH).join("app"),
            msi: root
                .join(OUTPUT)
                .join(format!("OpenRemote-{version}-{}.msi", target.arch)),
        }
    }

    fn cargo(&self) -> Vec<String> {
        let mut args = vec![
            "build".to_owned(),
            "--release".to_owned(),
            "--target".to_owned(),
            self.target.rust.to_owned(),
        ];
        for name in CRATES {
            args.extend(["-p".to_owned(), name.to_owned()]);
        }
        args
    }

    fn publish(&self) -> Vec<String> {
        vec![
            "publish".to_owned(),
            APP.to_owned(),
            "--configuration".to_owned(),
            "Release".to_owned(),
            format!("-p:Platform={}", self.target.platform),
            format!("-p:Version={}", self.version),
            format!("-p:OpenRemoteNativeDir={}", self.native.display()),
            "-p:RestoreLockedMode=true".to_owned(),
            "--output".to_owned(),
            self.app.display().to_string(),
        ]
    }

    fn extension(wix: &str) -> Vec<String> {
        vec![
            "extension".to_owned(),
            "add".to_owned(),
            "--global".to_owned(),
            format!("{FIREWALL}/{wix}"),
            "-acceptEula".to_owned(),
            ACCEPTED_EULA.to_owned(),
        ]
    }

    fn installer(&self, wix: &str) -> Vec<String> {
        vec![
            "build".to_owned(),
            INSTALLER.to_owned(),
            "-arch".to_owned(),
            self.target.arch.to_owned(),
            "-ext".to_owned(),
            format!("{FIREWALL}/{wix}"),
            "-d".to_owned(),
            format!("Version={}", self.version),
            "-bindpath".to_owned(),
            format!("app={}", self.app.display()),
            "-bindpath".to_owned(),
            format!("native={}", self.native.display()),
            "-o".to_owned(),
            self.msi.display().to_string(),
            "-acceptEula".to_owned(),
            ACCEPTED_EULA.to_owned(),
        ]
    }
}

pub(crate) fn run(root: &Path) -> Result<()> {
    if env::consts::OS != "windows" {
        bail!("cargo xtask windows builds on Windows");
    }
    let build = Build::new(root, Target::of(env::consts::ARCH)?, env!("CARGO_PKG_VERSION"));
    let wix = wix_version(&fs::read_to_string(root.join(MISE)).context("reading mise.toml")?)?;
    for dir in [&build.app, &root.join(OUTPUT)] {
        if dir.exists() {
            fs::remove_dir_all(dir)?;
        }
        fs::create_dir_all(dir)?;
    }
    tool(root, "cargo", &build.cargo())?;
    tool(root, "dotnet", &build.publish())?;
    tool(root, "wix", &Build::extension(&wix))?;
    tool(root, "wix", &build.installer(&wix))?;
    println!("xtask: wrote {}", build.msi.display());
    Ok(())
}

fn wix_version(mise: &str) -> Result<String> {
    let config: toml::Table = toml::from_str(mise).context("parsing mise.toml")?;
    config
        .get("tools")
        .and_then(|tools| tools.get("wix"))
        .and_then(toml::Value::as_str)
        .map(str::to_owned)
        .context("mise.toml does not pin wix")
}

fn tool(root: &Path, program: &str, args: &[String]) -> Result<()> {
    println!("xtask: {program} {}", args.join(" "));
    let status = Command::new(program)
        .args(args)
        .current_dir(root)
        .status()
        .with_context(|| format!("running {program}"))?;
    if !status.success() {
        bail!(
            "{program} {} failed with {status}",
            args.first().map_or("", String::as_str)
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build() -> Build {
        Build::new(Path::new("repo"), Target::of("x86_64").unwrap(), "0.1.0")
    }

    #[test]
    fn each_windows_architecture_has_its_rust_target_app_platform_and_installer_names() {
        let table = [
            ("x86_64", "x86_64-pc-windows-msvc", "x64", "x64"),
            ("aarch64", "aarch64-pc-windows-msvc", "ARM64", "arm64"),
        ];
        for (arch, rust, platform, installer) in table {
            assert_eq!(
                Target::of(arch).unwrap(),
                Target {
                    rust,
                    platform,
                    arch: installer
                }
            );
        }
        assert!(Target::of("x86").is_err());
    }

    #[test]
    fn cargo_builds_the_service_and_the_core_library_for_the_target() {
        assert_eq!(
            build().cargo(),
            [
                "build",
                "--release",
                "--target",
                "x86_64-pc-windows-msvc",
                "-p",
                "openremote-hostd",
                "-p",
                "openremote-windows-bridge"
            ]
        );
    }

    #[test]
    fn the_app_is_published_for_the_platform_with_the_workspace_version_and_the_core_library() {
        let args = build().publish();
        for expected in ["-p:Platform=x64", "-p:Version=0.1.0", "-p:RestoreLockedMode=true"] {
            assert!(args.iter().any(|arg| arg == expected), "{expected}");
        }
        let native = Path::new("repo")
            .join("target")
            .join("x86_64-pc-windows-msvc")
            .join("release");
        assert!(args.contains(&format!("-p:OpenRemoteNativeDir={}", native.display())));
    }

    #[test]
    fn the_installer_binds_the_published_app_and_the_native_build_and_names_the_msi_by_version() {
        let args = build().installer("7.0.1");
        let app = Path::new("repo").join(SCRATCH).join("app");
        let msi = Path::new("repo").join(OUTPUT).join("OpenRemote-0.1.0-x64.msi");
        for expected in [
            "WixToolset.Firewall.wixext/7.0.1".to_owned(),
            "Version=0.1.0".to_owned(),
            format!("app={}", app.display()),
            msi.display().to_string(),
        ] {
            assert!(args.contains(&expected), "{expected}");
        }
        assert_eq!(Build::extension("7.0.1")[3], "WixToolset.Firewall.wixext/7.0.1");
    }

    #[test]
    fn every_wix_command_accepts_the_wix_7_maintenance_fee_eula() {
        for args in [Build::extension("7.0.1"), build().installer("7.0.1")] {
            assert!(
                args.ends_with(&["-acceptEula".to_owned(), "wix7".to_owned()]),
                "{args:?}"
            );
        }
    }

    #[test]
    fn the_wix_version_comes_from_the_mise_pin() {
        assert_eq!(
            wix_version("[tools]\ndotnet = \"10.0.405\"\nwix = \"7.0.1\"\n").unwrap(),
            "7.0.1"
        );
        assert!(wix_version("[tools]\ndotnet = \"10.0.405\"\n").is_err());
        assert!(wix_version("not toml [").is_err());
    }
}
