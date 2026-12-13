//! Reading pages out of image directories and archives.

use std::fs::{self, File};
use std::io::{Cursor, Write};
use std::path::Path;

use bookwall_core::book::OpenBook;
use bookwall_core::local::LocalTarget;
use bookwall_core::pdf::PdfError;
use bookwall_core::source::{OpenError, PageError, PageSource};
use image::{ImageFormat, Rgb, RgbImage};
use tempfile::TempDir;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

/// A PNG whose every pixel carries `shade`, to tell pages apart after decoding.
fn png(shade: u8) -> Vec<u8> {
    let image = RgbImage::from_pixel(4, 6, Rgb([shade, shade, shade]));
    let mut bytes = Cursor::new(Vec::new());
    image
        .write_to(&mut bytes, ImageFormat::Png)
        .expect("in-memory encoding succeeds");
    bytes.into_inner()
}

fn write_zip(path: &Path, entries: &[(&str, Vec<u8>)], method: CompressionMethod) {
    let mut zip = ZipWriter::new(File::create(path).expect("fixture is writable"));
    let options = SimpleFileOptions::default().compression_method(method);
    for (name, bytes) in entries {
        zip.start_file(*name, options).expect("entry starts");
        zip.write_all(bytes).expect("entry is written");
    }
    zip.finish().expect("archive is finished");
}

fn open_pages(path: &Path) -> (std::sync::Arc<dyn PageSource>, Option<usize>) {
    let target = LocalTarget::resolve(path).expect("fixture resolves");
    match OpenBook::open_local(&target, None).expect("fixture opens") {
        OpenBook::Pages {
            source, start_page, ..
        } => (source, start_page),
        other => panic!("expected pages, got {other:?}"),
    }
}

fn names(source: &dyn PageSource) -> Vec<&str> {
    (0..source.page_count())
        .map(|index| source.page_name(index).expect("index is in range"))
        .collect()
}

fn shade(source: &dyn PageSource, index: usize) -> u8 {
    source.load_page(index).expect("page loads").pixels[0]
}

#[test]
fn image_dir_lists_direct_images_in_page_order() {
    let dir = TempDir::new().expect("tempdir");
    for (name, value) in [
        ("10.png", 10),
        ("2.png", 2),
        ("cover.png", 99),
        ("1.PNG", 1),
    ] {
        fs::write(dir.path().join(name), png(value)).expect("fixture is writable");
    }
    fs::write(dir.path().join("notes.txt"), b"skip me").expect("fixture is writable");
    fs::create_dir(dir.path().join("nested.png")).expect("fixture dir");

    let (source, start_page) = open_pages(dir.path());

    assert_eq!(names(&*source), ["cover.png", "1.PNG", "2.png", "10.png"]);
    assert_eq!(start_page, None);
    assert_eq!(shade(&*source, 0), 99);
    assert_eq!(shade(&*source, 3), 10);
}

#[test]
fn opening_an_image_starts_at_its_page() {
    let dir = TempDir::new().expect("tempdir");
    for name in ["001.png", "002.png", "003.png"] {
        fs::write(dir.path().join(name), png(0)).expect("fixture is writable");
    }
    let (source, start_page) = open_pages(&dir.path().join("002.png"));
    assert_eq!(source.page_count(), 3);
    assert_eq!(start_page, Some(1));
}

#[test]
fn an_image_without_extension_joins_its_directory() {
    let dir = TempDir::new().expect("tempdir");
    fs::write(dir.path().join("001.png"), png(1)).expect("fixture is writable");
    fs::write(dir.path().join("scan"), png(7)).expect("fixture is writable");
    let (source, start_page) = open_pages(&dir.path().join("scan"));
    assert_eq!(names(&*source), ["001.png", "scan"]);
    assert_eq!(start_page, Some(1));
    assert_eq!(shade(&*source, 1), 7);
}

#[test]
fn archive_pages_are_read_in_page_order_at_any_depth() {
    let dir = TempDir::new().expect("tempdir");
    let path = dir.path().join("comic.cbz");
    let entries = [
        ("ch2/1.png", png(21)),
        ("ch1/10.png", png(110)),
        ("ch1/2.png", png(12)),
        ("ComicInfo.xml", b"<ComicInfo/>".to_vec()),
        ("ch1/", Vec::new()),
    ];
    for method in [CompressionMethod::Stored, CompressionMethod::Deflated] {
        write_zip(&path, &entries, method);
        let (source, start_page) = open_pages(&path);
        assert_eq!(
            names(&*source),
            ["ch1/2.png", "ch1/10.png", "ch2/1.png"],
            "{method:?}"
        );
        assert_eq!(start_page, None);
        assert_eq!(shade(&*source, 0), 12, "{method:?}");
        assert_eq!(shade(&*source, 2), 21, "{method:?}");
    }
}

#[test]
fn zip_extension_is_read_like_cbz() {
    let dir = TempDir::new().expect("tempdir");
    let path = dir.path().join("pages.zip");
    write_zip(&path, &[("1.png", png(5))], CompressionMethod::Stored);
    let (source, _) = open_pages(&path);
    assert_eq!(source.page_count(), 1);
}

#[test]
fn out_of_range_and_broken_pages_are_errors() {
    let dir = TempDir::new().expect("tempdir");
    fs::write(dir.path().join("1.png"), png(1)).expect("fixture is writable");
    fs::write(dir.path().join("2.png"), b"not a png").expect("fixture is writable");
    let (source, _) = open_pages(dir.path());
    assert!(matches!(
        source.load_page(2),
        Err(PageError::OutOfRange { index: 2, count: 2 })
    ));
    assert!(matches!(source.load_page(1), Err(PageError::Decode(_))));
}

#[test]
fn books_without_images_cannot_be_opened() {
    let dir = TempDir::new().expect("tempdir");
    let empty_zip = dir.path().join("empty.cbz");
    write_zip(
        &empty_zip,
        &[("readme.txt", b"hi".to_vec())],
        CompressionMethod::Stored,
    );
    let not_zip = dir.path().join("broken.cbz");
    fs::write(&not_zip, b"definitely not a zip").expect("fixture is writable");
    let empty_dir = dir.path().join("empty");
    fs::create_dir(&empty_dir).expect("fixture dir");

    let open = |path: &Path| {
        OpenBook::open_local(&LocalTarget::resolve(path).expect("fixture resolves"), None)
    };
    assert!(matches!(open(&empty_zip), Err(OpenError::Empty(_))));
    assert!(matches!(open(&not_zip), Err(OpenError::Archive { .. })));
    assert!(matches!(open(&empty_dir), Err(OpenError::Empty(_))));

    let pdf = dir.path().join("paper.pdf");
    fs::write(&pdf, b"%PDF-1.7").expect("fixture is writable");
    assert!(matches!(
        open(&pdf),
        Err(OpenError::Pdf {
            source: PdfError::Unavailable,
            ..
        })
    ));
}

#[test]
fn the_next_book_is_the_one_listed_after_it() {
    let dir = TempDir::new().expect("tempdir");
    let book = |name: &str| fs::write(dir.path().join(name), b"book").expect("writable");
    book("vol 2.cbz");
    book("vol 10.cbz");
    book("vol 3.txt");
    book(".vol 4.cbz");
    fs::create_dir(dir.path().join("vol 5")).expect("writable");
    fs::write(dir.path().join("vol 5/1.png"), png(0)).expect("writable");
    fs::create_dir(dir.path().join("vol 6")).expect("writable");
    book("vol 7.epub");

    let after = |name: &str| {
        let target = LocalTarget::resolve(&dir.path().join(name)).expect("a book");
        let next = bookwall_core::local::next_book(&target)?;
        Some(next.file_name()?.to_str()?.to_owned())
    };
    assert_eq!(after("vol 2.cbz").as_deref(), Some("vol 5"));
    // A single image stands for the directory that holds it.
    assert_eq!(after("vol 5/1.png").as_deref(), Some("vol 7.epub"));
    assert_eq!(after("vol 7.epub").as_deref(), Some("vol 10.cbz"));
    assert_eq!(after("vol 10.cbz"), None);
}
