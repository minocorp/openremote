use std::{fs, io, path::Path};

use openremote_proto::ui;
use prost::Message;
use prost_reflect::{DescriptorPool, DynamicMessage};

const DESCRIPTORS: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/ui.bin"));
const APP_STATE: &str = "openremote.ui.v1.AppState";

#[derive(Debug, thiserror::Error)]
pub(crate) enum FixtureError {
    #[error("could not read the fixture: {0}")]
    Read(#[from] io::Error),
    #[error("the embedded descriptors are broken: {0}")]
    Descriptors(#[from] prost_reflect::DescriptorError),
    #[error("the embedded descriptors have no AppState")]
    NoAppState,
    #[error("the fixture is not AppState JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("the fixture does not encode as AppState: {0}")]
    Decode(#[from] prost::DecodeError),
}

pub(crate) fn load(path: &Path) -> Result<ui::AppState, FixtureError> {
    parse(&fs::read_to_string(path)?)
}

fn parse(json: &str) -> Result<ui::AppState, FixtureError> {
    let pool = DescriptorPool::decode(DESCRIPTORS)?;
    let descriptor = pool
        .get_message_by_name(APP_STATE)
        .ok_or(FixtureError::NoAppState)?;
    let mut deserializer = serde_json::Deserializer::from_str(json);
    let message = DynamicMessage::deserialize(descriptor, &mut deserializer)?;
    deserializer.end()?;
    Ok(ui::AppState::decode(message.encode_to_vec().as_slice())?)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use openremote_proto::wire;

    use super::*;

    fn states() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../design/states/generated/en")
    }

    #[test]
    fn every_generated_state_loads_in_every_language() {
        for language in ["en", "ko"] {
            let dir = states().join("..").join(language);
            let mut loaded = 0;
            for entry in fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                let state = load(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
                assert_eq!(state.language, language, "{}", path.display());
                loaded += 1;
            }
            assert!(loaded > 0, "{}", dir.display());
        }
    }

    #[test]
    fn a_generated_state_carries_the_words_the_shell_shows() {
        let loaded = load(&states().join("session-awaiting-approval.json")).unwrap();
        let view = loaded.sessions[0].stage.clone().unwrap();
        assert_eq!(view.text, "Approve this device on Mac mini");
        assert_eq!(
            view.code.as_ref().map(|code| code.grouped.as_str()),
            Some("482 913")
        );
        assert_eq!(view.backdrop(), ui::StageBackdrop::Blurred);
    }

    #[test]
    fn enum_names_and_string_integers_become_values() {
        let state = load(&states().join("home-presence.json")).unwrap();
        assert_eq!(state.tailnet(), ui::TailnetStatus::Ready);
        let controlled = state
            .machines
            .iter()
            .find(|machine| machine.input_pulse == 17)
            .unwrap();
        assert_eq!(
            controlled.card.as_ref().and_then(|card| card.mark.clone()),
            Some(ui::card_face::Mark::Presence(ui::CardPresence {
                face: Some(ui::card_presence::Face::Device(wire::Os::Macos.into())),
                ring: true,
            }))
        );
        assert_eq!(controlled.thumbnail_version, 3);
    }

    #[test]
    fn a_session_fixture_carries_its_phase() {
        let state = load(&states().join("session-awaiting-approval.json")).unwrap();
        let phase = state.sessions[0]
            .phase
            .as_ref()
            .and_then(|phase| phase.phase.clone());
        assert_eq!(
            phase,
            Some(ui::session_phase::Phase::AwaitingApproval(
                ui::session_phase::AwaitingApproval::default()
            ))
        );
    }

    #[test]
    fn every_session_fixture_says_how_its_window_closes_and_what_input_it_takes() {
        use ui::InputCapture::{FullKeyboard, Unspecified, Window};
        use ui::intent::Intent::{CancelConnect, Disconnect};
        let table = [
            ("session-starting", CancelConnect(7), Unspecified),
            ("session-authenticating", CancelConnect(7), Unspecified),
            ("session-awaiting-approval", CancelConnect(7), Unspecified),
            ("session-awaiting-take-over", CancelConnect(7), Unspecified),
            ("session-streaming", Disconnect(7), Window),
            ("session-full-keyboard", Disconnect(7), FullKeyboard),
            ("session-streaming-view-only", Disconnect(7), Unspecified),
            ("session-reconnecting", Disconnect(7), Unspecified),
        ];
        for (name, close, capture) in table {
            let state = load(&states().join(format!("{name}.json"))).unwrap();
            let session = &state.sessions[0];
            assert_eq!(
                (
                    session.close.clone().and_then(|close| close.intent),
                    session.capture()
                ),
                (Some(close), capture),
                "{name}"
            );
        }
    }

    #[test]
    fn every_fixture_names_its_home_layout_and_brings_setup_steps_only_while_hosting_is_on() {
        for entry in fs::read_dir(states()).unwrap() {
            let path = entry.unwrap().path();
            let state = load(&path).unwrap();
            assert_ne!(state.home(), ui::HomeLayout::Unspecified, "{}", path.display());
            let hosting = state.host.as_ref().is_some_and(|host| host.enabled);
            let steps = state.setup.as_ref().map_or(0, |setup| setup.steps.len());
            assert!(hosting || steps == 0, "{}", path.display());
        }
    }

    #[test]
    fn json_that_is_not_an_app_state_is_refused() {
        assert!(matches!(parse("{\"machines\": 3}"), Err(FixtureError::Json(_))));
        assert!(matches!(parse("[]"), Err(FixtureError::Json(_))));
    }
}
