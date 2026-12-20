use std::path::Path;

use anyhow::{Context, Result};
use cbindgen::{Builder, Config, Language, Style};

use super::Output;

pub(super) fn header(root: &Path) -> Result<Output> {
    let mut config = Config {
        language: Language::C,
        pragma_once: true,
        sys_includes: vec!["stddef.h".to_owned(), "stdint.h".to_owned()],
        no_includes: true,
        usize_is_size_t: true,
        style: Style::Type,
        documentation: false,
        ..Config::default()
    };
    config
        .export
        .rename
        .insert("OnMessage".to_owned(), "openremote_on_message".to_owned());
    let mut bytes = Vec::new();
    Builder::new()
        .with_crate(root.join("crates/ffi"))
        .with_config(config)
        .generate()
        .context("generating the C header for crates/ffi")?
        .write(&mut bytes);
    Ok(Output {
        dir: "crates/ffi/generated".into(),
        files: [("openremote.h".to_owned(), bytes)].into(),
    })
}
