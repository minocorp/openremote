use std::{fmt::Write, fs, path::PathBuf};

use anyhow::{Context, Result};
use sha2::{Digest, Sha256};

use super::{
    Build, HOMEPAGE, LICENSE, RELEASE,
    archive::{self, Item},
    manifest::{MAIN, Package, Scripts, directories},
};

const MAIN_DEPENDS: [&str; 6] = [
    "gtk4",
    "libadwaita",
    "librsvg",
    "pipewire",
    "ffmpeg",
    "vulkan-icd-loader",
];

pub(crate) fn write(build: &Build, packages: &[Package]) -> Result<Vec<PathBuf>> {
    let tarball = format!("openremote-{}-{}.tar.gz", build.version, build.target.pacman);
    let mut items = Vec::new();
    for package in packages {
        items.push(Item::Directory(package.name.to_owned()));
        items.extend(
            directories(&package.files)
                .into_iter()
                .map(|directory| Item::Directory(format!("{}{directory}", package.name))),
        );
        for entry in &package.files {
            items.push(Item::File {
                path: format!("{}{}", package.name, entry.dest),
                data: fs::read(&entry.source)
                    .with_context(|| format!("reading {}", entry.source.display()))?,
                mode: entry.mode,
            });
        }
    }
    let bytes = archive::tar_gz(&items, build.epoch)?;
    let mut written = vec![build.output.join(&tarball)];
    fs::write(&written[0], &bytes)?;
    let recipe = build.output.join("PKGBUILD");
    fs::write(
        &recipe,
        pkgbuild(build, packages, &tarball, &hex(&Sha256::digest(&bytes))),
    )?;
    written.push(recipe);
    for package in packages {
        let path = build.output.join(format!("{}.install", package.name));
        fs::write(&path, install(package.scripts))?;
        written.push(path);
    }
    Ok(written)
}

fn pkgbuild(build: &Build, packages: &[Package], tarball: &str, sha256: &str) -> String {
    let names: Vec<&str> = packages.iter().map(|package| package.name).collect();
    let mut text = format!(
        concat!(
            "pkgbase={main}\n",
            "pkgname=({names})\n",
            "pkgver={version}\n",
            "pkgrel={release}\n",
            "arch=({arch})\n",
            "url=\"{url}\"\n",
            "license=({license})\n",
            "source=(\"{tarball}\")\n",
            "sha256sums=('{sha256}')\n"
        ),
        main = MAIN,
        names = names.join(" "),
        version = build.version,
        release = RELEASE,
        arch = build.target.pacman,
        url = HOMEPAGE,
        license = LICENSE,
        tarball = tarball,
        sha256 = sha256,
    );
    for package in packages {
        let depends = if package.binaries {
            MAIN_DEPENDS.join(" ")
        } else {
            format!("\"{MAIN}=$pkgver\"")
        };
        write!(
            text,
            concat!(
                "\npackage_{name}() {{\n",
                "  pkgdesc=\"{summary}\"\n",
                "  depends=({depends})\n",
                "  install={name}.install\n",
                "  cp -a \"$srcdir/{name}/.\" \"$pkgdir/\"\n",
                "}}\n"
            ),
            name = package.name,
            summary = package.summary,
            depends = depends,
        )
        .ok();
    }
    text
}

fn install(scripts: Scripts) -> String {
    let mut text = String::new();
    for (function, body) in [
        ("post_install", scripts.post_install),
        ("post_upgrade", scripts.post_install),
        ("pre_remove", scripts.pre_remove),
        ("post_remove", scripts.post_remove),
    ] {
        if !body.is_empty() {
            write!(text, "{function}() {{\n{body}}}\n\n").ok();
        }
    }
    text
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        write!(text, "{byte:02x}").ok();
        text
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux::{Target, manifest::SYSTEM};

    fn package(name: &'static str, binaries: bool) -> Package {
        Package {
            name,
            summary: "Summary",
            description: "Description",
            files: Vec::new(),
            scripts: Scripts {
                post_install: "enable\n",
                pre_remove: "",
                post_remove: "",
            },
            binaries,
        }
    }

    #[test]
    fn the_recipe_splits_one_tree_into_both_packages() {
        let build = Build {
            output: PathBuf::from("/out"),
            version: "1.2.3",
            target: Target::of("aarch64").unwrap(),
            epoch: 0,
        };
        let text = pkgbuild(
            &build,
            &[package(MAIN, true), package(SYSTEM, false)],
            "openremote-1.2.3-aarch64.tar.gz",
            "abc",
        );
        assert!(text.contains("pkgname=(openremote openremote-system)\n"));
        assert!(text.contains("pkgver=1.2.3\npkgrel=1\narch=(aarch64)\n"));
        assert!(text.contains("sha256sums=('abc')\n"));
        assert!(text.contains("package_openremote() {\n"));
        assert!(text.contains("  depends=(gtk4 libadwaita librsvg pipewire ffmpeg vulkan-icd-loader)\n"));
        assert!(text.contains(
            "package_openremote-system() {\n  pkgdesc=\"Summary\"\n  depends=(\"openremote=$pkgver\")\n"
        ));
        assert!(text.contains("  cp -a \"$srcdir/openremote-system/.\" \"$pkgdir/\"\n"));
    }

    #[test]
    fn install_hooks_hold_only_the_scripts_that_exist() {
        assert_eq!(
            install(package(MAIN, true).scripts),
            "post_install() {\nenable\n}\n\npost_upgrade() {\nenable\n}\n\n"
        );
    }

    #[test]
    fn checksums_are_lowercase_hex() {
        assert_eq!(hex(&[0x00, 0xab, 0x10]), "00ab10");
    }
}
