use std::collections::BTreeSet;
use std::sync::Arc;

use openremote_media::{CallError, HostInput, InputBackend, InputPolicy, RepeatPolicy};
use parking_lot::Mutex;

const LEFT_CONTROL: u32 = 0x0007_00E0;
const KEY_V: u32 = 0x0007_0019;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputCall {
    Inject(HostInput),
    TypeText(String),
    ReleaseAll,
    SecureAttention,
}

#[derive(Debug, Clone, Default)]
pub struct FakeInput {
    shared: Arc<Mutex<Shared>>,
}

#[derive(Debug)]
struct Shared {
    policy: InputPolicy,
    calls: Vec<InputCall>,
    untypable: BTreeSet<char>,
    inject_error: Option<CallError>,
    secure_attention: Result<(), CallError>,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            policy: InputPolicy {
                repeat: RepeatPolicy::OsGenerates,
                paste_shortcut: vec![LEFT_CONTROL, KEY_V],
            },
            calls: Vec::new(),
            untypable: BTreeSet::new(),
            inject_error: None,
            secure_attention: Err(CallError::Unsupported),
        }
    }
}

impl FakeInput {
    pub fn calls(&self) -> Vec<InputCall> {
        self.shared.lock().calls.clone()
    }

    pub fn set_policy(&self, policy: InputPolicy) {
        self.shared.lock().policy = policy;
    }

    pub fn refuse_chars(&self, chars: impl IntoIterator<Item = char>) {
        self.shared.lock().untypable.extend(chars);
    }

    pub fn set_inject_error(&self, error: Option<CallError>) {
        self.shared.lock().inject_error = error;
    }

    pub fn set_secure_attention(&self, result: Result<(), CallError>) {
        self.shared.lock().secure_attention = result;
    }
}

impl InputBackend for FakeInput {
    fn policy(&self) -> InputPolicy {
        self.shared.lock().policy.clone()
    }

    fn inject(&mut self, input: &HostInput) -> Result<(), CallError> {
        let mut shared = self.shared.lock();
        shared.calls.push(InputCall::Inject(*input));
        shared.inject_error.clone().map_or(Ok(()), Err)
    }

    fn type_text(&mut self, text: &str) -> Result<(), CallError> {
        let mut shared = self.shared.lock();
        shared.calls.push(InputCall::TypeText(text.to_owned()));
        if text.chars().any(|c| shared.untypable.contains(&c)) {
            Err(CallError::Unsupported)
        } else {
            Ok(())
        }
    }

    fn release_all(&mut self) {
        self.shared.lock().calls.push(InputCall::ReleaseAll);
    }

    fn secure_attention(&mut self) -> Result<(), CallError> {
        let mut shared = self.shared.lock();
        shared.calls.push(InputCall::SecureAttention);
        shared.secure_attention.clone()
    }
}

#[cfg(test)]
mod tests {
    use openremote_media::{MouseButton, PointerAt};

    use super::*;

    const KEY_A: HostInput = HostInput::Key {
        usage: 0x0007_0004,
        down: true,
    };

    #[test]
    fn typing_text_with_a_refused_character_is_unsupported_and_still_recorded() {
        let mut input = FakeInput::default();
        input.refuse_chars(['한', '😀']);
        assert_eq!(input.type_text("hello"), Ok(()));
        assert_eq!(input.type_text("안녕 한"), Err(CallError::Unsupported));
        assert_eq!(
            input.calls(),
            vec![
                InputCall::TypeText("hello".to_owned()),
                InputCall::TypeText("안녕 한".to_owned())
            ]
        );
    }

    #[test]
    fn injected_events_are_recorded_and_can_be_made_to_fail() {
        let mut input = FakeInput::default();
        let click = HostInput::Button {
            button: MouseButton::Left,
            down: true,
            at: PointerAt {
                display: 1,
                x: 10,
                y: 20,
            },
        };
        assert_eq!(input.inject(&KEY_A), Ok(()));
        input.set_inject_error(Some(CallError::PermissionDenied));
        assert_eq!(input.inject(&click), Err(CallError::PermissionDenied));
        input.release_all();
        assert_eq!(
            input.calls(),
            vec![
                InputCall::Inject(KEY_A),
                InputCall::Inject(click),
                InputCall::ReleaseAll
            ]
        );
    }

    #[test]
    fn secure_attention_is_unsupported_unless_scripted() {
        let mut input = FakeInput::default();
        assert_eq!(input.secure_attention(), Err(CallError::Unsupported));
        input.set_secure_attention(Ok(()));
        assert_eq!(input.secure_attention(), Ok(()));
    }

    #[test]
    fn the_default_policy_lets_the_os_repeat_and_pastes_with_control_v() {
        let input = FakeInput::default();
        assert_eq!(input.policy().repeat, RepeatPolicy::OsGenerates);
        assert_eq!(input.policy().paste_shortcut, vec![LEFT_CONTROL, KEY_V]);
        let host_repeats = InputPolicy {
            repeat: RepeatPolicy::HostGenerates {
                delay_ms: 500,
                interval_ms: 33,
            },
            paste_shortcut: vec![0x0007_00E3, KEY_V],
        };
        input.set_policy(host_repeats.clone());
        assert_eq!(input.policy(), host_repeats);
    }
}
