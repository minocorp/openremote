use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};

use super::{Output, json::Json, rustfmt};

const SOURCE_LANGUAGE: &str = "en";
const WINDOWS_REGIONS: [(&str, &str); 2] = [("en", "en-US"), ("ko", "ko-KR")];
pub(crate) const INFO_PLIST: &str = "info_plist.";
pub(crate) const PARTICLES: [&str; 5] = ["이/가", "을/를", "은/는", "과/와", "으로/로"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Leaf {
    Text(String),
    Silent,
}

pub(crate) type Strings = BTreeMap<String, Leaf>;

#[derive(Debug, Default)]
pub(crate) struct Catalog {
    pub(crate) languages: BTreeMap<String, Strings>,
}

impl Catalog {
    pub(crate) fn keys(&self) -> BTreeSet<&str> {
        self.languages
            .values()
            .flat_map(|strings| strings.keys().map(String::as_str))
            .collect()
    }

    fn texts(&self, code: &str) -> impl Iterator<Item = (&str, &str)> {
        self.languages
            .get(code)
            .into_iter()
            .flatten()
            .filter(|(key, _)| shell_key(key).is_some())
            .filter_map(|(key, leaf)| match leaf {
                Leaf::Text(text) => Some((key.as_str(), text.as_str())),
                Leaf::Silent => None,
            })
    }

    pub(crate) fn source_text(&self, key: &str) -> Option<&str> {
        match self.languages.get(SOURCE_LANGUAGE)?.get(key)? {
            Leaf::Text(text) => Some(text),
            Leaf::Silent => None,
        }
    }
}

fn shell_key(key: &str) -> Option<&str> {
    (!key.starts_with(INFO_PLIST)).then_some(key)
}

pub(crate) fn info_plist_key(key: &str) -> Option<&str> {
    key.strip_prefix(INFO_PLIST)
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Placeholder {
    pub(crate) name: String,
    pub(crate) particle: Option<String>,
}

pub(crate) fn load(root: &Path) -> Result<Catalog> {
    let dir = root.join("design/strings");
    let mut catalog = Catalog::default();
    for entry in fs::read_dir(&dir).with_context(|| format!("reading {}", dir.display()))? {
        let path = entry?.path();
        let Some(code) = path.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        if path.extension().is_some_and(|extension| extension == "toml") {
            let text = fs::read_to_string(&path)?;
            let strings = parse(&text).with_context(|| format!("reading {}", path.display()))?;
            catalog.languages.insert(code.to_owned(), strings);
        }
    }
    Ok(catalog)
}

pub(crate) fn parse(text: &str) -> Result<Strings> {
    let table: toml::Table = text.parse()?;
    let mut strings = Strings::new();
    flatten("", &table, &mut strings)?;
    Ok(strings)
}

fn flatten(prefix: &str, table: &toml::Table, strings: &mut Strings) -> Result<()> {
    for (name, value) in table {
        let key = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}.{name}")
        };
        match value {
            toml::Value::String(text) => {
                strings.insert(key, Leaf::Text(text.clone()));
            }
            toml::Value::Boolean(true) if name == "silent" => {
                strings.insert(key, Leaf::Silent);
            }
            toml::Value::Table(inner) => flatten(&key, inner, strings)?,
            _ => bail!("{key}: only strings, tables and silent = true are allowed"),
        }
    }
    Ok(())
}

pub(crate) fn placeholders(template: &str) -> Result<Vec<Placeholder>> {
    let mut found = Vec::new();
    let mut rest = template;
    while let Some(open) = rest.find(['{', '}']) {
        let tail = rest[open..]
            .strip_prefix('{')
            .with_context(|| format!("unmatched }} in {template:?}"))?;
        let close = tail
            .find(['{', '}'])
            .with_context(|| format!("unclosed {{ in {template:?}"))?;
        let inner = tail[..close].to_owned();
        if !tail[close..].starts_with('}') {
            bail!("nested {{ in {template:?}");
        }
        found.push(placeholder(&inner).with_context(|| format!("in {template:?}"))?);
        rest = &tail[close + 1..];
    }
    Ok(found)
}

fn placeholder(inner: &str) -> Result<Placeholder> {
    let (name, particle) = match inner.split_once(':') {
        Some((name, particle)) => (name, Some(particle)),
        None => (inner, None),
    };
    if name.is_empty()
        || !name
            .chars()
            .all(|character| character.is_ascii_lowercase() || character == '_')
    {
        bail!("placeholder name {name:?} must be snake_case");
    }
    if let Some(particle) = particle.filter(|particle| !PARTICLES.contains(particle)) {
        bail!(
            "unknown particle {particle:?}; use one of {}",
            PARTICLES.join(", ")
        );
    }
    Ok(Placeholder {
        name: name.to_owned(),
        particle: particle.map(str::to_owned),
    })
}

pub(super) fn rust(root: &Path) -> Result<Output> {
    let catalog = load(root)?;
    let source = rustfmt(root, &rust_source(&catalog))?;
    Ok(single(
        "crates/text/src/generated",
        "strings.rs",
        source.into_bytes(),
    ))
}

pub(super) fn apple(root: &Path) -> Result<Output> {
    let catalog = load(root)?;
    let content = xcstrings(&catalog, shell_key).to_xcode();
    Ok(single(
        "apps/apple/Shared/Sources/Design/generated",
        "Localizable.xcstrings",
        content.into_bytes(),
    ))
}

pub(super) fn apple_info_plist(root: &Path) -> Result<Output> {
    let catalog = load(root)?;
    let content = xcstrings(&catalog, info_plist_key).to_xcode();
    Ok(single(
        "apps/apple/Shared/Resources/generated",
        "InfoPlist.xcstrings",
        content.into_bytes(),
    ))
}

pub(super) fn windows(root: &Path, code: &str) -> Result<Output> {
    let catalog = load(root)?;
    let region = WINDOWS_REGIONS
        .iter()
        .find_map(|(language, region)| (*language == code).then_some(*region))
        .with_context(|| format!("no Windows region for language {code:?}"))?;
    let dir = format!("apps/windows/App/generated/Strings/{region}");
    Ok(single(&dir, "Resources.resw", resw(&catalog, code).into_bytes()))
}

fn single(dir: &str, name: &str, content: Vec<u8>) -> Output {
    Output {
        dir: PathBuf::from(dir),
        files: BTreeMap::from([(name.to_owned(), content)]),
    }
}

fn xcstrings(catalog: &Catalog, entry: fn(&str) -> Option<&str>) -> Json {
    let strings = catalog
        .keys()
        .into_iter()
        .filter_map(|key| {
            let name = entry(key)?;
            let localizations: Vec<(String, Json)> = catalog
                .languages
                .iter()
                .filter_map(|(code, strings)| match strings.get(key) {
                    Some(Leaf::Text(text)) => Some((code.clone(), string_unit(text))),
                    _ => None,
                })
                .collect();
            (!localizations.is_empty()).then(|| {
                let value = Json::object([
                    ("extractionState", Json::text("manual")),
                    ("localizations", Json::Object(localizations)),
                ]);
                (name.to_owned(), value)
            })
        })
        .collect();
    Json::object([
        ("sourceLanguage", Json::text(SOURCE_LANGUAGE)),
        ("strings", Json::Object(strings)),
        ("version", Json::text("1.0")),
    ])
}

fn string_unit(text: &str) -> Json {
    Json::object([(
        "stringUnit",
        Json::object([("state", Json::text("translated")), ("value", Json::text(text))]),
    )])
}

fn resw(catalog: &Catalog, code: &str) -> String {
    let mut out = String::from(RESW_HEADER);
    for (key, text) in catalog.texts(code) {
        let _ = writeln!(
            out,
            "  <data name=\"{}\" xml:space=\"preserve\">\n    <value>{}</value>\n  </data>",
            xml_escape(key),
            xml_escape(text)
        );
    }
    out.push_str("</root>\n");
    out
}

pub(crate) fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn rust_source(catalog: &Catalog) -> String {
    let codes: Vec<&str> = catalog.languages.keys().map(String::as_str).collect();
    let mut out = String::from("#[derive(Debug, Clone, Copy, PartialEq, Eq)]\npub enum Language {\n");
    for code in &codes {
        let _ = writeln!(out, "    {},", variant(code));
    }
    out.push_str(
        "}\n\nimpl Language {\n    pub fn from_code(code: &str) -> Option<Self> {\n        match code {\n",
    );
    for code in &codes {
        let _ = writeln!(out, "            {code:?} => Some(Self::{}),", variant(code));
    }
    out.push_str("            _ => None,\n        }\n    }\n\n    pub fn code(self) -> &'static str {\n        match self {\n");
    for code in &codes {
        let _ = writeln!(out, "            Self::{} => {code:?},", variant(code));
    }
    out.push_str("        }\n    }\n}\n\n");
    out.push_str("pub fn text(language: Language, key: &str) -> Option<&'static str> {\n    let table = match language {\n");
    for code in &codes {
        let _ = writeln!(
            out,
            "        Language::{} => {},",
            variant(code),
            code.to_uppercase()
        );
    }
    out.push_str("    };\n    table.binary_search_by(|(candidate, _)| candidate.cmp(&key)).ok().map(|index| table[index].1)\n}\n\n");
    for code in &codes {
        let _ = writeln!(out, "const {}: &[(&str, &str)] = &[", code.to_uppercase());
        for (key, text) in catalog.texts(code) {
            let _ = writeln!(out, "    ({key:?}, {text:?}),");
        }
        out.push_str("];\n\n");
    }
    out.push_str(RUST_RUNTIME);
    out.push_str(&rust_tests(&codes));
    out
}

fn variant(code: &str) -> String {
    let mut characters = code.chars();
    characters
        .next()
        .map_or_default(|first| first.to_ascii_uppercase().to_string() + characters.as_str())
}

fn rust_tests(codes: &[&str]) -> String {
    let tables = codes
        .iter()
        .map(|code| code.to_uppercase())
        .collect::<Vec<_>>()
        .join(", ");
    RUST_TESTS.replace("TABLES", &tables)
}

const RESW_HEADER: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<root>
  <resheader name="resmimetype">
    <value>text/microsoft-resx</value>
  </resheader>
  <resheader name="version">
    <value>2.0</value>
  </resheader>
  <resheader name="reader">
    <value>System.Resources.ResXResourceReader, System.Windows.Forms, Version=4.0.0.0, Culture=neutral, PublicKeyToken=b77a5c561934e089</value>
  </resheader>
  <resheader name="writer">
    <value>System.Resources.ResXResourceWriter, System.Windows.Forms, Version=4.0.0.0, Culture=neutral, PublicKeyToken=b77a5c561934e089</value>
  </resheader>
"#;

const RUST_RUNTIME: &str = r#"pub(crate) fn render(language: Language, key: &str, args: &[(&str, &str)]) -> Option<String> {
    text(language, key).map(|template| fill(template, args))
}

fn fill(template: &str, args: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some((before, inner, after)) = split_placeholder(rest) {
        out.push_str(before);
        let (name, particle) = inner.split_once(':').unwrap_or((inner, ""));
        let value = args.iter().find(|(key, _)| *key == name).map_or("", |(_, value)| *value);
        out.push_str(value);
        out.push_str(particle_for(value, particle));
        rest = after;
    }
    out.push_str(rest);
    out
}

fn split_placeholder(text: &str) -> Option<(&str, &str, &str)> {
    let (before, tail) = text.split_once('{')?;
    let (inner, after) = tail.split_once('}')?;
    Some((before, inner, after))
}

fn particle_for<'a>(word: &str, particle: &'a str) -> &'a str {
    let Some((after_consonant, after_vowel)) = particle.split_once('/') else {
        return particle;
    };
    match final_consonant(word) {
        Some(RIEUL) if after_vowel == "로" => after_vowel,
        Some(_) => after_consonant,
        None => after_vowel,
    }
}

const HANGUL_FIRST: u32 = 0xAC00;
const HANGUL_COUNT: u32 = 11_172;
const FINAL_COUNT: u32 = 28;
const RIEUL: u32 = 8;

fn final_consonant(word: &str) -> Option<u32> {
    let offset = u32::from(word.chars().last()?).checked_sub(HANGUL_FIRST)?;
    let index = (offset < HANGUL_COUNT).then_some(offset % FINAL_COUNT)?;
    (index != 0).then_some(index)
}
"#;

const RUST_TESTS: &str = r#"
#[cfg(test)]
mod tests {
    use super::{Language, TABLES, fill, render, text};

    #[test]
    fn a_name_ending_in_a_final_consonant_takes_the_first_particle() {
        assert_eq!(fill("{name:이/가}", &[("name", "작업실")]), "작업실이");
        assert_eq!(fill("{name:은/는}", &[("name", "집")]), "집은");
    }

    #[test]
    fn a_name_ending_in_a_vowel_takes_the_second_particle() {
        assert_eq!(fill("{name:이/가}", &[("name", "홈서버")]), "홈서버가");
        assert_eq!(fill("{name:과/와}", &[("name", "홈서버")]), "홈서버와");
    }

    #[test]
    fn a_final_rieul_takes_ro_rather_than_euro() {
        assert_eq!(fill("{name:으로/로}", &[("name", "작업실")]), "작업실로");
        assert_eq!(fill("{name:으로/로}", &[("name", "집")]), "집으로");
        assert_eq!(fill("{name:으로/로}", &[("name", "서버")]), "서버로");
    }

    #[test]
    fn a_name_ending_in_latin_letters_or_digits_takes_the_second_particle() {
        assert_eq!(fill("{name:이/가}", &[("name", "게임 PC")]), "게임 PC가");
        assert_eq!(fill("{name:을/를}", &[("name", "Mac mini 2")]), "Mac mini 2를");
    }

    #[test]
    fn placeholders_without_particles_are_replaced_verbatim() {
        assert_eq!(fill("{user}의 {device}", &[("user", "민수"), ("device", "iPad")]), "민수의 iPad");
    }

    #[test]
    fn a_missing_argument_leaves_the_placeholder_empty() {
        assert_eq!(fill("[{name}]", &[]), "[]");
    }

    #[test]
    fn an_unknown_key_has_no_text() {
        assert_eq!(text(Language::En, "no.such.key"), None);
        assert_eq!(render(Language::Ko, "no.such.key", &[]), None);
    }

    #[test]
    fn language_codes_map_to_languages() {
        assert_eq!(Language::from_code("ko"), Some(Language::Ko));
        assert_eq!(Language::from_code("xx"), None);
    }

    #[test]
    fn every_language_names_its_own_code() {
        for language in [Language::En, Language::Ko] {
            assert_eq!(Language::from_code(language.code()), Some(language));
        }
    }

    #[test]
    fn every_table_is_sorted_so_lookups_find_every_key() {
        for table in [TABLES] {
            assert!(table.windows(2).all(|pair| pair[0].0 < pair[1].0));
        }
    }

}
"#;

#[cfg(test)]
mod tests {
    use super::{
        Catalog, Leaf, Placeholder, info_plist_key, parse, placeholders, resw, rust_source, shell_key,
        xcstrings,
    };

    fn catalog(languages: &[(&str, &str)]) -> Catalog {
        let mut catalog = Catalog::default();
        for (code, text) in languages {
            catalog.languages.insert((*code).to_owned(), parse(text).unwrap());
        }
        catalog
    }

    #[test]
    fn nested_tables_flatten_into_dotted_keys() {
        let strings =
            parse("[problem.host_offline]\ntitle = \"꺼짐\"\n[end.viewer_left]\nsilent = true\n").unwrap();
        assert_eq!(
            strings.get("problem.host_offline.title"),
            Some(&Leaf::Text("꺼짐".to_owned()))
        );
        assert_eq!(strings.get("end.viewer_left.silent"), Some(&Leaf::Silent));
    }

    #[test]
    fn values_other_than_strings_and_silent_are_rejected() {
        assert!(parse("[home]\ntitle = 3\n").is_err());
        assert!(parse("[end.viewer_left]\nsilent = false\n").is_err());
    }

    #[test]
    fn placeholders_carry_their_particles() {
        let found = placeholders("{name:이/가} {owner}").unwrap();
        assert_eq!(
            found,
            vec![
                Placeholder {
                    name: "name".to_owned(),
                    particle: Some("이/가".to_owned())
                },
                Placeholder {
                    name: "owner".to_owned(),
                    particle: None
                },
            ]
        );
    }

    #[test]
    fn malformed_placeholders_are_rejected() {
        for template in ["{name", "name}", "{na{me}}", "{Name}", "{name:에/에}", "{}"] {
            assert!(placeholders(template).is_err(), "{template}");
        }
    }

    #[test]
    fn the_string_catalog_lists_every_language_under_each_key() {
        let catalog = catalog(&[
            ("en", "[home]\ntitle = \"Computers\"\n"),
            ("ko", "[home]\ntitle = \"컴퓨터\"\n"),
        ]);
        let text = xcstrings(&catalog, shell_key).to_xcode();
        assert!(text.contains("\"home.title\" : {"));
        assert!(text.contains("\"value\" : \"Computers\""));
        assert!(text.contains("\"value\" : \"컴퓨터\""));
        assert!(text.starts_with("{\n  \"sourceLanguage\" : \"en\""));
    }

    #[test]
    fn silent_entries_have_no_string_catalog_entry() {
        let catalog = catalog(&[("en", "[end.viewer_left]\nsilent = true\n")]);
        assert!(!xcstrings(&catalog, shell_key).to_xcode().contains("viewer_left"));
    }

    #[test]
    fn usage_descriptions_go_only_to_the_info_plist_catalog_under_their_plist_keys() {
        let catalog = catalog(&[
            (
                "en",
                "[home]\ntitle = \"Computers\"\n[info_plist]\nNSCameraUsageDescription = \"Scan the code\"\n",
            ),
            (
                "ko",
                "[home]\ntitle = \"컴퓨터\"\n[info_plist]\nNSCameraUsageDescription = \"코드를 읽어요\"\n",
            ),
        ]);
        let info_plist = xcstrings(&catalog, info_plist_key).to_xcode();
        assert!(info_plist.contains("\"NSCameraUsageDescription\" : {"));
        assert!(info_plist.contains("\"value\" : \"코드를 읽어요\""));
        assert!(!info_plist.contains("home.title"));
        let localizable = xcstrings(&catalog, shell_key).to_xcode();
        assert!(!localizable.contains("UsageDescription"));
        assert!(!resw(&catalog, "en").contains("UsageDescription"));
        assert!(!rust_source(&catalog).contains("UsageDescription"));
    }

    #[test]
    fn resource_files_escape_markup() {
        let catalog = catalog(&[("en", "[home]\ntitle = \"A & <B>\"\n")]);
        assert!(resw(&catalog, "en").contains("<value>A &amp; &lt;B&gt;</value>"));
    }
}
