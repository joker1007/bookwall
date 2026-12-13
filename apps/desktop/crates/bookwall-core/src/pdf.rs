//! PDF books, rendered by whichever library the application plugs in.

use std::path::Path;
use std::sync::Arc;

use crate::page::{PageImage, PagePoint, TextSelection};
use crate::source::{PageError, PageSource};

/// Longest side of a rendered page, in pixels: enough for a page that fills
/// a 4K display.
const RENDER_SIDE: u32 = 2400;

/// An entry of a book's table of contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TocEntry {
    pub title: String,
    /// The page the entry leads to, counted from 0, when it leads to one.
    pub page: Option<usize>,
    /// How deeply the entry is nested; top-level entries are at 0.
    pub depth: usize,
}

#[derive(Debug, thiserror::Error)]
pub enum PdfError {
    #[error("this build cannot read PDF files")]
    Unavailable,
    #[error("the PDF is password-protected")]
    Encrypted,
    #[error("cannot open the PDF: {0}")]
    Open(String),
    #[error("the PDF has no pages")]
    Empty,
    #[error("cannot render page {page}: {reason}")]
    Render { page: usize, reason: String },
}

/// Opens PDF files. The boundary behind which the rendering library sits.
pub trait PdfRenderer: std::fmt::Debug {
    /// # Errors
    ///
    /// Fails when the file is not a PDF this renderer can read.
    fn open(&self, path: &Path) -> Result<Arc<dyn PdfDocument>, PdfError>;
}

pub trait PdfDocument: std::fmt::Debug + Send + Sync {
    fn page_count(&self) -> usize;

    /// Renders a page so that its longest side is `max_side` pixels.
    ///
    /// # Errors
    ///
    /// Fails when the page does not exist or cannot be drawn.
    fn render(&self, index: usize, max_side: u32) -> Result<PageImage, PdfError>;

    fn toc(&self) -> &[TocEntry];

    /// The text of a page between two points, when it has some there.
    fn select_text(
        &self,
        _index: usize,
        _from: PagePoint,
        _to: PagePoint,
    ) -> Option<TextSelection> {
        None
    }
}

/// The pages of a PDF as images.
#[derive(Debug, Clone)]
pub struct PdfPageSource {
    document: Arc<dyn PdfDocument>,
}

impl PdfPageSource {
    #[must_use]
    pub fn new(document: Arc<dyn PdfDocument>) -> Self {
        Self { document }
    }

    fn render(&self, index: usize, max_side: u32) -> Result<PageImage, PageError> {
        let count = self.document.page_count();
        if index >= count {
            return Err(PageError::OutOfRange { index, count });
        }
        self.document
            .render(index, max_side)
            .map_err(PageError::decode)
    }
}

impl PageSource for PdfPageSource {
    fn page_count(&self) -> usize {
        self.document.page_count()
    }

    fn page_name(&self, _index: usize) -> Option<&str> {
        None
    }

    fn load_page(&self, index: usize) -> Result<PageImage, PageError> {
        self.render(index, RENDER_SIDE)
    }

    fn load_thumbnail(&self, index: usize, max_side: u32) -> Result<PageImage, PageError> {
        self.render(index, max_side)
    }

    fn has_text(&self) -> bool {
        true
    }

    fn select_text(&self, index: usize, from: PagePoint, to: PagePoint) -> Option<TextSelection> {
        self.document.select_text(index, from, to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::PixelFormat;

    #[derive(Debug)]
    struct Blank {
        pages: usize,
    }

    impl PdfDocument for Blank {
        fn page_count(&self) -> usize {
            self.pages
        }

        fn render(&self, index: usize, max_side: u32) -> Result<PageImage, PdfError> {
            if index == 1 {
                return Err(PdfError::Render {
                    page: index,
                    reason: "damaged".to_owned(),
                });
            }
            Ok(PageImage {
                width: max_side,
                height: 1,
                format: PixelFormat::Rgb8,
                pixels: vec![255; max_side as usize * 3],
            })
        }

        fn toc(&self) -> &[TocEntry] {
            &[]
        }
    }

    #[test]
    fn pages_render_large_and_thumbnails_at_the_asked_size() {
        let source = PdfPageSource::new(Arc::new(Blank { pages: 3 }));
        assert_eq!(source.page_count(), 3);
        assert_eq!(source.load_page(0).expect("renders").width, RENDER_SIDE);
        assert_eq!(source.load_thumbnail(2, 64).expect("renders").width, 64);
    }

    #[test]
    fn failures_are_page_errors() {
        let source = PdfPageSource::new(Arc::new(Blank { pages: 3 }));
        assert!(matches!(source.load_page(1), Err(PageError::Decode(_))));
        assert!(matches!(
            source.load_page(3),
            Err(PageError::OutOfRange { index: 3, count: 3 })
        ));
    }
}
