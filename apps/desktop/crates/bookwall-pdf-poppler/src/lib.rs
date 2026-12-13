//! PDF rendering through Poppler, behind `bookwall-core`'s [`PdfRenderer`].

mod outline;
mod worker;

use std::path::Path;
use std::sync::Arc;

use bookwall_core::pdf::{PdfDocument, PdfError, PdfRenderer};

/// Opens PDF files with Poppler.
#[derive(Debug, Clone, Copy, Default)]
pub struct PopplerRenderer;

impl PdfRenderer for PopplerRenderer {
    fn open(&self, path: &Path) -> Result<Arc<dyn PdfDocument>, PdfError> {
        Ok(Arc::new(worker::Document::open(path)?))
    }
}
