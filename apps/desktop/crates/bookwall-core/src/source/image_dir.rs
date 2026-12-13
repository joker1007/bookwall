use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use super::{OpenError, PageError, PageSource, has_image_extension};
use crate::natural_order;
use crate::page::PageImage;

/// The images directly inside a directory, as the pages of a book.
#[derive(Debug)]
pub struct ImageDirSource {
    dir: PathBuf,
    names: Vec<String>,
}

impl ImageDirSource {
    /// Lists the page images of `dir`. `extra` names a file to include even though
    /// its extension is not an image's, for an image that was opened directly.
    ///
    /// # Errors
    ///
    /// Fails when the directory cannot be read or holds no images.
    pub fn open(dir: &Path, extra: Option<&OsStr>) -> Result<Self, OpenError> {
        let io_error = |source| OpenError::Io {
            path: dir.to_owned(),
            source,
        };
        let mut names: Vec<String> = Vec::new();
        for entry in fs::read_dir(dir).map_err(io_error)? {
            let entry = entry.map_err(io_error)?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let wanted = has_image_extension(&name) || extra == Some(OsStr::new(&name));
            // `metadata` follows symlinks, unlike `DirEntry::file_type`.
            if wanted && fs::metadata(entry.path()).is_ok_and(|meta| meta.is_file()) {
                names.push(name);
            }
        }
        if names.is_empty() {
            return Err(OpenError::Empty(dir.to_owned()));
        }
        Ok(Self {
            dir: dir.to_owned(),
            names: natural_order::order_pages(names),
        })
    }
}

impl PageSource for ImageDirSource {
    fn page_count(&self) -> usize {
        self.names.len()
    }

    fn page_name(&self, index: usize) -> Option<&str> {
        self.names.get(index).map(String::as_str)
    }

    fn load_page(&self, index: usize) -> Result<PageImage, PageError> {
        PageImage::decode(&self.read(index)?)
    }

    fn load_thumbnail(&self, index: usize, max_side: u32) -> Result<PageImage, PageError> {
        PageImage::decode_thumbnail(&self.read(index)?, max_side)
    }
}

impl ImageDirSource {
    fn read(&self, index: usize) -> Result<Vec<u8>, PageError> {
        let name = self.names.get(index).ok_or(PageError::OutOfRange {
            index,
            count: self.names.len(),
        })?;
        fs::read(self.dir.join(name)).map_err(PageError::read)
    }
}
