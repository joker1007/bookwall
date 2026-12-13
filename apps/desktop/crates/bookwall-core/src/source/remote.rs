use std::collections::HashSet;
use std::sync::{Arc, Condvar, Mutex};

use url::Url;

use crate::catalog::Catalog;
use crate::disk_cache::CacheKey;
use crate::opds::PageStream;
use crate::page::PageImage;

use super::{PageError, PageSource};

/// The pages of a book on a server, fetched one by one and kept in the disk cache.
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
        }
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

impl PageSource for RemotePageSource {
    fn page_count(&self) -> usize {
        self.pages.page_count
    }

    fn page_name(&self, _index: usize) -> Option<&str> {
        None
    }

    fn load_page(&self, index: usize) -> Result<PageImage, PageError> {
        let count = self.page_count();
        if index >= count {
            return Err(PageError::OutOfRange { index, count });
        }
        let _claim = self.claim(index);
        let cache = self.catalog.cache();
        let key = CacheKey::page(self.catalog.server(), &self.book_id, index);
        // A cached file that no longer decodes is fetched again.
        let cached = cache
            .get(&key)
            .and_then(|bytes| PageImage::decode(&bytes).ok());
        if let Some(image) = cached {
            return Ok(image);
        }
        let bytes = self.fetch(index)?;
        let image = PageImage::decode(&bytes)?;
        if let Err(error) = cache.put(&key, &bytes) {
            tracing::warn!(%error, page = index, "cannot cache a page");
        }
        Ok(image)
    }
}
