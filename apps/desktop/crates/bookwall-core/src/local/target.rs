use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use crate::source::IMAGE_EXTENSIONS;

/// Bytes needed to see the first ZIP entry of a conforming EPUB: a 30 byte
/// local file header, the 8 byte name `mimetype` and its 20 byte content.
const SNIFF_LEN: usize = 58;
const ZIP_MAGIC: &[u8] = b"PK\x03\x04";
const ZIP_NAME_OFFSET: usize = 30;
const EPUB_FIRST_ENTRY: &[u8] = b"mimetypeapplication/epub+zip";

/// How a local book is stored on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LocalKind {
    /// A directory whose direct children are the page images.
    ImageDir,
    /// A ZIP or CBZ archive of page images.
    ImageArchive,
    Pdf,
    Epub,
}

/// A local path resolved into the book the reader should open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalTarget {
    pub kind: LocalKind,
    /// Canonical path of the book: the file, or the directory for [`LocalKind::ImageDir`].
    pub path: PathBuf,
    /// File name of the page to start on, set when a single image was given.
    pub start_entry: Option<OsString>,
}

/// Why a path could not be turned into a [`LocalTarget`].
#[derive(Debug, thiserror::Error)]
pub enum ResolveError {
    #[error("no such file or directory: {}", .0.display())]
    NotFound(PathBuf),
    #[error("unsupported file format: {}", .0.display())]
    Unsupported(PathBuf),
    #[error("cannot read {}", path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

impl LocalTarget {
    /// Resolves `path` into a book.
    ///
    /// A directory is an image directory, and a single image opens the directory
    /// that contains it. Other files are classified by extension, falling back to
    /// their leading bytes when the extension is unknown.
    ///
    /// # Errors
    ///
    /// Fails when the path does not exist, cannot be read, or is in no supported format.
    pub fn resolve(path: &Path) -> Result<Self, ResolveError> {
        let io_error = |source: io::Error| match source.kind() {
            io::ErrorKind::NotFound => ResolveError::NotFound(path.to_owned()),
            _ => ResolveError::Io {
                path: path.to_owned(),
                source,
            },
        };
        let path = fs::canonicalize(path).map_err(io_error)?;
        if fs::metadata(&path).map_err(io_error)?.is_dir() {
            return Ok(Self {
                kind: LocalKind::ImageDir,
                path,
                start_entry: None,
            });
        }

        let extension = path
            .extension()
            .and_then(|ext| ext.to_str())
            .map(str::to_ascii_lowercase);
        let format = match extension.as_deref() {
            Some(ext) if IMAGE_EXTENSIONS.contains(&ext) => Some(Format::Image),
            Some("epub") => Some(Format::Epub),
            Some("pdf") => Some(Format::Pdf),
            Some("cbz") => Some(Format::Archive),
            _ => sniff(&path).map_err(io_error)?,
        };
        match format {
            Some(Format::Image) => Self::containing_dir(path),
            Some(Format::Epub) => Ok(Self::file(LocalKind::Epub, path)),
            Some(Format::Pdf) => Ok(Self::file(LocalKind::Pdf, path)),
            Some(Format::Archive) => Ok(Self::file(LocalKind::ImageArchive, path)),
            None => Err(ResolveError::Unsupported(path)),
        }
    }

    fn file(kind: LocalKind, path: PathBuf) -> Self {
        Self {
            kind,
            path,
            start_entry: None,
        }
    }

    fn containing_dir(image: PathBuf) -> Result<Self, ResolveError> {
        match (image.parent(), image.file_name()) {
            (Some(dir), Some(name)) => Ok(Self {
                kind: LocalKind::ImageDir,
                path: dir.to_owned(),
                start_entry: Some(name.to_owned()),
            }),
            _ => Err(ResolveError::Unsupported(image)),
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Format {
    Image,
    Archive,
    Pdf,
    Epub,
}

fn sniff(path: &Path) -> io::Result<Option<Format>> {
    let mut header = Vec::with_capacity(SNIFF_LEN);
    File::open(path)?
        .take(SNIFF_LEN as u64)
        .read_to_end(&mut header)?;
    Ok(classify(&header))
}

fn classify(header: &[u8]) -> Option<Format> {
    if header.starts_with(b"%PDF") {
        Some(Format::Pdf)
    } else if header.starts_with(ZIP_MAGIC) {
        let first_entry = header.get(ZIP_NAME_OFFSET..).unwrap_or_default();
        if first_entry.starts_with(EPUB_FIRST_ENTRY) {
            Some(Format::Epub)
        } else {
            Some(Format::Archive)
        }
    } else if is_image(header) {
        Some(Format::Image)
    } else {
        None
    }
}

fn is_image(header: &[u8]) -> bool {
    header.starts_with(b"\xFF\xD8\xFF")
        || header.starts_with(b"GIF8")
        || header.starts_with(b"\x89PNG\r\n\x1A\n")
        || (header.starts_with(b"RIFF") && header.get(8..12) == Some(b"WEBP"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    const PNG_HEADER: &[u8] = b"\x89PNG\r\n\x1A\n";

    fn epub_bytes() -> Vec<u8> {
        let mut bytes = ZIP_MAGIC.to_vec();
        bytes.resize(ZIP_NAME_OFFSET, 0);
        bytes.extend_from_slice(EPUB_FIRST_ENTRY);
        bytes
    }

    fn zip_bytes() -> Vec<u8> {
        let mut bytes = ZIP_MAGIC.to_vec();
        bytes.resize(ZIP_NAME_OFFSET, 0);
        bytes.extend_from_slice(b"001.jpg");
        bytes
    }

    fn write(dir: &TempDir, name: &str, bytes: &[u8]) -> PathBuf {
        let path = dir.path().join(name);
        fs::write(&path, bytes).expect("fixture is writable");
        path
    }

    fn resolve(path: &Path) -> LocalTarget {
        LocalTarget::resolve(path)
            .unwrap_or_else(|e| panic!("{} should resolve: {e}", path.display()))
    }

    #[test]
    fn directory_is_an_image_dir() {
        let dir = TempDir::new().expect("tempdir");
        let target = resolve(dir.path());
        assert_eq!(target.kind, LocalKind::ImageDir);
        assert_eq!(
            target.path,
            fs::canonicalize(dir.path()).expect("canonical")
        );
        assert_eq!(target.start_entry, None);
    }

    #[test]
    fn single_image_opens_its_directory_at_that_image() {
        let dir = TempDir::new().expect("tempdir");
        let image = write(&dir, "Page 03.JPG", b"");
        let target = resolve(&image);
        assert_eq!(target.kind, LocalKind::ImageDir);
        assert_eq!(
            target.path,
            fs::canonicalize(dir.path()).expect("canonical")
        );
        assert_eq!(target.start_entry.as_deref(), Some("Page 03.JPG".as_ref()));
    }

    #[test]
    fn known_extensions_decide_the_kind() {
        let dir = TempDir::new().expect("tempdir");
        let cases = [
            ("a.cbz", LocalKind::ImageArchive),
            ("a.PDF", LocalKind::Pdf),
            ("a.epub", LocalKind::Epub),
        ];
        for (name, kind) in cases {
            let target = resolve(&write(&dir, name, b""));
            assert_eq!(target.kind, kind, "file {name}");
            assert_eq!(target.start_entry, None, "file {name}");
        }
    }

    #[test]
    fn zip_holding_an_epub_is_an_epub() {
        let dir = TempDir::new().expect("tempdir");
        assert_eq!(
            resolve(&write(&dir, "book.zip", &epub_bytes())).kind,
            LocalKind::Epub
        );
        assert_eq!(
            resolve(&write(&dir, "pages.zip", &zip_bytes())).kind,
            LocalKind::ImageArchive
        );
    }

    #[test]
    fn unknown_extension_is_sniffed() {
        let dir = TempDir::new().expect("tempdir");
        assert_eq!(
            resolve(&write(&dir, "doc", b"%PDF-1.7")).kind,
            LocalKind::Pdf
        );
        assert_eq!(
            resolve(&write(&dir, "comic.bin", &zip_bytes())).kind,
            LocalKind::ImageArchive
        );
        let image = resolve(&write(&dir, "cover", PNG_HEADER));
        assert_eq!(image.kind, LocalKind::ImageDir);
        assert_eq!(image.start_entry.as_deref(), Some("cover".as_ref()));
    }

    #[test]
    fn unsupported_and_missing_paths_are_errors() {
        let dir = TempDir::new().expect("tempdir");
        let text = write(&dir, "notes.txt", b"hello");
        assert!(matches!(
            LocalTarget::resolve(&text),
            Err(ResolveError::Unsupported(_))
        ));
        let missing = dir.path().join("missing.cbz");
        assert!(matches!(
            LocalTarget::resolve(&missing),
            Err(ResolveError::NotFound(_))
        ));
    }
}
