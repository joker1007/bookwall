//! Books that live on the local filesystem.

mod target;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub use target::{LocalKind, LocalTarget, ResolveError};

use crate::book::OpenBook;
use crate::natural_order;
use crate::pdf::{PdfError, PdfPageSource, PdfRenderer};
use crate::source::{ArchiveSource, IMAGE_EXTENSIONS, ImageDirSource, OpenError, PageSource};

impl OpenBook {
    /// Opens the local book a path was resolved to. PDF files are opened with
    /// `pdf`, and cannot be opened without it.
    ///
    /// # Errors
    ///
    /// Fails when a book read page by page cannot be read or holds no pages.
    pub fn open_local(
        target: &LocalTarget,
        pdf: Option<&dyn PdfRenderer>,
    ) -> Result<Self, OpenError> {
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

const BOOK_EXTENSIONS: [&str; 4] = ["cbz", "zip", "epub", "pdf"];

fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    let extension = path.extension().and_then(|extension| extension.to_str());
    extension.is_some_and(|extension| extensions.contains(&extension.to_ascii_lowercase().as_str()))
}

/// Whether `path` looks like a book, judged by its name and, for a
/// directory, by whether it holds an image.
fn looks_like_book(path: &Path) -> bool {
    if !path.is_dir() {
        return has_extension(path, &BOOK_EXTENSIONS);
    }
    let Ok(entries) = fs::read_dir(path) else {
        return false;
    };
    entries
        .flatten()
        .any(|entry| has_extension(&entry.path(), &IMAGE_EXTENSIONS))
}

/// The book that follows `target` among those next to it, in the order a
/// file manager lists them.
#[must_use]
pub fn next_book(target: &LocalTarget) -> Option<PathBuf> {
    let current = target.path.file_name()?.to_str()?;
    let entries = fs::read_dir(target.path.parent()?).ok()?;
    let later = entries.flatten().filter_map(|entry| {
        let name = entry.file_name().into_string().ok()?;
        let follows = natural_order::compare(&name, current).is_gt();
        (follows && !name.starts_with('.') && looks_like_book(&entry.path())).then_some(name)
    });
    let next = later.min_by(|a, b| natural_order::compare(a, b))?;
    Some(target.path.with_file_name(next))
}
