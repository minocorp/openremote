use std::{collections::BTreeMap, fmt::Write, fs, path::Path, path::PathBuf};

use anyhow::{Context, Result, bail};

use super::{Output, rustfmt, strings::xml_escape};

const TEXT_STYLES: [&str; 11] = [
    "large_title",
    "title",
    "title2",
    "title3",
    "headline",
    "subheadline",
    "body",
    "callout",
    "footnote",
    "caption",
    "caption2",
];

#[derive(Debug, Clone, PartialEq)]
enum Value {
    Number(f64),
    Milliseconds(u32),
    TextStyle(String),
}

#[derive(Debug, Default, PartialEq)]
struct Group {
    values: Vec<(String, Value)>,
    groups: Vec<(String, Group)>,
}

pub(super) fn swift(root: &Path) -> Result<Output> {
    let tokens = load(root)?;
    let mut out = String::from("import SwiftUI\n\nenum Tokens {\n");
    write_swift(&tokens, 1, &mut out);
    out.push_str("}\n");
    Ok(single(
        "apps/apple/Shared/Sources/Design/generated",
        "Tokens.swift",
        out,
    ))
}

pub(super) fn xaml(root: &Path) -> Result<Output> {
    let tokens = load(root)?;
    let mut out = String::from(concat!(
        "<ResourceDictionary\n",
        "    xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\"\n",
        "    xmlns:x=\"http://schemas.microsoft.com/winfx/2006/xaml\">\n",
    ));
    write_xaml(&tokens, "", &mut out);
    out.push_str("</ResourceDictionary>\n");
    Ok(single("apps/windows/App/generated", "Tokens.xaml", out))
}

pub(super) fn rust(root: &Path) -> Result<Output> {
    let tokens = load(root)?;
    let mut out = String::new();
    write_rust(&tokens, &mut out);
    Ok(single(
        "apps/linux/src/generated",
        "tokens.rs",
        rustfmt(root, &out)?,
    ))
}

fn single(dir: &str, name: &str, content: String) -> Output {
    Output {
        dir: PathBuf::from(dir),
        files: BTreeMap::from([(name.to_owned(), content.into_bytes())]),
    }
}

fn load(root: &Path) -> Result<Group> {
    let path = root.join("design/tokens.toml");
    let text = fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    parse(&text).with_context(|| format!("reading {}", path.display()))
}

fn parse(text: &str) -> Result<Group> {
    let table: toml::Table = text.parse()?;
    group("", &table)
}

fn group(path: &str, table: &toml::Table) -> Result<Group> {
    let mut result = Group::default();
    for (name, value) in table {
        let key = if path.is_empty() {
            name.clone()
        } else {
            format!("{path}.{name}")
        };
        match value {
            toml::Value::Table(inner) => result.groups.push((name.clone(), group(&key, inner)?)),
            other => result.values.push((name.clone(), self::value(&key, other)?)),
        }
    }
    Ok(result)
}

fn value(key: &str, value: &toml::Value) -> Result<Value> {
    if key.ends_with("_ms") {
        let milliseconds = value
            .as_integer()
            .with_context(|| format!("{key} must be whole milliseconds"))?;
        return Ok(Value::Milliseconds(u32::try_from(milliseconds)?));
    }
    match value {
        toml::Value::Integer(number) => Ok(Value::Number(f64::from(i32::try_from(*number)?))),
        toml::Value::Float(number) => Ok(Value::Number(*number)),
        toml::Value::String(text) if key.starts_with("type.") => {
            if !TEXT_STYLES.contains(&text.as_str()) {
                bail!("{key}: {text:?} is not one of {}", TEXT_STYLES.join(", "));
            }
            Ok(Value::TextStyle(text.clone()))
        }
        toml::Value::String(text) => {
            ratio(text).with_context(|| format!("{key}: expected a number or \"a:b\""))
        }
        _ => bail!("{key}: unsupported token value"),
    }
}

fn ratio(text: &str) -> Result<Value> {
    let (width, height) = text.split_once(':').context("not a ratio")?;
    let width: u16 = width.parse()?;
    let height: u16 = height.parse()?;
    Ok(Value::Number(f64::from(width) / f64::from(height)))
}

fn write_swift(group: &Group, depth: usize, out: &mut String) {
    let indent = "    ".repeat(depth);
    for (name, value) in &group.values {
        let _ = match value {
            Value::Number(number) => writeln!(out, "{indent}static let {}: CGFloat = {number}", camel(name)),
            Value::Milliseconds(milliseconds) => writeln!(
                out,
                "{indent}static let {}: TimeInterval = {}",
                camel(name.trim_end_matches("_ms")),
                f64::from(*milliseconds) / 1000.0
            ),
            Value::TextStyle(style) => {
                writeln!(
                    out,
                    "{indent}static let {}: Font.TextStyle = .{}",
                    camel(name),
                    camel(style)
                )
            }
        };
    }
    for (name, inner) in &group.groups {
        let _ = writeln!(out, "{indent}enum {} {{", swift_type(name));
        write_swift(inner, depth + 1, out);
        let _ = writeln!(out, "{indent}}}");
    }
}

fn swift_type(name: &str) -> String {
    if name == "type" {
        "Typography".to_owned()
    } else {
        pascal(name)
    }
}

fn write_xaml(group: &Group, prefix: &str, out: &mut String) {
    for (name, value) in &group.values {
        let key = format!("{prefix}{}", pascal(name));
        let _ = match value {
            Value::Number(number) => writeln!(out, "    <x:Double x:Key=\"{key}\">{number}</x:Double>"),
            Value::Milliseconds(milliseconds) => {
                writeln!(out, "    <x:Double x:Key=\"{key}\">{milliseconds}</x:Double>")
            }
            Value::TextStyle(style) => writeln!(
                out,
                "    <x:String x:Key=\"{key}\">{}</x:String>",
                xml_escape(style)
            ),
        };
    }
    for (name, inner) in &group.groups {
        write_xaml(inner, &format!("{prefix}{}", pascal(name)), out);
    }
}

fn write_rust(group: &Group, out: &mut String) {
    for (name, value) in &group.values {
        let constant = name.to_uppercase();
        let _ = match value {
            Value::Number(number) => writeln!(out, "pub(crate) const {constant}: f64 = {number:?};"),
            Value::Milliseconds(milliseconds) => {
                writeln!(out, "pub(crate) const {constant}: u32 = {milliseconds};")
            }
            Value::TextStyle(style) => writeln!(out, "pub(crate) const {constant}: &str = {style:?};"),
        };
    }
    for (name, inner) in &group.groups {
        let module = if name == "type" { "r#type" } else { name.as_str() };
        let _ = writeln!(out, "pub(crate) mod {module} {{");
        write_rust(inner, out);
        out.push_str("}\n");
    }
}

fn pascal(name: &str) -> String {
    name.split('_')
        .map(|part| {
            let mut characters = part.chars();
            characters
                .next()
                .map_or_default(|first| first.to_ascii_uppercase().to_string() + characters.as_str())
        })
        .collect()
}

fn camel(name: &str) -> String {
    let pascal = pascal(name);
    let mut characters = pascal.chars();
    characters
        .next()
        .map_or_default(|first| first.to_ascii_lowercase().to_string() + characters.as_str())
}

#[cfg(test)]
mod tests {
    use super::{Group, Value, camel, parse, pascal, write_rust, write_swift, write_xaml};

    const SAMPLE: &str = "[space]\nxs = 4\n[card]\naspect = \"16:10\"\n[presence.pulse]\nduration_ms = 600\nscale = 1.5\n[type]\ncard_title = \"headline\"\n";

    fn lookup<'a>(group: &'a Group, path: &str) -> &'a Value {
        let (groups, name) = path.rsplit_once('.').unwrap();
        let inner = groups.split('.').fold(group, |current, part| {
            &current
                .groups
                .iter()
                .find(|(candidate, _)| candidate == part)
                .unwrap()
                .1
        });
        &inner
            .values
            .iter()
            .find(|(candidate, _)| candidate == name)
            .unwrap()
            .1
    }

    #[test]
    fn integers_and_floats_become_numbers() {
        let tokens = parse("[space]\nxs = 4\n[presence]\ndim = 0.4\n").unwrap();
        assert_eq!(lookup(&tokens, "space.xs"), &Value::Number(4.0));
        assert_eq!(lookup(&tokens, "presence.dim"), &Value::Number(0.4));
    }

    #[test]
    fn keys_ending_in_ms_are_whole_milliseconds() {
        let tokens = parse("[motion]\nduration_ms = 350\n").unwrap();
        assert_eq!(lookup(&tokens, "motion.duration_ms"), &Value::Milliseconds(350));
        assert!(parse("[motion]\nduration_ms = 0.5\n").is_err());
    }

    #[test]
    fn ratios_are_divided_out() {
        let tokens = parse("[card]\naspect = \"16:10\"\n").unwrap();
        assert_eq!(lookup(&tokens, "card.aspect"), &Value::Number(1.6));
        assert!(parse("[card]\naspect = \"wide\"\n").is_err());
    }

    #[test]
    fn type_tokens_must_name_a_text_style() {
        assert!(parse("[type]\ncard_title = \"headline\"\n").is_ok());
        assert!(parse("[type]\ncard_title = \"huge\"\n").is_err());
    }

    #[test]
    fn swift_tokens_nest_enums_and_express_durations_in_seconds() {
        let mut out = String::new();
        write_swift(&parse(SAMPLE).unwrap(), 1, &mut out);
        assert!(out.contains("    enum Space {\n        static let xs: CGFloat = 4\n    }\n"));
        assert!(out.contains("static let aspect: CGFloat = 1.6\n"));
        assert!(out.contains("enum Pulse {\n            static let duration: TimeInterval = 0.6\n"));
        assert!(
            out.contains("enum Typography {\n        static let cardTitle: Font.TextStyle = .headline\n")
        );
    }

    #[test]
    fn xaml_keys_join_the_path_in_pascal_case() {
        let mut out = String::new();
        write_xaml(&parse(SAMPLE).unwrap(), "", &mut out);
        assert!(out.contains("<x:Double x:Key=\"PresencePulseDurationMs\">600</x:Double>"));
        assert!(out.contains("<x:String x:Key=\"TypeCardTitle\">headline</x:String>"));
    }

    #[test]
    fn rust_tokens_are_constants_in_nested_modules() {
        let mut out = String::new();
        write_rust(&parse(SAMPLE).unwrap(), &mut out);
        assert!(out.contains(
            "pub(crate) mod presence {\npub(crate) mod pulse {\npub(crate) const DURATION_MS: u32 = 600;"
        ));
        assert!(out.contains("pub(crate) mod r#type {\npub(crate) const CARD_TITLE: &str = \"headline\";"));
        assert!(out.contains("pub(crate) const XS: f64 = 4.0;"));
    }

    #[test]
    fn names_convert_between_cases() {
        assert_eq!(pascal("pulse_reduced"), "PulseReduced");
        assert_eq!(camel("large_title"), "largeTitle");
    }

    #[test]
    fn an_empty_file_has_no_tokens() {
        assert_eq!(parse("").unwrap(), Group::default());
    }
}
