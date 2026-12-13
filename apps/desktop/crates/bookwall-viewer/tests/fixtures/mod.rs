//! Book files for the UI tests.
#![allow(dead_code, reason = "each test binary uses its own subset")]

use std::fs::{self, File};
use std::io::{Cursor, Write};
use std::path::Path;

use image::{ImageFormat, Rgb, RgbImage};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

/// Width of the image of page `index`; each page has its own so a test can
/// tell which one is on screen.
pub fn page_width(index: usize) -> i32 {
    10 + i32::try_from(index).expect("fixture books are small")
}

/// The PNG of page `index`.
pub fn page_png(index: usize) -> Vec<u8> {
    let width = u32::try_from(page_width(index)).expect("positive width");
    let image = RgbImage::from_pixel(width, 16, Rgb([200, 200, 200]));
    let mut bytes = Cursor::new(Vec::new());
    image
        .write_to(&mut bytes, ImageFormat::Png)
        .expect("in-memory encoding succeeds");
    bytes.into_inner()
}

/// Writes a PDF of `pages` portrait pages, with an outline entry for each
/// odd page and the even pages nested below them.
pub fn write_pdf(path: &Path, pages: usize) {
    use cairo::{Context, PDF_OUTLINE_ROOT, PdfOutline, PdfSurface};

    let surface = PdfSurface::new(200.0, 300.0, path).expect("fixture is writable");
    let context = Context::new(&surface).expect("a cairo context");
    let mut chapter = PDF_OUTLINE_ROOT;
    for page in 1..=pages {
        let (parent, title) = if page % 2 == 1 {
            (PDF_OUTLINE_ROOT, format!("Chapter {page}"))
        } else {
            (chapter, format!("Section {page}"))
        };
        let id = surface
            .add_outline(parent, &title, &format!("page={page}"), PdfOutline::empty())
            .expect("an outline entry");
        if parent == PDF_OUTLINE_ROOT {
            chapter = id;
        }
    }
    for page in 0..pages {
        let shade = 0.2 + 0.1 * (page % 8) as f64;
        context.set_source_rgb(shade, shade, shade);
        context.paint().expect("the page is painted");
        context.show_page().expect("the page is emitted");
    }
    drop(context);
    surface.finish();
}

/// Writes a PDF of two pages, 200x300 points, the first of which reads "Hello World".
pub fn write_text_pdf(path: &Path) {
    use cairo::{Context, PdfSurface};

    let surface = PdfSurface::new(200.0, 300.0, path).expect("fixture is writable");
    let context = Context::new(&surface).expect("a cairo context");
    context.set_font_size(20.0);
    context.move_to(20.0, 60.0);
    context.show_text("Hello World").expect("the text is drawn");
    context.show_page().expect("the page is emitted");
    context.show_page().expect("the page is emitted");
    drop(context);
    surface.finish();
}

/// Overwrites a page with a landscape image.
pub fn write_wide_page(path: &Path) {
    let image = RgbImage::from_pixel(64, 16, Rgb([120, 120, 120]));
    image.save(path).expect("fixture is writable");
}

/// Overwrites a page with a plain image of the given size.
pub fn write_large_page(path: &Path, width: u32, height: u32) {
    let image = RgbImage::from_pixel(width, height, Rgb([60, 60, 60]));
    image.save(path).expect("fixture is writable");
}

/// Writes an archive of `pages` images named `001.png`, `002.png`, ...
pub fn write_cbz(path: &Path, pages: usize) {
    let mut zip = ZipWriter::new(File::create(path).expect("fixture is writable"));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for index in 0..pages {
        zip.start_file(format!("{:03}.png", index + 1), options)
            .expect("entry starts");
        zip.write_all(&page_png(index)).expect("entry is written");
    }
    zip.finish().expect("archive is finished");
}

/// Creates a directory of `pages` images named `001.png`, `002.png`, ...
pub fn write_image_dir(dir: &Path, pages: usize) {
    fs::create_dir_all(dir).expect("fixture dir");
    for index in 0..pages {
        fs::write(dir.join(format!("{:03}.png", index + 1)), page_png(index))
            .expect("fixture is writable");
    }
}
