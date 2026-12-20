use std::{fs, path::Path, process::Command};

use anyhow::{Context, Result, bail};

const PACKAGE: &str = "openremote-apple-bridge";
const MODULE: &str = "COpenRemote";
const LIBRARY: &str = "libopenremote.a";
const HEADER: &str = "openremote.h";
const GENERATED_HEADER: &str = "crates/ffi/generated/openremote.h";
const OUTPUT: &str = "target/apple";
const XCCONFIG: &str = "apps/apple/Config/Project.xcconfig";
const DEPLOYMENT_TARGETS: [&str; 2] = ["MACOSX_DEPLOYMENT_TARGET", "IPHONEOS_DEPLOYMENT_TARGET"];
const TARGETS: [&str; 3] = [
    "aarch64-apple-darwin",
    "aarch64-apple-ios",
    "aarch64-apple-ios-sim",
];
const NATIVE_LIBS: &str = "native-static-libs:";

#[derive(Debug, PartialEq, Eq)]
enum Link {
    Framework(String),
    Library(String),
}

pub(crate) fn run(root: &Path) -> Result<()> {
    let output = root.join(OUTPUT);
    let header = fs::read_to_string(root.join(GENERATED_HEADER)).context("reading the generated C header")?;
    let xcconfig = fs::read_to_string(root.join(XCCONFIG)).with_context(|| format!("reading {XCCONFIG}"))?;
    let deployment = deployment_targets(&xcconfig)?;
    let mut slices = Vec::new();
    for target in TARGETS {
        let links = build(root, target, &deployment)?;
        let headers = output.join("headers").join(target);
        let module = headers.join(MODULE);
        fs::create_dir_all(&module)?;
        fs::write(module.join(HEADER), &header)?;
        fs::write(module.join("module.modulemap"), module_map(&links))?;
        slices.push((
            root.join("target").join(target).join("release").join(LIBRARY),
            headers,
        ));
    }
    let framework = output.join(format!("{MODULE}.xcframework"));
    if framework.exists() {
        fs::remove_dir_all(&framework)?;
    }
    let mut command = Command::new("xcodebuild");
    command.arg("-create-xcframework");
    for (library, headers) in &slices {
        command.arg("-library").arg(library).arg("-headers").arg(headers);
    }
    command.arg("-output").arg(&framework);
    let finished = command.output().context("running xcodebuild")?;
    if !finished.status.success() {
        bail!(
            "xcodebuild -create-xcframework failed: {}",
            String::from_utf8_lossy(&finished.stderr)
        );
    }
    println!("xtask: wrote {}", framework.display());
    Ok(())
}

fn deployment_targets(xcconfig: &str) -> Result<Vec<(&'static str, String)>> {
    DEPLOYMENT_TARGETS
        .into_iter()
        .map(|name| {
            xcconfig
                .lines()
                .find_map(|line| {
                    let (key, value) = line.split_once('=')?;
                    (key.trim() == name).then(|| value.trim().to_owned())
                })
                .map(|value| (name, value))
                .with_context(|| format!("{XCCONFIG} does not set {name}"))
        })
        .collect()
}

fn build(root: &Path, target: &str, deployment: &[(&str, String)]) -> Result<Vec<Link>> {
    println!("xtask: cargo rustc -p {PACKAGE} --release --target {target}");
    let finished = Command::new("cargo")
        .args(["rustc", "-p", PACKAGE, "--lib", "--release", "--target", target])
        .args(["--", "--print", "native-static-libs"])
        .envs(deployment.iter().map(|(name, value)| (name, value)))
        .current_dir(root)
        .output()
        .context("running cargo")?;
    let log = String::from_utf8_lossy(&finished.stderr);
    if !finished.status.success() {
        bail!("building {PACKAGE} for {target} failed:\n{log}");
    }
    native_libs(&log).with_context(|| format!("reading the native libraries for {target}"))
}

fn native_libs(log: &str) -> Result<Vec<Link>> {
    let Some(arguments) = log
        .lines()
        .find_map(|line| line.split_once(NATIVE_LIBS).map(|(_, libs)| libs))
    else {
        bail!("rustc did not print {NATIVE_LIBS}");
    };
    let mut links = Vec::new();
    let mut words = arguments.split_whitespace();
    while let Some(word) = words.next() {
        let link = match word {
            "-framework" | "-weak_framework" => match words.next() {
                Some(name) => Link::Framework(name.to_owned()),
                None => bail!("{word} without a name"),
            },
            library if library.starts_with("-l") => Link::Library(library[2..].to_owned()),
            other => bail!("unexpected linker argument {other}"),
        };
        if !links.contains(&link) {
            links.push(link);
        }
    }
    Ok(links)
}

fn module_map(links: &[Link]) -> String {
    let links: String = links
        .iter()
        .map(|link| match link {
            Link::Framework(name) => format!("    link framework \"{name}\"\n"),
            Link::Library(name) => format!("    link \"{name}\"\n"),
        })
        .collect();
    format!("module {MODULE} {{\n    header \"{HEADER}\"\n{links}    export *\n}}\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "   Compiling openremote-apple-bridge v0.1.0\n\
        note: link against the following native artifacts when linking against this static library\n\
        \n\
        note: native-static-libs: -framework Metal -lobjc -framework Metal -weak_framework ScreenCaptureKit -lSystem\n";

    #[test]
    fn the_native_libraries_are_read_in_order_without_duplicates() {
        assert_eq!(
            native_libs(LOG).unwrap(),
            vec![
                Link::Framework("Metal".to_owned()),
                Link::Library("objc".to_owned()),
                Link::Framework("ScreenCaptureKit".to_owned()),
                Link::Library("System".to_owned()),
            ]
        );
    }

    #[test]
    fn a_build_log_without_native_libraries_is_an_error() {
        assert!(native_libs("    Finished release").is_err());
        assert!(native_libs("note: native-static-libs: -framework").is_err());
        assert!(native_libs("note: native-static-libs: /usr/lib/libz.a").is_err());
    }

    #[test]
    fn the_rust_library_targets_the_same_systems_as_the_xcode_project() {
        let xcconfig = "MARKETING_VERSION = 0.1.0
MACOSX_DEPLOYMENT_TARGET = 26.0
IPHONEOS_DEPLOYMENT_TARGET=26.1
";
        assert_eq!(
            deployment_targets(xcconfig).unwrap(),
            vec![
                ("MACOSX_DEPLOYMENT_TARGET", "26.0".to_owned()),
                ("IPHONEOS_DEPLOYMENT_TARGET", "26.1".to_owned()),
            ]
        );
        assert!(
            deployment_targets(
                "MACOSX_DEPLOYMENT_TARGET = 26.0
"
            )
            .is_err()
        );
    }

    #[test]
    fn the_module_map_exports_the_header_and_links_what_the_library_needs() {
        let links = [
            Link::Framework("Metal".to_owned()),
            Link::Library("objc".to_owned()),
        ];
        assert_eq!(
            module_map(&links),
            "module COpenRemote {\n    header \"openremote.h\"\n    link framework \"Metal\"\n    link \"objc\"\n    export *\n}\n"
        );
    }
}
