//! Small versions of the pages, for the page slider and the thumbnail grid.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use bookwall_core::cache::PageCache;
use bookwall_core::page::PageImage;
use bookwall_core::source::PageSource;
use relm4::ComponentSender;
use relm4::gtk::{self, gdk, glib, prelude::*};

use super::texture::{describe, texture_from};
use super::window::{ReaderCommand, ReaderWindow};

/// Longest side of a thumbnail, in pixels.
pub(super) const THUMBNAIL_SIDE: u32 = 320;
/// Memory spent on thumbnails per reader window, in bytes: several hundred of them.
const THUMBNAIL_CACHE_BUDGET: usize = 96 * 1024 * 1024;

/// The result of making a thumbnail on a worker thread.
#[derive(Debug)]
pub struct ThumbnailLoaded {
    index: usize,
    image: Result<PageImage, String>,
}

/// The thumbnails of a book, shared between the reader and the widgets that
/// show them.
pub(super) type SharedThumbnails = Rc<RefCell<Thumbnails>>;

pub(super) struct Thumbnails {
    source: Arc<dyn PageSource>,
    cache: PageCache<usize, gdk::Texture>,
    pending: HashSet<usize>,
    /// The grid cells showing each page right now, to fill in once it is loaded.
    bound: HashMap<usize, glib::WeakRef<gtk::Picture>>,
}

impl std::fmt::Debug for Thumbnails {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Thumbnails")
            .field("cached", &self.cache.len())
            .field("pending", &self.pending)
            .finish_non_exhaustive()
    }
}

impl Thumbnails {
    pub(super) fn shared(source: Arc<dyn PageSource>) -> SharedThumbnails {
        Rc::new(RefCell::new(Self {
            source,
            cache: PageCache::new(THUMBNAIL_CACHE_BUDGET),
            pending: HashSet::new(),
            bound: HashMap::new(),
        }))
    }

    /// The thumbnail of a page if it is ready; otherwise starts making it.
    pub(super) fn request(
        &mut self,
        index: usize,
        sender: &ComponentSender<ReaderWindow>,
    ) -> Option<gdk::Texture> {
        if let Some(texture) = self.cache.get(&index) {
            return Some(texture.clone());
        }
        if index < self.source.page_count() && self.pending.insert(index) {
            let source = Arc::clone(&self.source);
            sender.spawn_oneshot_command(move || {
                let image = source
                    .load_thumbnail(index, THUMBNAIL_SIDE)
                    .map_err(|error| describe(&error));
                ReaderCommand::Thumbnail(ThumbnailLoaded { index, image })
            });
        }
        None
    }

    pub(super) fn finish(&mut self, loaded: ThumbnailLoaded) {
        let index = loaded.index;
        self.pending.remove(&index);
        match loaded.image.and_then(texture_from) {
            Ok((texture, cost)) => {
                if let Some(picture) = self.bound.get(&index).and_then(glib::WeakRef::upgrade) {
                    picture.set_paintable(Some(&texture));
                }
                self.cache.insert(index, texture, cost);
            }
            Err(reason) => tracing::warn!(page = index, reason, "cannot make a thumbnail"),
        }
    }

    pub(super) fn texture(&self, index: usize) -> Option<&gdk::Texture> {
        self.cache.peek(&index)
    }

    /// Remembers that `picture` shows the page, so it is filled in on arrival.
    pub(super) fn bind(&mut self, index: usize, picture: &gtk::Picture) {
        self.bound.insert(index, picture.downgrade());
    }

    pub(super) fn unbind(&mut self, index: usize) {
        self.bound.remove(&index);
    }
}
