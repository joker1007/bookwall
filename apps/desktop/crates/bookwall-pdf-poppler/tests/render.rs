//! Renders PDFs written by cairo.

use std::path::Path;

use bookwall_core::pdf::{PdfError, PdfRenderer, TocEntry};
use bookwall_pdf_poppler::PopplerRenderer;
use cairo::{Context, PdfOutline, PdfSurface};

/// Writes a PDF whose pages are 200x300, 300x200 and 200x300 points, the
/// first one red, with a two-level outline.
fn write_pdf(path: &Path) {
    let surface = PdfSurface::new(200.0, 300.0, path).expect("the PDF is writable");
    let context = Context::new(&surface).expect("a context");
    let chapter = surface
        .add_outline(
            cairo::PDF_OUTLINE_ROOT,
            "Chapter 1",
            "page=1",
            PdfOutline::empty(),
        )
        .expect("an outline entry");
    surface
        .add_outline(chapter, "Section 1.1", "page=2", PdfOutline::empty())
        .expect("an outline entry");
    surface
        .add_outline(
            cairo::PDF_OUTLINE_ROOT,
            "Chapter 2",
            "page=3",
            PdfOutline::empty(),
        )
        .expect("an outline entry");

    context.set_source_rgb(1.0, 0.0, 0.0);
    context.paint().expect("paints");
    context.show_page().expect("a page");
    surface.set_size(300.0, 200.0).expect("resizable");
    context.set_source_rgb(0.0, 0.0, 1.0);
    context.rectangle(0.0, 0.0, 150.0, 200.0);
    context.fill().expect("fills");
    context.show_page().expect("a page");
    surface.set_size(200.0, 300.0).expect("resizable");
    context.show_page().expect("a page");
    drop(context);
    surface.finish();
}

fn entry(title: &str, page: usize, depth: usize) -> TocEntry {
    TocEntry {
        title: title.to_owned(),
        page: Some(page),
        depth,
    }
}

#[test]
fn pages_are_rendered_at_the_asked_size() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("book.pdf");
    write_pdf(&path);

    let document = PopplerRenderer.open(&path).expect("opens");
    assert_eq!(document.page_count(), 3);

    let red = document.render(0, 300).expect("renders");
    assert_eq!((red.width, red.height), (200, 300));
    assert_eq!(red.pixels.len(), 200 * 300 * 3);
    assert_eq!(&red.pixels[..3], [255, 0, 0]);

    let wide = document.render(1, 600).expect("renders");
    assert_eq!((wide.width, wide.height), (600, 400));
    let pixel = |x: usize, y: usize| {
        let at = (y * 600 + x) * 3;
        [wide.pixels[at], wide.pixels[at + 1], wide.pixels[at + 2]]
    };
    assert_eq!(pixel(100, 200), [0, 0, 255], "left half is blue");
    assert_eq!(
        pixel(500, 200),
        [255, 255, 255],
        "right half is blank paper"
    );

    assert!(matches!(
        document.render(3, 100),
        Err(PdfError::Render { page: 3, .. })
    ));
}

#[test]
fn the_outline_is_read_with_its_nesting() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("book.pdf");
    write_pdf(&path);

    let document = PopplerRenderer.open(&path).expect("opens");
    assert_eq!(
        document.toc(),
        [
            entry("Chapter 1", 0, 0),
            entry("Section 1.1", 1, 1),
            entry("Chapter 2", 2, 0),
        ]
    );
}

#[test]
fn documents_render_from_several_threads() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("book.pdf");
    write_pdf(&path);

    let document = PopplerRenderer.open(&path).expect("opens");
    std::thread::scope(|scope| {
        for index in 0..3 {
            let document = &document;
            scope.spawn(move || {
                for _ in 0..5 {
                    document.render(index, 120).expect("renders");
                }
            });
        }
    });
}

#[test]
fn files_that_are_not_pdfs_are_refused() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("fake.pdf");
    std::fs::write(&path, "%PDF-1.7 but not really").expect("writable");
    assert!(matches!(
        PopplerRenderer.open(&path),
        Err(PdfError::Open(_))
    ));
    assert!(matches!(
        PopplerRenderer.open(&dir.path().join("missing.pdf")),
        Err(PdfError::Open(_))
    ));
}
