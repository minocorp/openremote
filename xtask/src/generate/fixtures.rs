use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use anyhow::{Context, Result, bail};
use prost::Message;
use prost_reflect::{DescriptorPool, DynamicMessage, MessageDescriptor, SerializeOptions, Value};

use super::{Output, scratch};

const STATES: &str = "design/states";
const GENERATED: &str = "design/states/generated";
const UP_FROM_GENERATED: &str = "../../";
const APP_STATE: &str = "openremote.ui.v1.AppState";
const NOW_UNIX_S: i64 = 1_797_612_000;
const LANGUAGES: [&str; 2] = ["en", "ko"];
const PRESENTER: [&str; 7] = [
    "run",
    "--quiet",
    "--package",
    "openremote-text",
    "--example",
    "present_states",
    "--",
];

pub(super) fn states(root: &Path) -> Result<Vec<Output>> {
    let descriptor = app_state(root)?;
    let mut names = Vec::new();
    let mut sources = Vec::new();
    for (name, text) in super::list(&root.join(STATES))? {
        if Path::new(&name)
            .extension()
            .is_some_and(|extension| extension == "json")
        {
            let mut state = decode(&descriptor, &text).with_context(|| format!("reading {STATES}/{name}"))?;
            relocate_thumbnails(&mut state);
            names.push(name);
            sources.push(state);
        }
    }
    let stream = join(&sources);
    LANGUAGES
        .into_iter()
        .map(|language| {
            let worded = split(&descriptor, &present(root, language, &stream)?)?;
            if worded.len() != names.len() {
                bail!(
                    "{PRESENTER:?} answered {} states for {}",
                    worded.len(),
                    names.len()
                );
            }
            let files = names
                .iter()
                .zip(&worded)
                .map(|(name, state)| Ok((name.clone(), encode(state)?)))
                .collect::<Result<BTreeMap<_, _>>>()?;
            Ok(Output {
                dir: PathBuf::from(GENERATED).join(language),
                files,
            })
        })
        .collect()
}

fn present(root: &Path, language: &str, states: &[u8]) -> Result<Vec<u8>> {
    let mut child = Command::new("cargo")
        .args(PRESENTER)
        .arg(language)
        .arg(NOW_UNIX_S.to_string())
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .context("running cargo")?;
    child
        .stdin
        .take()
        .context("the state presenter has no stdin")?
        .write_all(states)?;
    let output = child.wait_with_output()?;
    if !output.status.success() {
        bail!("cargo {} {language} failed", PRESENTER.join(" "));
    }
    Ok(output.stdout)
}

fn join(states: &[DynamicMessage]) -> Vec<u8> {
    states
        .iter()
        .flat_map(Message::encode_length_delimited_to_vec)
        .collect()
}

fn split(descriptor: &MessageDescriptor, mut stream: &[u8]) -> Result<Vec<DynamicMessage>> {
    let mut states = Vec::new();
    while !stream.is_empty() {
        let mut state = DynamicMessage::new(descriptor.clone());
        state.merge_length_delimited(&mut stream)?;
        states.push(state);
    }
    Ok(states)
}

fn relocate_thumbnails(state: &mut DynamicMessage) {
    let Some(Value::List(machines)) = state.get_field_by_name_mut("machines") else {
        return;
    };
    for machine in machines {
        if let Value::Message(machine) = machine
            && let Some(Value::String(path)) = machine.get_field_by_name_mut("thumbnail_path")
        {
            *path = relocated(path);
        }
    }
}

fn relocated(path: &str) -> String {
    if path.is_empty() || Path::new(path).is_absolute() {
        path.to_owned()
    } else {
        format!("{UP_FROM_GENERATED}{path}")
    }
}

fn app_state(root: &Path) -> Result<MessageDescriptor> {
    let dir = scratch(root, "fixtures")?;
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
    let pool = DescriptorPool::decode(fs::read(&descriptors)?.as_slice())?;
    pool.get_message_by_name(APP_STATE)
        .context("the descriptors have no AppState")
}

fn decode(descriptor: &MessageDescriptor, text: &[u8]) -> Result<DynamicMessage> {
    let mut deserializer = serde_json::Deserializer::from_slice(text);
    let message = DynamicMessage::deserialize(descriptor.clone(), &mut deserializer)?;
    deserializer.end()?;
    Ok(message)
}

fn encode(state: &DynamicMessage) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut serializer = serde_json::Serializer::pretty(&mut out);
    state.serialize_with_options(&mut serializer, &SerializeOptions::new())?;
    out.push(b'\n');
    Ok(out)
}

#[cfg(test)]
mod tests {
    use prost_types::field_descriptor_proto::{Label, Type};
    use prost_types::{DescriptorProto, FieldDescriptorProto, FileDescriptorProto, FileDescriptorSet};

    use super::*;

    fn field(name: &str, kind: Type, label: Label, message: Option<&str>) -> FieldDescriptorProto {
        FieldDescriptorProto {
            name: Some(name.to_owned()),
            number: Some(1),
            r#type: Some(kind.into()),
            label: Some(label.into()),
            type_name: message.map(str::to_owned),
            json_name: None,
            ..FieldDescriptorProto::default()
        }
    }

    fn message(name: &str, field: FieldDescriptorProto) -> DescriptorProto {
        DescriptorProto {
            name: Some(name.to_owned()),
            field: vec![field],
            ..DescriptorProto::default()
        }
    }

    fn app_state() -> MessageDescriptor {
        let file = FileDescriptorProto {
            name: Some("states.proto".to_owned()),
            package: Some("fixture".to_owned()),
            syntax: Some("proto3".to_owned()),
            message_type: vec![
                message(
                    "Machine",
                    field("thumbnail_path", Type::String, Label::Optional, None),
                ),
                message(
                    "AppState",
                    field(
                        "machines",
                        Type::Message,
                        Label::Repeated,
                        Some(".fixture.Machine"),
                    ),
                ),
            ],
            ..FileDescriptorProto::default()
        };
        DescriptorPool::from_file_descriptor_set(FileDescriptorSet { file: vec![file] })
            .unwrap()
            .get_message_by_name("fixture.AppState")
            .unwrap()
    }

    fn state(json: &str) -> DynamicMessage {
        decode(&app_state(), json.as_bytes()).unwrap()
    }

    #[test]
    fn thumbnail_paths_reach_back_to_the_hand_written_states() {
        assert_eq!(relocated("thumbnails/code.png"), "../../thumbnails/code.png");
        assert_eq!(relocated(""), "");
        assert_eq!(relocated("/data/thumbnails/a.png"), "/data/thumbnails/a.png");
    }

    #[test]
    fn every_machine_of_a_state_gets_its_thumbnail_relocated() {
        let mut moved = state(
            r#"{"machines": [{"thumbnailPath": "thumbnails/code.png"}, {}, {"thumbnailPath": "/data/a.png"}]}"#,
        );

        relocate_thumbnails(&mut moved);

        assert_eq!(
            String::from_utf8(encode(&moved).unwrap()).unwrap(),
            "{\n  \"machines\": [\n    {\n      \"thumbnailPath\": \"../../thumbnails/code.png\"\n    },\n    {},\n    {\n      \"thumbnailPath\": \"/data/a.png\"\n    }\n  ]\n}\n"
        );
    }

    #[test]
    fn states_cross_to_the_presenter_and_back_whole_and_in_order() {
        let states = [
            state(r#"{"machines": [{"thumbnailPath": "a.png"}]}"#),
            state("{}"),
            state(r#"{"machines": [{}, {"thumbnailPath": "b.png"}]}"#),
        ];

        let crossed = split(&app_state(), &join(&states)).unwrap();

        let json = |states: &[DynamicMessage]| -> Vec<Vec<u8>> {
            states.iter().map(|state| encode(state).unwrap()).collect()
        };
        assert_eq!(json(&crossed), json(&states));
    }

    #[test]
    fn a_cut_off_answer_from_the_presenter_is_an_error() {
        let stream = join(&[state(r#"{"machines": [{"thumbnailPath": "a.png"}]}"#)]);

        assert!(split(&app_state(), &stream[..stream.len() - 1]).is_err());
    }
}
