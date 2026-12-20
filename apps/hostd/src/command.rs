use std::ffi::OsString;

pub(crate) const USAGE: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Command {
    UserDaemon,
    SystemDaemon,
    Service,
    Agent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Unrecognised;

pub(crate) fn parse(arguments: impl IntoIterator<Item = OsString>) -> Result<Command, Unrecognised> {
    let arguments: Vec<OsString> = arguments.into_iter().collect();
    let words: Vec<&str> = arguments
        .iter()
        .map(|argument| argument.to_str().ok_or(Unrecognised))
        .collect::<Result<_, _>>()?;
    match words.as_slice() {
        [] => Ok(Command::UserDaemon),
        ["--system"] => Ok(Command::SystemDaemon),
        ["service"] => Ok(Command::Service),
        ["agent"] => Ok(Command::Agent),
        _ => Err(Unrecognised),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(words: &[&str]) -> Result<Command, Unrecognised> {
        parse(words.iter().map(OsString::from))
    }

    #[test]
    fn each_documented_command_line_selects_its_mode() {
        let cases: [(&[&str], Command); 4] = [
            (&[], Command::UserDaemon),
            (&["--system"], Command::SystemDaemon),
            (&["service"], Command::Service),
            (&["agent"], Command::Agent),
        ];
        for (words, expected) in cases {
            assert_eq!(parsed(words), Ok(expected), "{words:?}");
        }
    }

    #[test]
    fn anything_else_is_refused() {
        let cases: [&[&str]; 6] = [
            &["--user"],
            &["agent", "1"],
            &["service", "--system"],
            &["--system", "--system"],
            &["system"],
            &["Service"],
        ];
        for words in cases {
            assert_eq!(parsed(words), Err(Unrecognised), "{words:?}");
        }
    }
}
