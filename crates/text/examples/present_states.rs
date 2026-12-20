use std::env;
use std::error::Error;
use std::io::{Read, Write, stdin, stdout};

use openremote_proto::{Message, ui};
use openremote_text::{Language, present};

const USAGE: &str = "usage: present_states <language code> <now unix seconds> < states > worded states";

fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments = env::args().skip(1);
    let language = arguments
        .next()
        .as_deref()
        .and_then(Language::from_code)
        .ok_or(USAGE)?;
    let now_unix_s: i64 = arguments.next().ok_or(USAGE)?.parse()?;
    let mut input = Vec::new();
    stdin().read_to_end(&mut input)?;
    let mut remaining = input.as_slice();
    let mut output = Vec::new();
    while !remaining.is_empty() {
        let mut state = ui::AppState::decode_length_delimited(&mut remaining)?;
        present(&mut state, language, now_unix_s);
        state.encode_length_delimited(&mut output)?;
    }
    stdout().write_all(&output)?;
    Ok(())
}
