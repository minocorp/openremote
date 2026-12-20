use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, bail};

use super::{
    Build, HOMEPAGE, MAINTAINER,
    archive::{self, Item},
    manifest::{Package, Scripts, directories},
};

const SHLIBS: &str = "shlibs:Depends=";
const RUNTIME_DEPENDS: [&str; 1] = ["librsvg2-common"];
const FAKE_CONTROL: &str = "Source: openremote\n\nPackage: openremote\nArchitecture: any\n";

pub(crate) fn write(build: &Build, package: &Package, depends: &str) -> Result<PathBuf> {
    let mut items: Vec<Item> = directories(&package.files)
        .into_iter()
        .map(|directory| Item::Directory(relative(&directory)))
        .collect();
    let mut size = 0;
    for entry in &package.files {
        let data = fs::read(&entry.source).with_context(|| format!("reading {}", entry.source.display()))?;
        size += u64::try_from(data.len())?;
        items.push(Item::File {
            path: relative(&entry.dest),
            data,
            mode: entry.mode,
        });
    }
    let control = control(package, build, depends, size.div_ceil(1024));
    let mut control_items = vec![Item::File {
        path: "control".to_owned(),
        data: control.into_bytes(),
        mode: 0o644,
    }];
    control_items.extend(scripts(package.scripts));
    let control_tar = archive::tar_gz(&control_items, build.epoch)?;
    let data_tar = archive::tar_gz(&items, build.epoch)?;
    let deb = archive::ar(
        &[
            ("debian-binary", b"2.0\n"),
            ("control.tar.gz", &control_tar),
            ("data.tar.gz", &data_tar),
        ],
        build.epoch,
    );
    let path = build.output.join(format!(
        "{}_{}_{}.deb",
        package.name,
        build.full_version(),
        build.target.deb
    ));
    fs::write(&path, deb)?;
    Ok(path)
}

pub(crate) fn app_depends(shared_libraries: &str) -> String {
    std::iter::once(shared_libraries)
        .chain(RUNTIME_DEPENDS)
        .collect::<Vec<_>>()
        .join(", ")
}

pub(crate) fn shared_library_depends(scratch: &Path, binaries: &[PathBuf]) -> Result<String> {
    let debian = scratch.join("debian");
    fs::create_dir_all(&debian)?;
    fs::write(debian.join("control"), FAKE_CONTROL)?;
    let finished = Command::new("dpkg-shlibdeps")
        .arg("-O")
        .args(binaries.iter().map(|binary| format!("-e{}", binary.display())))
        .current_dir(scratch)
        .output()
        .context("running dpkg-shlibdeps; install dpkg-dev")?;
    if !finished.status.success() {
        bail!(
            "dpkg-shlibdeps failed: {}",
            String::from_utf8_lossy(&finished.stderr)
        );
    }
    String::from_utf8(finished.stdout)?
        .lines()
        .find_map(|line| line.strip_prefix(SHLIBS))
        .map(str::to_owned)
        .context("dpkg-shlibdeps printed no shared library dependencies")
}

fn control(package: &Package, build: &Build, depends: &str, installed_kib: u64) -> String {
    format!(
        concat!(
            "Package: {name}\n",
            "Version: {version}\n",
            "Architecture: {arch}\n",
            "Maintainer: {maintainer}\n",
            "Installed-Size: {size}\n",
            "Depends: {depends}\n",
            "Section: net\n",
            "Priority: optional\n",
            "Homepage: {homepage}\n",
            "Description: {summary}\n",
            " {description}\n"
        ),
        name = package.name,
        version = build.full_version(),
        arch = build.target.deb,
        maintainer = MAINTAINER,
        size = installed_kib,
        depends = depends,
        homepage = HOMEPAGE,
        summary = package.summary,
        description = package.description,
    )
}

fn scripts(scripts: Scripts) -> Vec<Item> {
    [
        ("postinst", "configure", scripts.post_install),
        ("prerm", "remove", scripts.pre_remove),
        ("postrm", "remove", scripts.post_remove),
    ]
    .into_iter()
    .filter(|(_, _, body)| !body.is_empty())
    .map(|(name, when, body)| Item::File {
        path: name.to_owned(),
        data: format!("#!/bin/sh\nset -e\nif [ \"$1\" = {when} ]; then\n{body}fi\n").into_bytes(),
        mode: 0o755,
    })
    .collect()
}

fn relative(path: &str) -> String {
    path.trim_start_matches('/').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux::{Target, manifest::Entry};

    fn build() -> Build {
        Build {
            output: PathBuf::from("/out"),
            version: "1.2.3",
            target: Target::of("x86_64").unwrap(),
            epoch: 0,
        }
    }

    fn package(scripts: Scripts) -> Package {
        Package {
            name: "openremote",
            summary: "Remote desktop",
            description: "Long words",
            files: vec![Entry {
                source: PathBuf::from("/x"),
                dest: "/usr/bin/openremote".to_owned(),
                mode: 0o755,
            }],
            scripts,
            binaries: true,
        }
    }

    #[test]
    fn the_control_file_names_the_package_version_architecture_and_dependencies() {
        let text = control(
            &package(Scripts {
                post_install: "",
                pre_remove: "",
                post_remove: "",
            }),
            &build(),
            "libc6 (>= 2.39)",
            12,
        );
        assert!(text.starts_with("Package: openremote\nVersion: 1.2.3-1\nArchitecture: amd64\n"));
        assert!(text.contains("Installed-Size: 12\n"));
        assert!(text.contains("Depends: libc6 (>= 2.39)\n"));
        assert!(text.ends_with("Description: Remote desktop\n Long words\n"));
    }

    #[test]
    fn the_app_also_depends_on_the_svg_loader_that_draws_symbolic_icons() {
        assert_eq!(
            app_depends("libc6 (>= 2.39), libgtk-4-1 (>= 4.14)"),
            "libc6 (>= 2.39), libgtk-4-1 (>= 4.14), librsvg2-common"
        );
    }

    #[test]
    fn maintainer_scripts_run_only_on_install_and_removal_and_empty_ones_are_left_out() {
        let items = scripts(Scripts {
            post_install: "enable\n",
            pre_remove: "disable\n",
            post_remove: "",
        });
        assert_eq!(
            items,
            vec![
                Item::File {
                    path: "postinst".to_owned(),
                    data: b"#!/bin/sh\nset -e\nif [ \"$1\" = configure ]; then\nenable\nfi\n".to_vec(),
                    mode: 0o755,
                },
                Item::File {
                    path: "prerm".to_owned(),
                    data: b"#!/bin/sh\nset -e\nif [ \"$1\" = remove ]; then\ndisable\nfi\n".to_vec(),
                    mode: 0o755,
                },
            ]
        );
    }
}
