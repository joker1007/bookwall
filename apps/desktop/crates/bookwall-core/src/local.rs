//! Books that live on the local filesystem.

mod target;

use std::path::PathBuf;
use std::sync::Arc;

pub use target::{LocalKind, LocalTarget, ResolveError};

use crate::source::{ArchiveSource, ImageDirSource, OpenError, PageSource};

/// A local book opened for reading.
#[derive(Debug, Clone)]
pub enum LocalBook {
    /// An image-based book, read page by page.
    Pages {
        source: Arc<dyn PageSource>,
        /// The page of the image the book was opened through, if any.
        start_page: Option<usize>,
    },
    /// A PDF, not yet readable as pages.
    Pdf(PathBuf),
    Epub(PathBuf),
}

impl LocalBook {
    /// Opens the book a path was resolved to.
    ///
    /// # Errors
    ///
    /// Fails when an image-based book cannot be read or holds no images.
    pub fn open(target: &LocalTarget) -> Result<Self, OpenError> {
        match target.kind {
            LocalKind::ImageDir => {
                let source = ImageDirSource::open(&target.path, target.start_entry.as_deref())?;
                let start_page = target
                    .start_entry
                    .as_deref()
                    .and_then(|name| name.to_str())
                    .and_then(|name| source.page_index(name));
                Ok(Self::Pages {
                    source: Arc::new(source),
                    start_page,
                })
            }
            LocalKind::ImageArchive => Ok(Self::Pages {
                source: Arc::new(ArchiveSource::open(&target.path)?),
                start_page: None,
            }),
            LocalKind::Pdf => Ok(Self::Pdf(target.path.clone())),
            LocalKind::Epub => Ok(Self::Epub(target.path.clone())),
        }
    }
}
