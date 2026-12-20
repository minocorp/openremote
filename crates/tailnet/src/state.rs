use serde::{Deserialize, Deserializer};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BackendState {
    NoState,
    InUseOtherUser,
    NeedsLogin,
    NeedsMachineAuth,
    Stopped,
    Starting,
    Running,
    Unknown,
}

const BY_CODE: [BackendState; 7] = [
    BackendState::NoState,
    BackendState::InUseOtherUser,
    BackendState::NeedsLogin,
    BackendState::NeedsMachineAuth,
    BackendState::Stopped,
    BackendState::Starting,
    BackendState::Running,
];

impl BackendState {
    fn from_code(code: i64) -> Self {
        usize::try_from(code)
            .ok()
            .and_then(|index| BY_CODE.get(index))
            .copied()
            .unwrap_or(Self::Unknown)
    }

    fn from_name(name: &str) -> Self {
        BY_CODE
            .into_iter()
            .find(|state| state.name() == name)
            .unwrap_or(Self::Unknown)
    }

    fn name(self) -> &'static str {
        match self {
            Self::NoState => "NoState",
            Self::InUseOtherUser => "InUseOtherUser",
            Self::NeedsLogin => "NeedsLogin",
            Self::NeedsMachineAuth => "NeedsMachineAuth",
            Self::Stopped => "Stopped",
            Self::Starting => "Starting",
            Self::Running => "Running",
            Self::Unknown => "Unknown",
        }
    }
}

impl<'de> Deserialize<'de> for BackendState {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Encoded {
            Code(i64),
            Name(String),
        }
        Ok(match Encoded::deserialize(deserializer)? {
            Encoded::Code(code) => Self::from_code(code),
            Encoded::Name(name) => Self::from_name(&name),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: &str) -> BackendState {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn the_bus_sends_states_as_numbers_in_ipn_order() {
        for (code, state) in (0..).zip(BY_CODE) {
            assert_eq!(parse(&code.to_string()), state);
        }
    }

    #[test]
    fn the_status_sends_states_by_name() {
        for state in BY_CODE {
            assert_eq!(parse(&format!("\"{}\"", state.name())), state);
        }
    }

    #[test]
    fn states_from_a_newer_tailscale_are_unknown_rather_than_errors() {
        for json in ["7", "-1", "\"Hibernating\"", "\"Unknown\"", "\"running\""] {
            assert_eq!(parse(json), BackendState::Unknown, "{json}");
        }
    }
}
