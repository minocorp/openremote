use std::{collections::BTreeSet, fs, path::PathBuf};

use anyhow::{Context, Result};
use rpm::{BuildConfig, CompressionType, Dependency, FileOptions, PackageBuilder};

use super::{
    Build, HOMEPAGE, LICENSE, MAINTAINER, RELEASE,
    manifest::{MAIN, Package},
};

const BUILD_HOST: &str = "localhost";
const RUNTIME_REQUIRES: [&str; 1] = ["librsvg2"];

pub(crate) fn write(build: &Build, package: &Package, sonames: &BTreeSet<String>) -> Result<PathBuf> {
    let mut builder = PackageBuilder::new(
        package.name,
        build.version,
        LICENSE,
        build.target.rpm,
        package.summary,
    );
    builder
        .using_config(
            BuildConfig::v4()
                .compression(CompressionType::Gzip)
                .source_date(u32::try_from(build.epoch)?),
        )
        .release(RELEASE)
        .url(HOMEPAGE)
        .packager(MAINTAINER)
        .description(package.description)
        .build_host(BUILD_HOST);
    for entry in &package.files {
        let data = fs::read(&entry.source).with_context(|| format!("reading {}", entry.source.display()))?;
        builder.with_file_contents(
            data,
            FileOptions::new(&entry.dest).permissions(u16::try_from(entry.mode)?),
        )?;
    }
    if package.binaries {
        for name in app_requires(sonames) {
            builder.requires(Dependency::any(name));
        }
    } else {
        builder.requires(Dependency::eq(MAIN, build.full_version()));
    }
    let scripts = package.scripts;
    if !scripts.post_install.is_empty() {
        builder.post_install_script(scripts.post_install);
    }
    if !scripts.pre_remove.is_empty() {
        builder.pre_uninstall_script(last_removal(scripts.pre_remove));
    }
    if !scripts.post_remove.is_empty() {
        builder.post_uninstall_script(last_removal(scripts.post_remove));
    }
    let rpm = builder.build()?;
    let path = build.output.join(format!(
        "{}-{}.{}.rpm",
        package.name,
        build.full_version(),
        build.target.rpm
    ));
    rpm.write_file(&path)?;
    Ok(path)
}

fn app_requires(sonames: &BTreeSet<String>) -> Vec<String> {
    sonames
        .iter()
        .map(|soname| format!("{soname}()(64bit)"))
        .chain(RUNTIME_REQUIRES.map(str::to_owned))
        .collect()
}

fn last_removal(body: &str) -> String {
    format!("if [ \"$1\" -eq 0 ]; then\n{body}fi\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_libraries_become_sixty_four_bit_soname_requirements_next_to_the_svg_loader() {
        let sonames = BTreeSet::from(["libgtk-4.so.1".to_owned(), "libc.so.6".to_owned()]);
        assert_eq!(
            app_requires(&sonames),
            vec!["libc.so.6()(64bit)", "libgtk-4.so.1()(64bit)", "librsvg2"]
        );
    }

    #[test]
    fn removal_scripts_skip_upgrades() {
        assert_eq!(
            last_removal("disable\n"),
            "if [ \"$1\" -eq 0 ]; then\ndisable\nfi\n"
        );
    }
}
