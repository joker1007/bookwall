use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;
use std::sync::Mutex;

use zip::ZipArchive;

use super::{OpenError, PageError, PageSource, has_image_extension};
use crate::natural_order;
use crate::page::PageImage;

/// Largest image file read out of an archive. An entry's stated size is not
/// trusted: a small compressed entry can claim, or inflate to, gigabytes.
const MAX_ENTRY_BYTES: u64 = 256 << 20;

/// The images of a ZIP or CBZ archive, read straight out of it.
#[derive(Debug)]
pub struct ArchiveSource {
    archive: Mutex<ZipArchive<BufReader<File>>>,
    pages: Vec<Page>,
}

#[derive(Debug)]
struct Page {
    name: String,
    /// Position of the entry in the archive's central directory.
    entry: usize,
}

impl ArchiveSource {
    /// Opens the archive at `path` and lists its images, at any depth.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be read, is not a ZIP archive, or holds no images.
    pub fn open(path: &Path) -> Result<Self, OpenError> {
        let file = File::open(path).map_err(|source| OpenError::Io {
            path: path.to_owned(),
            source,
        })?;
        let archive_error = |source: zip::result::ZipError| OpenError::Archive {
            path: path.to_owned(),
            source: source.into(),
        };
        let mut archive = ZipArchive::new(BufReader::new(file)).map_err(archive_error)?;

        // By name; of two entries with one name the later is kept, as on the server.
        let mut entries: HashMap<String, usize> = HashMap::new();
        for entry in 0..archive.len() {
            let file = archive.by_index_raw(entry).map_err(archive_error)?;
            if file.is_dir() {
                continue;
            }
            let name = decode_entry_name(file.name_raw());
            if has_image_extension(&name) {
                entries.insert(name, entry);
            }
        }
        if entries.is_empty() {
            return Err(OpenError::Empty(path.to_owned()));
        }

        let pages = entries
            .into_iter()
            .map(|(name, entry)| Page { name, entry })
            .collect();
        let pages = natural_order::order_pages_by_name(pages, |page: &Page| page.name.as_str());
        Ok(Self {
            archive: Mutex::new(archive),
            pages,
        })
    }

    fn read_page(&self, index: usize) -> Result<Vec<u8>, PageError> {
        let page = self.pages.get(index).ok_or(PageError::OutOfRange {
            index,
            count: self.pages.len(),
        })?;
        self.read_entry(page.entry)
    }

    fn read_entry(&self, entry: usize) -> Result<Vec<u8>, PageError> {
        let mut archive = self.archive.lock().expect("archive lock poisoned");
        let file = archive.by_index(entry).map_err(PageError::read)?;
        let stated = file.size();
        read_limited(file, stated, MAX_ENTRY_BYTES)
    }
}

impl PageSource for ArchiveSource {
    fn page_count(&self) -> usize {
        self.pages.len()
    }

    fn page_name(&self, index: usize) -> Option<&str> {
        self.pages.get(index).map(|page| page.name.as_str())
    }

    // Decoded outside the archive's lock so other pages can be read meanwhile.
    fn load_page(&self, index: usize) -> Result<PageImage, PageError> {
        PageImage::decode(&self.read_page(index)?)
    }

    fn load_thumbnail(&self, index: usize, max_side: u32) -> Result<PageImage, PageError> {
        PageImage::decode_thumbnail(&self.read_page(index)?, max_side)
    }
}

/// Reads at most `limit` bytes of an entry that claims to hold `stated`.
fn read_limited(entry: impl Read, stated: u64, limit: u64) -> Result<Vec<u8>, PageError> {
    let mut encoded = Vec::with_capacity(usize::try_from(stated.min(limit)).unwrap_or_default());
    entry
        .take(limit + 1)
        .read_to_end(&mut encoded)
        .map_err(PageError::read)?;
    if encoded.len() as u64 > limit {
        return Err(PageError::TooLarge { limit });
    }
    Ok(encoded)
}

/// Entry names that are not UTF-8 are usually CP932 in Japanese archives made
/// on Windows. Mirrors the server's `Parsers.decode_entry_name`.
fn decode_entry_name(raw: &[u8]) -> String {
    if let Ok(utf8) = std::str::from_utf8(raw) {
        return utf8.to_owned();
    }
    let (decoded, _, _) = encoding_rs::SHIFT_JIS.decode(raw);
    decoded.into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_is_read_up_to_the_limit_whatever_size_it_claims() {
        let read = read_limited(&b"0123"[..], u64::MAX, 4).expect("within the limit");
        assert_eq!(read, b"0123");
        let larger = read_limited(&b"01234"[..], 2, 4);
        assert!(matches!(larger, Err(PageError::TooLarge { limit: 4 })));
    }

    #[test]
    fn utf8_entry_names_are_kept() {
        assert_eq!(decode_entry_name("表紙.jpg".as_bytes()), "表紙.jpg");
    }

    #[test]
    fn cp932_entry_names_are_decoded() {
        // "表紙.jpg" in CP932; 表 ends in 0x5C, the byte of a backslash.
        let raw = [0x95, 0x5C, 0x8E, 0x86, b'.', b'j', b'p', b'g'];
        assert_eq!(decode_entry_name(&raw), "表紙.jpg");
    }
}
