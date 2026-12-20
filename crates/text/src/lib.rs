#![forbid(unsafe_code)]

mod generated {
    pub(crate) mod strings;
}
mod keys;
mod locale;
mod number;
mod person;
mod present;
mod since;
mod words;

pub use generated::strings::{Language, text};
pub use keys::problem_key;
pub use locale::{locale_language, preferred_language};
pub use present::{present, present_notice, session_activity};
