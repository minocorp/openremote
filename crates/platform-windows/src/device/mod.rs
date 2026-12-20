mod languages;
#[cfg(windows)]
mod query;
mod screen;
#[cfg(windows)]
mod session_languages;

#[cfg(windows)]
pub use self::query::{device_name, preferred_languages, primary_screen};
pub use self::screen::PrimaryScreen;
#[cfg(windows)]
pub use self::session_languages::session_user_languages;
