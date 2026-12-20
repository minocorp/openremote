use gtk4::gdk::prelude::*;
use gtk4::{gio, glib};
use openremote_media::{CallError, ClipboardData, ClipboardFormat};

use super::display_clipboard;
use super::main_thread::CLIPBOARD_WAIT;
use crate::mime::{decode, mimes_for};

const MAX_CLIPBOARD_BYTES: usize = 256 << 20;
const READ_CHUNK: usize = 64 << 10;

pub(super) async fn read(format: ClipboardFormat) -> Result<ClipboardData, CallError> {
    let bytes = glib::future_with_timeout(CLIPBOARD_WAIT, transfer(format))
        .await
        .map_err(|_| CallError::TimedOut)??;
    decode(format, bytes)
}

async fn transfer(format: ClipboardFormat) -> Result<Vec<u8>, CallError> {
    let (input, _) = display_clipboard()?
        .read_future(mimes_for(format), glib::Priority::DEFAULT)
        .await
        .map_err(|error| read_failed(&error))?;
    let mut data = Vec::new();
    loop {
        let chunk = input
            .read_bytes_future(READ_CHUNK, glib::Priority::DEFAULT)
            .await
            .map_err(|error| read_failed(&error))?;
        if chunk.is_empty() {
            return Ok(data);
        }
        data.extend_from_slice(&chunk);
        if data.len() > MAX_CLIPBOARD_BYTES {
            return Err(CallError::Failed("the clipboard content is too large".to_owned()));
        }
    }
}

fn read_failed(error: &glib::Error) -> CallError {
    match error.kind::<gio::IOErrorEnum>() {
        Some(gio::IOErrorEnum::NotSupported | gio::IOErrorEnum::NotFound) => CallError::NotFound,
        Some(gio::IOErrorEnum::TimedOut) => CallError::TimedOut,
        _ => CallError::Failed(error.message().to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clipboard_without_the_format_is_not_found_and_other_failures_keep_their_message() {
        let cases = [
            (gio::IOErrorEnum::NotSupported, CallError::NotFound),
            (gio::IOErrorEnum::NotFound, CallError::NotFound),
            (gio::IOErrorEnum::TimedOut, CallError::TimedOut),
            (
                gio::IOErrorEnum::BrokenPipe,
                CallError::Failed("the other program went away".to_owned()),
            ),
        ];
        for (kind, expected) in cases {
            let error = glib::Error::new(kind, "the other program went away");
            assert_eq!(read_failed(&error), expected, "{kind:?}");
        }
    }
}
