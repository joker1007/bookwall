//! A book opened for reading, wherever it is stored.

use std::path::PathBuf;
use std::sync::Arc;

use crate::pdf::TocEntry;
use crate::source::PageSource;

#[derive(Debug, Clone)]
pub enum OpenBook {
    /// A book read page by page: images, or the rendered pages of a PDF.
    Pages {
        source: Arc<dyn PageSource>,
        /// The page the book was opened at, such as the image it was opened through.
        start_page: Option<usize>,
        toc: Vec<TocEntry>,
    },
    /// An EPUB file on disk.
    Epub(PathBuf),
}
