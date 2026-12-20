use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

use anyhow::{Result, bail};
use cargo_metadata::{DependencyKind, MetadataCommand, Package};

const PROTO: &str = "openremote-proto";
const MEDIA: &str = "openremote-media";
const TRANSPORT: &str = "openremote-transport";
const TAILNET: &str = "openremote-tailnet";
const AUTH: &str = "openremote-auth";
const STORE: &str = "openremote-store";
const HOST: &str = "openremote-host";
const VIEWER: &str = "openremote-viewer";
const APP: &str = "openremote-app";
const IPC: &str = "openremote-ipc";
const TEXT: &str = "openremote-text";
const REMOTE: &str = "openremote-remote";
const FFI: &str = "openremote-ffi";
const TESTKIT: &str = "openremote-testkit";
const PLATFORM_APPLE: &str = "openremote-platform-apple";
const PLATFORM_WINDOWS: &str = "openremote-platform-windows";
const PLATFORM_LINUX: &str = "openremote-platform-linux";

const SESSION: &[&str] = &[PROTO, MEDIA, TRANSPORT, AUTH, TAILNET, STORE];
const PLATFORM: &[&str] = &[MEDIA, TAILNET, IPC, REMOTE, STORE, AUTH, PROTO];
const COMMON: &[&str] = &[
    PROTO, MEDIA, TRANSPORT, TAILNET, AUTH, STORE, HOST, VIEWER, APP, IPC, TEXT, REMOTE, FFI, TESTKIT,
];

const RULES: &[(&str, &[&str])] = &[
    (PROTO, &[MEDIA]),
    (STORE, &[]),
    (TAILNET, &[]),
    (REMOTE, &[]),
    (MEDIA, &[REMOTE]),
    (AUTH, &[STORE]),
    (TRANSPORT, &[PROTO]),
    (IPC, &[PROTO]),
    (TEXT, &[PROTO]),
    (HOST, SESSION),
    (VIEWER, SESSION),
    (
        APP,
        &[VIEWER, HOST, IPC, TEXT, TAILNET, AUTH, STORE, MEDIA, PROTO],
    ),
    (FFI, &[APP, MEDIA, PROTO]),
    (TESTKIT, &[MEDIA, TRANSPORT, PROTO]),
    ("openremote-integration", COMMON),
    (PLATFORM_APPLE, PLATFORM),
    (PLATFORM_WINDOWS, PLATFORM),
    (PLATFORM_LINUX, PLATFORM),
    (
        "openremote-apple-bridge",
        &[FFI, APP, VIEWER, HOST, MEDIA, PROTO, PLATFORM_APPLE],
    ),
    (
        "openremote-windows-bridge",
        &[FFI, APP, VIEWER, MEDIA, PROTO, PLATFORM_WINDOWS],
    ),
    (
        "openremote-hostd",
        &[
            HOST,
            IPC,
            TEXT,
            TAILNET,
            AUTH,
            STORE,
            MEDIA,
            PROTO,
            PLATFORM_WINDOWS,
            PLATFORM_LINUX,
        ],
    ),
    (
        "openremote-linux",
        &[APP, VIEWER, TEXT, MEDIA, PROTO, PLATFORM_LINUX],
    ),
    ("xtask", &[]),
];

const UNSAFE_ALLOWED: &[&str] = &[
    "crates/platform-apple",
    "crates/platform-windows",
    "crates/platform-linux",
    "crates/ffi",
];

pub(crate) fn run(root: &Path) -> Result<()> {
    let metadata = MetadataCommand::new()
        .manifest_path(root.join("Cargo.toml"))
        .no_deps()
        .exec()?;
    let rules: BTreeMap<&str, BTreeSet<&str>> = RULES
        .iter()
        .map(|(name, allowed)| (*name, allowed.iter().copied().collect()))
        .collect();
    let members: BTreeSet<&str> = metadata
        .workspace_packages()
        .iter()
        .map(|package| package.name.as_str())
        .collect();
    let mut problems = Vec::new();
    for package in metadata.workspace_packages() {
        let below = reachable(package.name.as_str(), &rules);
        check_package(
            package,
            rules.get(package.name.as_str()),
            &below,
            &members,
            &mut problems,
        );
    }
    for crate_dir in crate_dirs(root)? {
        check_sources(root, &crate_dir, &mut problems)?;
    }
    if problems.is_empty() {
        Ok(())
    } else {
        bail!("layer rules are broken:\n{}", problems.join("\n"))
    }
}

fn reachable<'a>(name: &str, rules: &BTreeMap<&str, BTreeSet<&'a str>>) -> BTreeSet<&'a str> {
    let mut found = BTreeSet::new();
    let mut pending: Vec<&str> = rules.get(name).into_iter().flatten().copied().collect();
    while let Some(next) = pending.pop() {
        if found.insert(next) {
            pending.extend(rules.get(next).into_iter().flatten().copied());
        }
    }
    found
}

fn check_package(
    package: &Package,
    allowed: Option<&BTreeSet<&str>>,
    below: &BTreeSet<&str>,
    members: &BTreeSet<&str>,
    problems: &mut Vec<String>,
) {
    let name = package.name.as_str();
    let Some(allowed) = allowed else {
        problems.push(format!("  {name}: not in the dependency table"));
        return;
    };
    for dependency in &package.dependencies {
        let target = dependency.name.as_str();
        if !members.contains(target) {
            continue;
        }
        let dev_only =
            dependency.kind == DependencyKind::Development && (target == TESTKIT || below.contains(target));
        if !allowed.contains(target) && !dev_only {
            problems.push(format!("  {name} -> {target}: not allowed"));
        }
        if target == TESTKIT
            && dependency.kind != DependencyKind::Development
            && name != "openremote-integration"
        {
            problems.push(format!("  {name} -> {target}: testkit is a dev-dependency only"));
        }
        if name == "openremote-apple-bridge" && target == HOST {
            let macos_only = dependency
                .target
                .as_ref()
                .is_some_and(|platform| platform.to_string() == "cfg(target_os = \"macos\")");
            if !macos_only {
                problems.push(format!("  {name} -> {target}: host must be linked on macOS only"));
            }
        }
    }
}

fn crate_dirs(root: &Path) -> Result<Vec<String>> {
    let mut dirs = Vec::new();
    for parent in ["crates", "apps", "apps/apple", "apps/windows"] {
        let Ok(entries) = fs::read_dir(root.join(parent)) else {
            continue;
        };
        for entry in entries {
            let entry = entry?;
            if entry.path().join("Cargo.toml").is_file() {
                dirs.push(format!("{parent}/{}", entry.file_name().to_string_lossy()));
            }
        }
    }
    dirs.sort();
    Ok(dirs)
}

fn check_sources(root: &Path, crate_dir: &str, problems: &mut Vec<String>) -> Result<()> {
    let common = crate_dir.starts_with("crates/")
        && !crate_dir.starts_with("crates/platform-")
        && crate_dir != "crates/fuzz";
    let unsafe_allowed = UNSAFE_ALLOWED.contains(&crate_dir);
    let mut sources = Vec::new();
    collect_rust(&root.join(crate_dir), &mut sources)?;
    for path in sources {
        let text = fs::read_to_string(&path)?;
        let relative = path.strip_prefix(root).unwrap_or(&path).display().to_string();
        if relative.contains("/generated/") {
            continue;
        }
        if common
            && [
                "target_os",
                "target_vendor",
                "target_family",
                "cfg(windows)",
                "cfg(unix)",
            ]
            .iter()
            .any(|needle| text.contains(needle))
        {
            problems.push(format!("  {relative}: OS-specific cfg outside platform-*"));
        }
        if !unsafe_allowed && contains_word(&text, "unsafe") {
            problems.push(format!("  {relative}: unsafe outside platform-* and ffi"));
        }
    }
    let lib = root.join(crate_dir).join("src/lib.rs");
    if !unsafe_allowed
        && crate_dir.starts_with("crates/")
        && lib.is_file()
        && !fs::read_to_string(&lib)?.contains("#![forbid(unsafe_code)]")
    {
        problems.push(format!(
            "  {crate_dir}/src/lib.rs: missing #![forbid(unsafe_code)]"
        ));
    }
    Ok(())
}

fn collect_rust(dir: &Path, out: &mut Vec<std::path::PathBuf>) -> Result<()> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Ok(());
    };
    for entry in entries {
        let path = entry?.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|name| name == "target") {
                continue;
            }
            collect_rust(&path, out)?;
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            out.push(path);
        }
    }
    Ok(())
}

fn contains_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(index, _)| {
        let before = text[..index].chars().next_back();
        let after = text[index + word.len()..].chars().next();
        let boundary = |character: Option<char>| {
            character.is_none_or(|character| !(character.is_alphanumeric() || character == '_'))
        };
        boundary(before) && boundary(after)
    })
}
