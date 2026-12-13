//! Reader windows: one book each.

mod epub;
#[cfg(feature = "webkit")]
mod epub_view;
mod input;
mod origin;
mod page_view;
mod pages;
mod progress;
mod settings_panel;
pub(crate) mod texture;
mod thumbnail_grid;
mod thumbnails;
mod toc_panel;
mod window;

pub use epub::{EpubReader, EpubSettingChange};
pub use origin::{BookOrigin, RemoteBook, RemoteOpen};
pub use window::{ReaderInit, ReaderInput, ReaderOutput, ReaderWindow, SettingChange, SettingKind};
