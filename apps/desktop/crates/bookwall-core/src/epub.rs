//! EPUB books, rendered by foliate-js inside a web view the application hosts.
//!
//! This module is the host's side of the glue in `apps/shared/foliate/reader.js`:
//! the commands sent to it, the events it reports, and the reader state between.

mod protocol;
mod session;
mod settings;

pub use protocol::{EpubCommand, EpubEvent, EpubEventError, EpubTocEntry};
pub use session::{EpubEffect, EpubSession, EpubStatus};
pub use settings::{EpubFont, EpubSettings, EpubTheme, FontSize, WritingMode};

/// The web view that runs the glue. The boundary behind which the web
/// engine sits.
pub trait EpubHost {
    fn send(&self, command: &EpubCommand);
}

/// Where an EPUB was left.
#[derive(Debug, Clone, PartialEq)]
pub struct EpubPosition {
    /// An EPUB CFI, interoperable with the server's web reader.
    pub cfi: String,
    /// How far through the book the position is, from 0 to 1.
    pub fraction: f64,
}
