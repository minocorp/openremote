use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};

pub(crate) const MAIN: &str = "openremote";
pub(crate) const SYSTEM: &str = "openremote-system";
const APP_ID: &str = "ai.minocorp.openremote";
const PACKAGING: &str = "apps/linux/packaging";
const ICON_PREFIX: &str = "openremote-";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) source: PathBuf,
    pub(crate) dest: String,
    pub(crate) mode: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Scripts {
    pub(crate) post_install: &'static str,
    pub(crate) pre_remove: &'static str,
    pub(crate) post_remove: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Package {
    pub(crate) name: &'static str,
    pub(crate) summary: &'static str,
    pub(crate) description: &'static str,
    pub(crate) files: Vec<Entry>,
    pub(crate) scripts: Scripts,
    pub(crate) binaries: bool,
}

const MAIN_SCRIPTS: Scripts = Scripts {
    post_install: "systemctl --global enable openremote-hostd.service >/dev/null 2>&1 || true\n",
    pre_remove: "systemctl --global disable openremote-hostd.service >/dev/null 2>&1 || true\n",
    post_remove: "",
};

const SYSTEM_SCRIPTS: Scripts = Scripts {
    post_install: concat!(
        "systemd-sysusers openremote-system.conf >/dev/null 2>&1 || true\n",
        "udevadm control --reload-rules >/dev/null 2>&1 || true\n",
        "udevadm trigger --subsystem-match=misc --sysname-match=uinput >/dev/null 2>&1 || true\n",
        "systemctl daemon-reload >/dev/null 2>&1 || true\n",
        "systemctl enable --now openremote-system.service >/dev/null 2>&1 || true\n",
    ),
    pre_remove: "systemctl disable --now openremote-system.service >/dev/null 2>&1 || true\n",
    post_remove: "systemctl daemon-reload >/dev/null 2>&1 || true\n",
};

pub(crate) fn packages(root: &Path, release: &Path) -> Result<Vec<Package>> {
    let packaging = root.join(PACKAGING);
    let mut main = vec![
        executable(release.join("openremote"), "/usr/bin/openremote"),
        executable(release.join("openremote-hostd"), "/usr/libexec/openremote-hostd"),
        data(
            packaging.join("systemd/user/openremote-hostd.service"),
            "/usr/lib/systemd/user/openremote-hostd.service",
        ),
        data(
            packaging.join(format!("{APP_ID}.desktop")),
            &format!("/usr/share/applications/{APP_ID}.desktop"),
        ),
        data(
            packaging.join(format!("{APP_ID}.metainfo.xml")),
            &format!("/usr/share/metainfo/{APP_ID}.metainfo.xml"),
        ),
        data(
            packaging.join(format!("dbus/{APP_ID}.service")),
            &format!("/usr/share/dbus-1/services/{APP_ID}.service"),
        ),
        data(
            packaging.join("generated/openremote.svg"),
            &format!("/usr/share/icons/hicolor/scalable/apps/{APP_ID}.svg"),
        ),
    ];
    main.extend(icons(&packaging.join("generated"))?);
    let system = vec![
        data(
            packaging.join("systemd/system/openremote-system.service"),
            "/usr/lib/systemd/system/openremote-system.service",
        ),
        data(
            packaging.join("systemd/sysusers/openremote-system.conf"),
            "/usr/lib/sysusers.d/openremote-system.conf",
        ),
        data(
            packaging.join("udev/70-openremote-uinput.rules"),
            "/usr/lib/udev/rules.d/70-openremote-uinput.rules",
        ),
        data(
            packaging.join(format!("polkit/{APP_ID}.policy")),
            &format!("/usr/share/polkit-1/actions/{APP_ID}.policy"),
        ),
    ];
    Ok(vec![
        Package {
            name: MAIN,
            summary: "Remote desktop over Tailscale",
            description: "See and control your computers over Tailscale, and let your other devices reach this one. Runs the host as a systemd user service.",
            files: main,
            scripts: MAIN_SCRIPTS,
            binaries: true,
        },
        Package {
            name: SYSTEM,
            summary: "OpenRemote system mode for machines without a desktop session",
            description: "Runs the OpenRemote host as a system service with KMS capture and uinput input, so the login screen can be reached.",
            files: system,
            scripts: SYSTEM_SCRIPTS,
            binaries: false,
        },
    ])
}

pub(crate) fn directories(files: &[Entry]) -> Vec<String> {
    let mut directories: Vec<String> = files
        .iter()
        .flat_map(|entry| {
            let path = Path::new(&entry.dest);
            path.ancestors()
                .skip(1)
                .filter(|ancestor| ancestor.as_os_str() != "/")
                .map(|ancestor| ancestor.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
        })
        .collect();
    directories.sort();
    directories.dedup();
    directories
}

fn icons(generated: &Path) -> Result<Vec<Entry>> {
    let mut sizes: Vec<u32> = fs::read_dir(generated)
        .with_context(|| format!("reading {}", generated.display()))?
        .filter_map(|entry| {
            let name = entry.ok()?.file_name().into_string().ok()?;
            name.strip_prefix(ICON_PREFIX)?.strip_suffix(".png")?.parse().ok()
        })
        .collect();
    sizes.sort_unstable();
    Ok(sizes
        .into_iter()
        .map(|size| {
            data(
                generated.join(format!("{ICON_PREFIX}{size}.png")),
                &format!("/usr/share/icons/hicolor/{size}x{size}/apps/{APP_ID}.png"),
            )
        })
        .collect())
}

fn executable(source: PathBuf, dest: &str) -> Entry {
    Entry {
        source,
        dest: dest.to_owned(),
        mode: 0o755,
    }
}

fn data(source: PathBuf, dest: &str) -> Entry {
    Entry {
        source,
        dest: dest.to_owned(),
        mode: 0o644,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .to_path_buf()
    }

    #[test]
    fn every_packaged_file_except_the_binaries_exists_in_the_repository() {
        let packages = packages(&root(), Path::new("/nonexistent/release")).unwrap();
        for package in &packages {
            for entry in &package.files {
                if !entry.source.starts_with("/nonexistent") {
                    assert!(entry.source.exists(), "{}", entry.source.display());
                }
            }
        }
    }

    #[test]
    fn the_app_package_carries_both_binaries_and_every_icon_size() {
        let packages = packages(&root(), Path::new("/release")).unwrap();
        let main = &packages[0];
        let dests: Vec<&str> = main.files.iter().map(|entry| entry.dest.as_str()).collect();
        assert!(dests.contains(&"/usr/bin/openremote"));
        assert!(dests.contains(&"/usr/libexec/openremote-hostd"));
        assert!(dests.contains(&"/usr/share/icons/hicolor/512x512/apps/ai.minocorp.openremote.png"));
        assert!(dests.contains(&"/usr/share/icons/hicolor/16x16/apps/ai.minocorp.openremote.png"));
        assert_eq!(main.files.iter().filter(|entry| entry.mode == 0o755).count(), 2);
    }

    #[test]
    fn system_mode_is_a_separate_package_with_the_system_unit() {
        let packages = packages(&root(), Path::new("/release")).unwrap();
        assert_eq!(packages[1].name, SYSTEM);
        assert!(
            packages[1]
                .files
                .iter()
                .any(|entry| entry.dest == "/usr/lib/systemd/system/openremote-system.service")
        );
        assert!(
            !packages[0]
                .files
                .iter()
                .any(|entry| entry.dest.contains("systemd/system/"))
        );
    }

    #[test]
    fn directories_list_every_parent_once_in_order() {
        let files = vec![
            data(PathBuf::from("a"), "/usr/share/b/c"),
            data(PathBuf::from("a"), "/usr/bin/d"),
        ];
        assert_eq!(
            directories(&files),
            vec!["/usr", "/usr/bin", "/usr/share", "/usr/share/b"]
        );
    }
}
