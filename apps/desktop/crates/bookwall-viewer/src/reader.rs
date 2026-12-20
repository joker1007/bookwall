//! Reader windows: one book each.

mod epub;
#[cfg(feature = "webkit")]
mod epub_view;
mod font_row;
mod input;
mod origin;
mod page_view;
mod pages;
mod preferences;
mod progress;
mod settings_panel;
pub(crate) mod texture;
mod thumbnail_grid;
mod thumbnails;
mod toc_panel;
mod window;

pub use epub::{EpubReader, EpubSettingChange};
pub use origin::{BookOrigin, RemoteBook, RemoteOpen};
pub(crate) use preferences::preferences_button;
pub use preferences::{Preferences, PreferencesInit, PreferencesInput, PreferencesOutput};
pub use window::{ReaderInit, ReaderInput, ReaderOutput, ReaderWindow, SettingChange, SettingKind};
