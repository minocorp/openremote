use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsStr,
    fs,
    path::Path,
    process::Command,
};

use anyhow::{Context, Result, bail};
use prost::Message;
use prost_types::{DescriptorProto, EnumDescriptorProto, FileDescriptorSet};

use crate::generate::{
    scratch,
    strings::{self, Catalog, Leaf, info_plist_key, placeholders, xml_escape},
};

const SKIPPED_DIRS: [&str; 7] = [
    "generated",
    "target",
    "build",
    "bin",
    "obj",
    "xcuserdata",
    "Tests",
];
const SOURCE_EXTENSIONS: [&str; 4] = ["swift", "cs", "xaml", "rs"];
const INFO_PLISTS: [&str; 2] = [
    "apps/apple/Config/Mac-Info.plist",
    "apps/apple/Config/iOS-Info.plist",
];
const USAGE_DESCRIPTION: &str = "UsageDescription";

#[derive(Debug, Clone, Copy)]
enum Source {
    Enum(&'static str),
    Oneof {
        message: &'static str,
        oneof: &'static str,
        skip: &'static [&'static str],
    },
}

#[derive(Debug, Clone, Copy)]
enum Shape {
    Leaf,
    Entry(&'static [&'static str]),
}

#[derive(Debug, Clone, Copy)]
struct Namespace {
    prefix: &'static str,
    source: Source,
    shape: Shape,
}

const NAMESPACES: [Namespace; 10] = [
    Namespace {
        prefix: "problem",
        source: Source::Oneof {
            message: ".openremote.ui.v1.Problem",
            oneof: "problem",
            skip: &[],
        },
        shape: Shape::Entry(&["title"]),
    },
    Namespace {
        prefix: "end",
        source: Source::Enum(".openremote.wire.v1.EndReason"),
        shape: Shape::Entry(&["title"]),
    },
    Namespace {
        prefix: "phase",
        source: Source::Oneof {
            message: ".openremote.ui.v1.SessionPhase",
            oneof: "phase",
            skip: &["ended"],
        },
        shape: Shape::Entry(&["title"]),
    },
    Namespace {
        prefix: "file_refusal",
        source: Source::Enum(".openremote.wire.v1.FileRefusal"),
        shape: Shape::Entry(&["title"]),
    },
    Namespace {
        prefix: "deny_hint",
        source: Source::Oneof {
            message: ".openremote.ui.v1.DenyHint",
            oneof: "hint",
            skip: &[],
        },
        shape: Shape::Entry(&["short"]),
    },
    Namespace {
        prefix: "setup_step",
        source: Source::Enum(".openremote.ipc.v1.SetupStep"),
        shape: Shape::Entry(&["title", "sentence", "action"]),
    },
    Namespace {
        prefix: "os",
        source: Source::Enum(".openremote.wire.v1.Os"),
        shape: Shape::Leaf,
    },
    Namespace {
        prefix: "path",
        source: Source::Enum(".openremote.ui.v1.Path"),
        shape: Shape::Leaf,
    },
    Namespace {
        prefix: "machine.status.online",
        source: Source::Enum(".openremote.ui.v1.Path"),
        shape: Shape::Leaf,
    },
    Namespace {
        prefix: "readiness",
        source: Source::Enum(".openremote.ipc.v1.Readiness"),
        shape: Shape::Leaf,
    },
];

#[derive(Debug, Default)]
struct Protos {
    enums: BTreeMap<String, Vec<String>>,
    messages: BTreeMap<String, Vec<Oneof>>,
}

#[derive(Debug, Clone)]
struct Oneof {
    name: String,
    fields: Vec<Field>,
}

#[derive(Debug, Clone)]
struct Field {
    name: String,
    type_name: String,
}

pub(crate) fn run(root: &Path) -> Result<()> {
    let catalog = strings::load(root)?;
    let protos = load_protos(root)?;
    let sources = shell_sources(root)?;
    let mut problems = missing_languages(&catalog);
    problems.extend(placeholder_problems(&catalog));
    problems.extend(coverage(&catalog, &protos, &NAMESPACES)?);
    problems.extend(unreferenced(&catalog, &NAMESPACES, &sources));
    problems.extend(info_plist_problems(&catalog, &info_plists(root)?));
    if problems.is_empty() {
        println!("xtask: design/strings is complete");
        return Ok(());
    }
    bail!(
        "design/strings has {} problem(s):\n  {}",
        problems.len(),
        problems.join("\n  ")
    )
}

fn missing_languages(catalog: &Catalog) -> Vec<String> {
    let mut problems = Vec::new();
    for key in catalog.keys() {
        for (code, strings) in &catalog.languages {
            if !strings.contains_key(key) {
                problems.push(format!("{key} is missing in {code}"));
            }
        }
    }
    problems
}

fn placeholder_problems(catalog: &Catalog) -> Vec<String> {
    let mut problems = Vec::new();
    for key in catalog.keys() {
        let mut names_by_language = BTreeMap::new();
        for (code, strings) in &catalog.languages {
            let Some(Leaf::Text(text)) = strings.get(key) else {
                continue;
            };
            match placeholders(text) {
                Ok(found) => {
                    let names: BTreeSet<String> =
                        found.into_iter().map(|placeholder| placeholder.name).collect();
                    names_by_language.insert(code.as_str(), names);
                }
                Err(error) => problems.push(format!("{key} in {code}: {error:#}")),
            }
        }
        let mut sets = names_by_language.values();
        if let Some(first) = sets.next()
            && sets.any(|names| names != first)
        {
            problems.push(format!("{key} has different placeholders: {names_by_language:?}"));
        }
    }
    problems
}

fn coverage(catalog: &Catalog, protos: &Protos, namespaces: &[Namespace]) -> Result<Vec<String>> {
    let keys = catalog.keys();
    let mut problems = Vec::new();
    for namespace in namespaces {
        let values = protos.values(namespace.source)?;
        for value in &values {
            let base = format!("{}.{value}", namespace.prefix);
            match namespace.shape {
                Shape::Leaf if !keys.contains(base.as_str()) => problems.push(format!("{base} has no text")),
                Shape::Entry(fields) if !keys.contains(format!("{base}.silent").as_str()) => {
                    for field in fields {
                        if !keys.contains(format!("{base}.{field}").as_str()) {
                            problems.push(format!("{base} has no {field}"));
                        }
                    }
                }
                _ => {}
            }
        }
        let start = format!("{}.", namespace.prefix);
        for key in keys.iter().filter(|key| key.starts_with(&start)) {
            let rest = &key[start.len()..];
            if !values
                .iter()
                .any(|value| names_value(rest, value, namespace.shape))
            {
                problems.push(format!("{key} matches no {} value in proto/", namespace.prefix));
            }
        }
    }
    Ok(problems)
}

fn names_value(rest: &str, value: &str, shape: Shape) -> bool {
    match shape {
        Shape::Leaf => rest == value,
        Shape::Entry(_) => rest
            .strip_prefix(value)
            .and_then(|tail| tail.strip_prefix('.'))
            .is_some_and(|field| !field.is_empty() && !field.contains('.')),
    }
}

fn unreferenced(catalog: &Catalog, namespaces: &[Namespace], sources: &str) -> Vec<String> {
    catalog
        .keys()
        .into_iter()
        .filter(|key| {
            !namespaces
                .iter()
                .any(|namespace| key.starts_with(&format!("{}.", namespace.prefix)))
        })
        .filter(|key| info_plist_key(key).is_none())
        .filter(|key| !sources.contains(&format!("\"{key}\"")))
        .map(|key| format!("{key} is not used by any shell"))
        .collect()
}

fn info_plists(root: &Path) -> Result<Vec<(&'static str, String)>> {
    INFO_PLISTS
        .into_iter()
        .map(|path| {
            fs::read_to_string(root.join(path))
                .with_context(|| format!("reading {path}"))
                .map(|text| (path, text))
        })
        .collect()
}

fn info_plist_problems(catalog: &Catalog, plists: &[(&str, String)]) -> Vec<String> {
    let mut problems = Vec::new();
    let mut plist_keys = BTreeSet::new();
    for (path, text) in plists {
        for (key, value) in plist_strings(text) {
            plist_keys.insert(key.clone());
            if !key.ends_with(USAGE_DESCRIPTION) {
                continue;
            }
            match catalog.source_text(&format!("{}{key}", strings::INFO_PLIST)) {
                None => problems.push(format!("{path}: {key} has no text in design/strings")),
                Some(text) if xml_escape(text) != value => {
                    problems.push(format!("{path}: {key} differs from its text in design/strings"));
                }
                Some(_) => {}
            }
        }
    }
    for key in catalog.keys() {
        if let Some(name) = info_plist_key(key)
            && !plist_keys.contains(name)
        {
            problems.push(format!("{key} matches no key in an Info.plist"));
        }
    }
    problems
}

fn plist_strings(text: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some((_, after_open)) = rest.split_once("<key>") {
        let Some((key, after_key)) = after_open.split_once("</key>") else {
            break;
        };
        rest = after_key;
        if let Some((value, _)) = after_key
            .trim_start()
            .strip_prefix("<string>")
            .and_then(|value| value.split_once("</string>"))
        {
            found.push((key.to_owned(), value.to_owned()));
        }
    }
    found
}

impl Protos {
    fn from_set(set: &FileDescriptorSet) -> Self {
        let mut protos = Self::default();
        for file in &set.file {
            let scope = format!(".{}", file.package());
            for message in &file.message_type {
                protos.add_message(&scope, message);
            }
            for enumeration in &file.enum_type {
                protos.add_enum(&scope, enumeration);
            }
        }
        protos
    }

    fn add_message(&mut self, scope: &str, message: &DescriptorProto) {
        let name = format!("{scope}.{}", message.name());
        let oneofs = message
            .oneof_decl
            .iter()
            .enumerate()
            .map(|(index, oneof)| Oneof {
                name: oneof.name().to_owned(),
                fields: message
                    .field
                    .iter()
                    .filter(|field| field.oneof_index == i32::try_from(index).ok())
                    .map(|field| Field {
                        name: field.name().to_owned(),
                        type_name: field.type_name().to_owned(),
                    })
                    .collect(),
            })
            .collect();
        for nested in &message.nested_type {
            self.add_message(&name, nested);
        }
        for enumeration in &message.enum_type {
            self.add_enum(&name, enumeration);
        }
        self.messages.insert(name, oneofs);
    }

    fn add_enum(&mut self, scope: &str, enumeration: &EnumDescriptorProto) {
        let prefix = format!("{}_", screaming(enumeration.name()));
        let values = enumeration
            .value
            .iter()
            .filter(|value| value.number() != 0)
            .map(|value| {
                value
                    .name()
                    .strip_prefix(&prefix)
                    .unwrap_or(value.name())
                    .to_lowercase()
            })
            .collect();
        self.enums
            .insert(format!("{scope}.{}", enumeration.name()), values);
    }

    fn values(&self, source: Source) -> Result<Vec<String>> {
        match source {
            Source::Enum(name) => self
                .enums
                .get(name)
                .cloned()
                .with_context(|| format!("no enum {name} in proto/")),
            Source::Oneof { message, oneof, skip } => {
                let fields = self
                    .messages
                    .get(message)
                    .and_then(|oneofs| oneofs.iter().find(|candidate| candidate.name == oneof))
                    .with_context(|| format!("no oneof {message}.{oneof} in proto/"))?;
                let mut values = Vec::new();
                for field in fields
                    .fields
                    .iter()
                    .filter(|field| !skip.contains(&field.name.as_str()))
                {
                    match self.variants(&field.type_name) {
                        Some(variants) => {
                            values.extend(
                                variants
                                    .into_iter()
                                    .map(|variant| format!("{}.{variant}", field.name)),
                            );
                        }
                        None => values.push(field.name.clone()),
                    }
                }
                Ok(values)
            }
        }
    }

    fn variants(&self, type_name: &str) -> Option<Vec<String>> {
        if let Some(values) = self.enums.get(type_name) {
            return Some(values.clone());
        }
        match self.messages.get(type_name)?.as_slice() {
            [only] => Some(only.fields.iter().map(|field| field.name.clone()).collect()),
            _ => None,
        }
    }
}

fn screaming(name: &str) -> String {
    let mut out = String::new();
    for (index, character) in name.chars().enumerate() {
        if character.is_ascii_uppercase() && index > 0 {
            out.push('_');
        }
        out.push(character.to_ascii_uppercase());
    }
    out
}

fn load_protos(root: &Path) -> Result<Protos> {
    let dir = scratch(root, "check-strings")?;
    let descriptors = dir.join("ui.pb");
    let status = Command::new("protoc")
        .arg("-I.")
        .arg("--include_imports")
        .arg(format!("--descriptor_set_out={}", descriptors.display()))
        .arg("openremote/ui/v1/ui.proto")
        .current_dir(root.join("proto"))
        .status()
        .context("running protoc; install the pinned tools with mise install")?;
    if !status.success() {
        bail!("protoc could not read proto/openremote/ui/v1/ui.proto");
    }
    let set = FileDescriptorSet::decode(fs::read(&descriptors)?.as_slice())?;
    Ok(Protos::from_set(&set))
}

fn shell_sources(root: &Path) -> Result<String> {
    let mut text = String::new();
    for dir in ["apps", "crates/app/src", "crates/text/src"] {
        collect(&root.join(dir), &mut text)?;
    }
    Ok(text)
}

fn collect(dir: &Path, text: &mut String) -> Result<()> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Ok(());
    };
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            let skipped = entry
                .file_name()
                .to_str()
                .is_some_and(|name| SKIPPED_DIRS.contains(&name));
            if !skipped {
                collect(&path, text)?;
            }
        } else if path
            .extension()
            .and_then(OsStr::to_str)
            .is_some_and(|extension| SOURCE_EXTENSIONS.contains(&extension))
        {
            text.push_str(&fs::read_to_string(&path)?);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use prost_types::{
        DescriptorProto, EnumDescriptorProto, EnumValueDescriptorProto, FieldDescriptorProto,
        FileDescriptorProto, FileDescriptorSet, OneofDescriptorProto,
    };

    use super::{
        Catalog, Field, Namespace, Oneof, Protos, Shape, Source, coverage, info_plist_problems,
        missing_languages, placeholder_problems, plist_strings, unreferenced,
    };
    use crate::generate::strings::parse;

    const PROBLEM: Namespace = Namespace {
        prefix: "problem",
        source: Source::Oneof {
            message: ".p.Problem",
            oneof: "problem",
            skip: &["ended"],
        },
        shape: Shape::Entry(&["title"]),
    };
    const END: Namespace = Namespace {
        prefix: "end",
        source: Source::Enum(".p.EndReason"),
        shape: Shape::Entry(&["title"]),
    };
    const OS: Namespace = Namespace {
        prefix: "os",
        source: Source::Enum(".p.Os"),
        shape: Shape::Leaf,
    };

    fn catalog(languages: &[(&str, &str)]) -> Catalog {
        let mut catalog = Catalog::default();
        for (code, text) in languages {
            catalog.languages.insert((*code).to_owned(), parse(text).unwrap());
        }
        catalog
    }

    fn field(name: &str, type_name: &str) -> Field {
        Field {
            name: name.to_owned(),
            type_name: type_name.to_owned(),
        }
    }

    fn protos() -> Protos {
        let mut protos = Protos::default();
        protos.enums.insert(
            ".p.EndReason".to_owned(),
            vec!["viewer_left".to_owned(), "taken_over".to_owned()],
        );
        protos
            .enums
            .insert(".p.Side".to_owned(), vec!["viewer".to_owned(), "host".to_owned()]);
        protos.enums.insert(".p.Os".to_owned(), vec!["linux".to_owned()]);
        protos.messages.insert(
            ".p.Hint".to_owned(),
            vec![Oneof {
                name: "hint".to_owned(),
                fields: vec![field("tagged", ".p.Tagged"), field("unknown", "")],
            }],
        );
        protos.messages.insert(".p.Tagged".to_owned(), Vec::new());
        protos.messages.insert(
            ".p.Problem".to_owned(),
            vec![Oneof {
                name: "problem".to_owned(),
                fields: vec![
                    field("host_offline", ".p.Tagged"),
                    field("update_required", ".p.Side"),
                    field("not_allowed", ".p.Hint"),
                    field("ended", ""),
                ],
            }],
        );
        protos
    }

    const COMPLETE: &str = "[problem.host_offline]\ntitle = \"x\"\n[problem.update_required.viewer]\ntitle = \"x\"\n[problem.update_required.host]\ntitle = \"x\"\n[problem.not_allowed.tagged]\ntitle = \"x\"\n[problem.not_allowed.unknown]\ntitle = \"x\"\n[end.viewer_left]\nsilent = true\n[end.taken_over]\ntitle = \"x\"\naction = \"y\"\n[os]\nlinux = \"Linux\"\n";

    #[test]
    fn a_complete_catalog_has_no_problems() {
        let catalog = catalog(&[("en", COMPLETE)]);
        assert_eq!(
            coverage(&catalog, &protos(), &[PROBLEM, END, OS]).unwrap(),
            Vec::<String>::new()
        );
    }

    #[test]
    fn every_value_needs_its_required_fields() {
        let catalog = catalog(&[(
            "en",
            &COMPLETE.replace("[end.taken_over]\ntitle = \"x\"\n", "[end.taken_over]\n"),
        )]);
        assert_eq!(
            coverage(&catalog, &protos(), &[END]).unwrap(),
            vec!["end.taken_over has no title".to_owned()]
        );
    }

    #[test]
    fn enum_and_oneof_fields_split_into_one_key_per_variant() {
        let catalog = catalog(&[("en", "[problem.update_required]\ntitle = \"x\"\n")]);
        let problems = coverage(&catalog, &protos(), &[PROBLEM]).unwrap();
        assert!(problems.contains(&"problem.update_required.viewer has no title".to_owned()));
        assert!(problems.contains(&"problem.not_allowed.tagged has no title".to_owned()));
        assert!(
            problems.contains(&"problem.update_required.title matches no problem value in proto/".to_owned())
        );
    }

    #[test]
    fn skipped_oneof_fields_need_no_text() {
        let catalog = catalog(&[("en", COMPLETE)]);
        let problems = coverage(&catalog, &protos(), &[PROBLEM]).unwrap();
        assert!(!problems.iter().any(|problem| problem.contains("ended")));
    }

    #[test]
    fn keys_for_values_that_no_longer_exist_are_reported() {
        let catalog = catalog(&[("en", &format!("{COMPLETE}[end.gone]\ntitle = \"x\"\n"))]);
        assert_eq!(
            coverage(&catalog, &protos(), &[END]).unwrap(),
            vec!["end.gone.title matches no end value in proto/".to_owned()]
        );
    }

    #[test]
    fn leaf_namespaces_need_the_value_itself() {
        let catalog = catalog(&[("en", "[os]\nmacos = \"macOS\"\n")]);
        assert_eq!(
            coverage(&catalog, &protos(), &[OS]).unwrap(),
            vec![
                "os.linux has no text".to_owned(),
                "os.macos matches no os value in proto/".to_owned()
            ]
        );
    }

    #[test]
    fn a_key_missing_in_one_language_is_reported() {
        let catalog = catalog(&[
            ("en", "[home]\ntitle = \"Computers\"\nadd = \"Add\"\n"),
            ("ko", "[home]\ntitle = \"컴퓨터\"\n"),
        ]);
        assert_eq!(
            missing_languages(&catalog),
            vec!["home.add is missing in ko".to_owned()]
        );
    }

    #[test]
    fn placeholders_must_have_the_same_names_in_every_language() {
        let same = catalog(&[
            ("en", "a = \"{name} is off\"\n"),
            ("ko", "a = \"{name:이/가} 꺼졌어요\"\n"),
        ]);
        assert_eq!(placeholder_problems(&same), Vec::<String>::new());
        let different = catalog(&[
            ("en", "a = \"{name} is off\"\n"),
            ("ko", "a = \"{device} 꺼졌어요\"\n"),
        ]);
        assert_eq!(placeholder_problems(&different).len(), 1);
    }

    #[test]
    fn malformed_templates_are_reported() {
        let catalog = catalog(&[("en", "a = \"{name\"\n")]);
        assert_eq!(placeholder_problems(&catalog).len(), 1);
    }

    #[test]
    fn keys_outside_proto_namespaces_must_be_quoted_somewhere_in_a_shell() {
        let catalog = catalog(&[(
            "en",
            "[home]\ntitle = \"Computers\"\nadd = \"Add\"\n[os]\nlinux = \"Linux\"\n",
        )]);
        let sources = "Text(phrase(\"home.title\"))";
        assert_eq!(
            unreferenced(&catalog, &[OS], sources),
            vec!["home.add is not used by any shell".to_owned()]
        );
    }

    #[test]
    fn descriptors_become_value_names_without_the_enum_prefix_or_unspecified() {
        let value = |name: &str, number: i32| EnumValueDescriptorProto {
            name: Some(name.to_owned()),
            number: Some(number),
            ..EnumValueDescriptorProto::default()
        };
        let set = FileDescriptorSet {
            file: vec![FileDescriptorProto {
                package: Some("p".to_owned()),
                enum_type: vec![EnumDescriptorProto {
                    name: Some("EndReason".to_owned()),
                    value: vec![
                        value("END_REASON_UNSPECIFIED", 0),
                        value("END_REASON_TAKEN_OVER", 2),
                    ],
                    ..EnumDescriptorProto::default()
                }],
                message_type: vec![DescriptorProto {
                    name: Some("Problem".to_owned()),
                    field: vec![FieldDescriptorProto {
                        name: Some("host_offline".to_owned()),
                        type_name: Some(".p.Problem.HostOffline".to_owned()),
                        oneof_index: Some(0),
                        ..FieldDescriptorProto::default()
                    }],
                    oneof_decl: vec![OneofDescriptorProto {
                        name: Some("problem".to_owned()),
                        ..OneofDescriptorProto::default()
                    }],
                    nested_type: vec![DescriptorProto {
                        name: Some("HostOffline".to_owned()),
                        ..DescriptorProto::default()
                    }],
                    ..DescriptorProto::default()
                }],
                ..FileDescriptorProto::default()
            }],
        };
        let protos = Protos::from_set(&set);
        assert_eq!(protos.enums[".p.EndReason"], vec!["taken_over".to_owned()]);
        assert_eq!(protos.messages[".p.Problem"][0].fields[0].name, "host_offline");
        assert!(protos.messages.contains_key(".p.Problem.HostOffline"));
    }

    const PLIST: &str = "<plist>\n<dict>\n\t<key>CFBundleURLName</key>\n\t<string>io.example</string>\n\t<key>NSCameraUsageDescription</key>\n\t<string>Scan &amp; connect</string>\n\t<key>CFBundleURLSchemes</key>\n\t<array/>\n</dict>\n</plist>\n";

    #[test]
    fn plist_strings_pair_each_key_with_the_string_that_follows_it() {
        assert_eq!(
            plist_strings(PLIST),
            vec![
                ("CFBundleURLName".to_owned(), "io.example".to_owned()),
                (
                    "NSCameraUsageDescription".to_owned(),
                    "Scan &amp; connect".to_owned()
                ),
            ]
        );
    }

    #[test]
    fn usage_descriptions_match_their_text_in_design_strings() {
        let catalog = catalog(&[(
            "en",
            "[info_plist]\nNSCameraUsageDescription = \"Scan & connect\"\n",
        )]);
        assert_eq!(
            info_plist_problems(&catalog, &[("iOS-Info.plist", PLIST.to_owned())]),
            Vec::<String>::new()
        );
    }

    #[test]
    fn a_usage_description_without_text_or_with_other_text_is_reported() {
        let empty = catalog(&[("en", "")]);
        assert_eq!(
            info_plist_problems(&empty, &[("iOS-Info.plist", PLIST.to_owned())]),
            vec!["iOS-Info.plist: NSCameraUsageDescription has no text in design/strings".to_owned()]
        );
        let other = catalog(&[("en", "[info_plist]\nNSCameraUsageDescription = \"Scan\"\n")]);
        assert_eq!(
            info_plist_problems(&other, &[("iOS-Info.plist", PLIST.to_owned())]),
            vec![
                "iOS-Info.plist: NSCameraUsageDescription differs from its text in design/strings".to_owned()
            ]
        );
    }

    #[test]
    fn a_usage_text_for_a_key_no_info_plist_has_is_reported() {
        let catalog = catalog(&[("en", "[info_plist]\nNSMicrophoneUsageDescription = \"Talk\"\n")]);
        let problems = info_plist_problems(&catalog, &[("iOS-Info.plist", PLIST.to_owned())]);
        assert!(
            problems.contains(
                &"info_plist.NSMicrophoneUsageDescription matches no key in an Info.plist".to_owned()
            )
        );
    }

    #[test]
    fn usage_texts_need_no_shell_reference() {
        let catalog = catalog(&[("en", "[info_plist]\nNSCameraUsageDescription = \"Scan\"\n")]);
        assert_eq!(unreferenced(&catalog, &[OS], ""), Vec::<String>::new());
    }
}
