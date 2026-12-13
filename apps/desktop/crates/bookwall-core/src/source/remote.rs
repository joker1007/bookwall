use std::collections::HashSet;
use std::fs::File;
use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread;

use url::Url;

use crate::catalog::{BOOK_FILE_EXTENSION, Catalog};
use crate::disk_cache::CacheKey;
use crate::opds::PageStream;
use crate::page::PageImage;

use super::{ArchiveSource, PageError, PageSource};

/// The pages of a book on a server, fetched one by one and kept in the disk
/// cache, until the book's whole file is on disk to read them from.
#[derive(Debug)]
pub struct RemotePageSource {
    catalog: Arc<Catalog>,
    /// The feed that listed the book, which the page links are relative to.
    feed: Url,
    book_id: String,
    pages: PageStream,
    /// The pages being fetched, so that a page wanted twice at once is fetched once.
    fetching: Mutex<HashSet<usize>>,
    fetched: Condvar,
    file: Arc<BookFile>,
}

/// The book's whole file, shared with the thread that downloads it.
#[derive(Debug, Default)]
struct BookFile {
    pages: OnceLock<ArchiveSource>,
    /// Set once no one reads the book, to stop its download.
    abandoned: AtomicBool,
}

/// Marks a page as no longer being fetched when dropped.
struct Fetching<'src> {
    source: &'src RemotePageSource,
    index: usize,
}

impl Drop for Fetching<'_> {
    fn drop(&mut self) {
        // The set is sound whatever a panicking holder was doing.
        let mut fetching = match self.source.fetching.lock() {
            Ok(fetching) => fetching,
            Err(poisoned) => poisoned.into_inner(),
        };
        fetching.remove(&self.index);
        self.source.fetched.notify_all();
    }
}

impl RemotePageSource {
    #[must_use]
    pub fn new(catalog: Arc<Catalog>, feed: Url, book_id: String, pages: PageStream) -> Self {
        Self {
            catalog,
            feed,
            book_id,
            pages,
            fetching: Mutex::default(),
            fetched: Condvar::new(),
            file: Arc::default(),
        }
    }

    /// Downloads the book's CBZ file from `url` on a thread of its own, unless
    /// the disk cache keeps it, and reads the pages from it once it is there.
    /// A file whose pages do not match the stream is not used.
    pub fn fetch_file(&self, url: Url) {
        let catalog = Arc::clone(&self.catalog);
        let file = Arc::clone(&self.file);
        let key = CacheKey::file(catalog.server(), &self.book_id, BOOK_FILE_EXTENSION);
        let count = self.pages.page_count;
        let spawned = thread::Builder::new()
            .name("book-file".to_owned())
            .spawn(move || {
                let cache = catalog.cache();
                let path = match cache.path(&key) {
                    Some(path) => path,
                    None => {
                        let downloaded = cache.put_with(&key, |out| {
                            let mut out = Abandonable {
                                inner: out,
                                abandoned: &file.abandoned,
                            };
                            catalog.remote().download(&url, &mut out)
                        });
                        match downloaded {
                            Ok(path) => path,
                            Err(error) => {
                                if !file.abandoned.load(Ordering::Relaxed) {
                                    tracing::warn!(%error, %url, "cannot download a book file");
                                }
                                return;
                            }
                        }
                    }
                };
                match ArchiveSource::open(&path) {
                    Ok(pages) if pages.page_count() == count => {
                        let _ = file.pages.set(pages);
                    }
                    Ok(pages) => tracing::warn!(
                        streamed = count,
                        in_file = pages.page_count(),
                        "the pages of a book file do not match its stream"
                    ),
                    Err(error) => tracing::warn!(
                        error = &error as &dyn std::error::Error,
                        "cannot read a book file"
                    ),
                }
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "cannot start downloading a book file");
        }
    }

    /// Whether the pages are read from the book's file rather than the server.
    #[must_use]
    pub fn reads_file(&self) -> bool {
        self.file.pages.get().is_some()
    }

    /// Waits until no one else is fetching page `index`, then claims it.
    fn claim(&self, index: usize) -> Fetching<'_> {
        let mut fetching = self.fetching.lock().expect("lock poisoned");
        while fetching.contains(&index) {
            fetching = self.fetched.wait(fetching).expect("lock poisoned");
        }
        fetching.insert(index);
        Fetching {
            source: self,
            index,
        }
    }

    fn fetch(&self, index: usize) -> Result<Vec<u8>, PageError> {
        let url = self
            .feed
            .join(&self.pages.page_href(index))
            .map_err(PageError::read)?;
        self.catalog.remote().bytes(&url).map_err(PageError::read)
    }
}

impl Drop for RemotePageSource {
    fn drop(&mut self) {
        self.file.abandoned.store(true, Ordering::Relaxed);
    }
}

impl PageSource for RemotePageSource {
    fn page_count(&self) -> usize {
        self.pages.page_count
    }

    fn page_name(&self, _index: usize) -> Option<&str> {
        None
    }

    fn load_page(&self, index: usize) -> Result<PageImage, PageError> {
        match self.file.pages.get() {
            Some(file) => file.load_page(index),
            None => self.load_streamed(index, PageImage::decode),
        }
    }

    fn load_thumbnail(&self, index: usize, max_side: u32) -> Result<PageImage, PageError> {
        match self.file.pages.get() {
            Some(file) => file.load_thumbnail(index, max_side),
            None => self.load_streamed(index, |bytes| PageImage::decode_thumbnail(bytes, max_side)),
        }
    }
}

impl RemotePageSource {
    /// The page at `index` from the disk cache, or else from the server, decoded by `decode`.
    fn load_streamed(
        &self,
        index: usize,
        decode: impl Fn(&[u8]) -> Result<PageImage, PageError>,
    ) -> Result<PageImage, PageError> {
        let count = self.page_count();
        if index >= count {
            return Err(PageError::OutOfRange { index, count });
        }
        let _claim = self.claim(index);
        let cache = self.catalog.cache();
        let key = CacheKey::page(self.catalog.server(), &self.book_id, index);
        // A cached file that no longer decodes is fetched again.
        let cached = cache.get(&key).and_then(|bytes| decode(&bytes).ok());
        if let Some(image) = cached {
            return Ok(image);
        }
        let bytes = self.fetch(index)?;
        let image = decode(&bytes)?;
        if let Err(error) = cache.put(&key, &bytes) {
            tracing::warn!(%error, page = index, "cannot cache a page");
        }
        Ok(image)
    }
}

/// Fails the download it is written by once the book is abandoned.
struct Abandonable<'a> {
    inner: &'a mut File,
    abandoned: &'a AtomicBool,
}

impl Write for Abandonable<'_> {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        if self.abandoned.load(Ordering::Relaxed) {
            return Err(io::Error::other("no one reads the book any more"));
        }
        self.inner.write(buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}
