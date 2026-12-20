use std::fs;
use std::io;
use std::path::Path;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::error::BoxError;
use crate::{StoreError, write_atomic};

const SCHEMA: &str = "schema";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Json,
    Toml,
}

pub type Migration = fn(&mut Map<String, Value>);

pub trait Document: Serialize + DeserializeOwned + Default {
    const FORMAT: Format;
    const MIGRATIONS: &'static [Migration] = &[];
}

pub fn load<D: Document>(path: &Path) -> Result<D, StoreError> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(D::default()),
        Err(error) => return Err(StoreError::io(path)(error)),
    };
    let mut fields = parse(D::FORMAT, &bytes).map_err(malformed(path))?;
    let found = take_schema(&mut fields).ok_or_else(|| StoreError::MissingSchema {
        path: path.to_owned(),
    })?;
    let supported = schema::<D>();
    if found > supported {
        return Err(StoreError::TooNew {
            path: path.to_owned(),
            found,
            supported,
        });
    }
    migrate::<D>(&mut fields, found);
    serde_json::from_value(Value::Object(fields)).map_err(malformed(path))
}

pub fn save<D: Document>(path: &Path, document: &D) -> Result<(), StoreError> {
    let versioned = Versioned {
        schema: schema::<D>(),
        document,
    };
    let bytes = encode(D::FORMAT, &versioned).map_err(|source| StoreError::Encode {
        path: path.to_owned(),
        source,
    })?;
    write_atomic(path, &bytes)
}

#[derive(Serialize)]
struct Versioned<'a, D> {
    schema: u32,
    #[serde(flatten)]
    document: &'a D,
}

fn encode(format: Format, value: &impl Serialize) -> Result<Vec<u8>, BoxError> {
    match format {
        Format::Json => {
            let mut bytes = serde_json::to_vec_pretty(value)?;
            bytes.push(b'\n');
            Ok(bytes)
        }
        Format::Toml => Ok(toml::to_string(value)?.into_bytes()),
    }
}

fn parse(format: Format, bytes: &[u8]) -> Result<Map<String, Value>, BoxError> {
    match format {
        Format::Json => Ok(serde_json::from_slice(bytes)?),
        Format::Toml => Ok(toml::from_str(std::str::from_utf8(bytes)?)?),
    }
}

fn malformed<E: Into<BoxError>>(path: &Path) -> impl FnOnce(E) -> StoreError + '_ {
    move |source| StoreError::Malformed {
        path: path.to_owned(),
        source: source.into(),
    }
}

fn take_schema(fields: &mut Map<String, Value>) -> Option<u32> {
    let version = u32::try_from(fields.remove(SCHEMA)?.as_u64()?).ok()?;
    (version >= 1).then_some(version)
}

fn schema<D: Document>() -> u32 {
    D::MIGRATIONS.iter().fold(1, |version, _| version + 1)
}

fn migrate<D: Document>(fields: &mut Map<String, Value>, found: u32) {
    D::MIGRATIONS
        .iter()
        .zip(1..)
        .filter(|&(_, from)| from >= found)
        .for_each(|(migration, _)| migration(fields));
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;
    use serde_json::json;

    use super::*;

    #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
    struct Settings {
        save_last_screen: bool,
        data_saver: bool,
    }

    impl Document for Settings {
        const FORMAT: Format = Format::Json;
    }

    #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
    struct HostFile {
        enabled: bool,
        lock_on_end: Option<bool>,
        virtual_display: Option<Size>,
    }

    #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
    struct Size {
        width: u32,
        height: u32,
    }

    impl Document for HostFile {
        const FORMAT: Format = Format::Toml;
    }

    #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
    struct Machine {
        name: String,
        tags: Vec<String>,
    }

    impl Document for Machine {
        const FORMAT: Format = Format::Json;
        const MIGRATIONS: &'static [Migration] = &[rename_title_to_name, add_default_tags];
    }

    fn rename_title_to_name(fields: &mut Map<String, Value>) {
        if let Some(title) = fields.remove("title") {
            fields.insert("name".to_owned(), title);
        }
    }

    fn add_default_tags(fields: &mut Map<String, Value>) {
        fields.entry("tags").or_insert_with(|| json!(["migrated"]));
    }

    fn file_with(text: &str) -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("document");
        fs::write(&path, text).unwrap();
        (dir, path)
    }

    #[test]
    fn a_missing_file_loads_as_the_default_document() {
        let dir = tempfile::tempdir().unwrap();

        let settings: Settings = load(&dir.path().join("viewer/settings.json")).unwrap();

        assert_eq!(settings, Settings::default());
    }

    #[test]
    fn json_documents_round_trip_with_a_schema_field() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("viewer/settings.json");
        let settings = Settings {
            save_last_screen: true,
            data_saver: false,
        };

        save(&path, &settings).unwrap();

        let raw: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            raw,
            json!({"schema": 1, "save_last_screen": true, "data_saver": false})
        );
        assert_eq!(load::<Settings>(&path).unwrap(), settings);
    }

    #[test]
    fn toml_documents_round_trip_with_a_schema_key_and_omit_absent_options() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("host/host.toml");
        let host = HostFile {
            enabled: true,
            lock_on_end: None,
            virtual_display: Some(Size {
                width: 2560,
                height: 1440,
            }),
        };

        save(&path, &host).unwrap();

        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("schema = 1"), "{text}");
        assert!(!text.contains("lock_on_end"), "{text}");
        assert_eq!(load::<HostFile>(&path).unwrap(), host);
    }

    #[test]
    fn an_oldest_schema_file_runs_every_migration_in_order() {
        let (_dir, path) = file_with(r#"{"schema": 1, "title": "Mac mini"}"#);

        let machine: Machine = load(&path).unwrap();

        assert_eq!(
            machine,
            Machine {
                name: "Mac mini".to_owned(),
                tags: vec!["migrated".to_owned()]
            }
        );
    }

    #[test]
    fn migrations_already_applied_are_skipped() {
        let (_dir, path) = file_with(r#"{"schema": 2, "name": "Mac mini", "title": "stale"}"#);

        let machine: Machine = load(&path).unwrap();

        assert_eq!(
            machine,
            Machine {
                name: "Mac mini".to_owned(),
                tags: vec!["migrated".to_owned()]
            }
        );
    }

    #[test]
    fn a_current_schema_file_runs_no_migration() {
        let (_dir, path) = file_with(r#"{"schema": 3, "name": "Mac mini", "tags": []}"#);

        let machine: Machine = load(&path).unwrap();

        assert_eq!(
            machine,
            Machine {
                name: "Mac mini".to_owned(),
                tags: vec![]
            }
        );
    }

    #[test]
    fn saving_writes_the_schema_after_the_last_migration() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("machine.json");

        save(&path, &Machine::default()).unwrap();

        let raw: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(raw["schema"], json!(3));
    }

    #[test]
    fn a_newer_schema_is_refused_instead_of_misread() {
        let (_dir, path) = file_with(r#"{"schema": 4, "name": "Mac mini", "tags": []}"#);

        let error = load::<Machine>(&path).unwrap_err();

        assert!(
            matches!(
                error,
                StoreError::TooNew {
                    found: 4,
                    supported: 3,
                    ..
                }
            ),
            "{error:?}"
        );
    }

    #[test]
    fn a_missing_or_invalid_schema_is_refused() {
        for text in [
            r#"{"name": "x"}"#,
            r#"{"schema": 0}"#,
            r#"{"schema": "1"}"#,
            r#"{"schema": -1}"#,
        ] {
            let (_dir, path) = file_with(text);

            let error = load::<Machine>(&path).unwrap_err();

            assert!(
                matches!(error, StoreError::MissingSchema { .. }),
                "{text}: {error:?}"
            );
        }
    }

    #[test]
    fn malformed_content_is_reported_as_malformed() {
        for text in [
            "{not json",
            "[1, 2]",
            r#"{"schema": 1, "save_last_screen": "yes", "data_saver": false}"#,
        ] {
            let (_dir, path) = file_with(text);

            let error = load::<Settings>(&path).unwrap_err();

            assert!(matches!(error, StoreError::Malformed { .. }), "{text}: {error:?}");
        }
    }

    #[test]
    fn malformed_toml_is_reported_as_malformed() {
        let (_dir, path) = file_with("enabled = = true");

        let error = load::<HostFile>(&path).unwrap_err();

        assert!(matches!(error, StoreError::Malformed { .. }), "{error:?}");
    }

    #[test]
    fn unknown_fields_from_a_newer_writer_of_the_same_schema_are_ignored() {
        let (_dir, path) =
            file_with(r#"{"schema": 1, "save_last_screen": true, "data_saver": true, "future_option": 7}"#);

        let settings: Settings = load(&path).unwrap();

        assert_eq!(
            settings,
            Settings {
                save_last_screen: true,
                data_saver: true
            }
        );
    }
}
