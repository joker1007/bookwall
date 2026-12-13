//! Reader windows: one book each.

mod epub;
#[cfg(feature = "webkit")]
mod epub_view;
mod input;
mod page_view;
mod pages;
mod progress;
mod settings_panel;
mod texture;
mod thumbnail_grid;
mod thumbnails;
mod toc_panel;
mod window;

pub use epub::{EpubReader, EpubSettingChange};
pub use window::{ReaderInit, ReaderInput, ReaderWindow, SettingChange, SettingKind};
