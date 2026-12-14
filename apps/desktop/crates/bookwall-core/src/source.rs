//! Where the pages of an image-based book come from.

mod archive;
mod image_dir;
mod remote;

use std::fmt::Debug;
use std::io;
use std::path::PathBuf;

pub use archive::ArchiveSource;
pub use image_dir::ImageDirSource;
pub use remote::RemotePageSource;

use crate::page::{PageImage, PagePoint, TextSelection};

/// File extensions (lowercase) treated as page images, as on the server.
pub const IMAGE_EXTENSIONS: [&str; 5] = ["jpg", "jpeg", "png", "webp", "gif"];

/// Supplies the pages of an image-based book, decoupling the reader from
/// where they are stored. Pages are loaded from worker threads.
pub trait PageSource: Debug + Send + Sync {
    fn page_count(&self) -> usize;

    /// Name of the page within its book, such as the file name of its image.
    fn page_name(&self, index: usize) -> Option<&str>;

    /// Loads and decodes the page at `index`, counted from 0.
    ///
    /// # Errors
    ///
    /// Fails when the index is out of range or the page cannot be read or decoded.
    fn load_page(&self, index: usize) -> Result<PageImage, PageError>;

    /// Loads the page at `index` scaled down to fit a square of `max_side` pixels.
    ///
    /// # Errors
    ///
    /// Fails as [`Self::load_page`] does.
    fn load_thumbnail(&self, index: usize, max_side: u32) -> Result<PageImage, PageError> {
        Ok(self.load_page(index)?.into_thumbnail(max_side))
    }

    /// Whether the pages carry text that can be selected.
    fn has_text(&self) -> bool {
        false
    }

    /// The text of the page at `index` between two points, when it has some.
    fn select_text(
        &self,
        _index: usize,
        _from: PagePoint,
        _to: PagePoint,
    ) -> Option<TextSelection> {
        None
    }

    /// Index of the page called `name`.
    fn page_index(&self, name: &str) -> Option<usize> {
        (0..self.page_count()).find(|&index| self.page_name(index) == Some(name))
    }
}

type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// Why a page could not be loaded.
#[derive(Debug, thiserror::Error)]
pub enum PageError {
    #[error("page {index} is out of range (the book has {count} pages)")]
    OutOfRange { index: usize, count: usize },
    #[error("cannot read the page")]
    Read(#[source] BoxError),
    #[error("cannot decode the page image")]
    Decode(#[source] BoxError),
    #[error("the page is larger than {limit} bytes")]
    TooLarge { limit: u64 },
}

impl PageError {
    pub(crate) fn read(source: impl Into<BoxError>) -> Self {
        Self::Read(source.into())
    }

    pub(crate) fn decode(source: impl Into<BoxError>) -> Self {
        Self::Decode(source.into())
    }
}

/// Why a book could not be opened as a page source.
#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error("cannot read {}", path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("{} is not a readable archive", path.display())]
    Archive {
        path: PathBuf,
        #[source]
        source: BoxError,
    },
    #[error("{} contains no images", .0.display())]
    Empty(PathBuf),
    #[error("cannot open {}", path.display())]
    Pdf {
        path: PathBuf,
        #[source]
        source: crate::pdf::PdfError,
    },
}

fn has_image_extension(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, ext)| IMAGE_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
}
