//! Books that live on the local filesystem.

mod target;

use std::path::PathBuf;
use std::sync::Arc;

pub use target::{LocalKind, LocalTarget, ResolveError};

use crate::pdf::{PdfError, PdfPageSource, PdfRenderer, TocEntry};
use crate::source::{ArchiveSource, ImageDirSource, OpenError, PageSource};

/// A local book opened for reading.
#[derive(Debug, Clone)]
pub enum LocalBook {
    /// A book read page by page: images, or the rendered pages of a PDF.
    Pages {
        source: Arc<dyn PageSource>,
        /// The page of the image the book was opened through, if any.
        start_page: Option<usize>,
        toc: Vec<TocEntry>,
    },
    Epub(PathBuf),
}

impl LocalBook {
    /// Opens the book a path was resolved to. PDF files are opened with
    /// `pdf`, and cannot be opened without it.
    ///
    /// # Errors
    ///
    /// Fails when a book read page by page cannot be read or holds no pages.
    pub fn open(target: &LocalTarget, pdf: Option<&dyn PdfRenderer>) -> Result<Self, OpenError> {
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
                    toc: Vec::new(),
                })
            }
            LocalKind::ImageArchive => Ok(Self::Pages {
                source: Arc::new(ArchiveSource::open(&target.path)?),
                start_page: None,
                toc: Vec::new(),
            }),
            LocalKind::Pdf => {
                let failed = |source| OpenError::Pdf {
                    path: target.path.clone(),
                    source,
                };
                let renderer = pdf.ok_or_else(|| failed(PdfError::Unavailable))?;
                let document = renderer.open(&target.path).map_err(failed)?;
                if document.page_count() == 0 {
                    return Err(failed(PdfError::Empty));
                }
                Ok(Self::Pages {
                    toc: document.toc().to_vec(),
                    source: Arc::new(PdfPageSource::new(document)),
                    start_page: None,
                })
            }
            LocalKind::Epub => Ok(Self::Epub(target.path.clone())),
        }
    }
}
