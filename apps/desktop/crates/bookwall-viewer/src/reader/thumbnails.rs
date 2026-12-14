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
/// Thumbnails made at once. More would hold up the pages being read: a PDF
/// has a single renderer, and a remote book fetches each page it shows.
const THUMBNAIL_WORKERS: usize = 2;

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
    /// Pages waiting for a worker, oldest request first.
    queue: Vec<usize>,
    /// Pages a worker is making a thumbnail of.
    running: HashSet<usize>,
    /// The grid cells showing each page right now, to fill in once it is loaded.
    bound: HashMap<usize, glib::WeakRef<gtk::Picture>>,
    /// The page last asked for outside the grid, by the page slider.
    latest: Option<usize>,
}

impl std::fmt::Debug for Thumbnails {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Thumbnails")
            .field("cached", &self.cache.len())
            .field("queue", &self.queue)
            .field("running", &self.running)
            .finish_non_exhaustive()
    }
}

impl Thumbnails {
    pub(super) fn shared(source: Arc<dyn PageSource>) -> SharedThumbnails {
        Rc::new(RefCell::new(Self {
            source,
            cache: PageCache::new(THUMBNAIL_CACHE_BUDGET),
            queue: Vec::new(),
            running: HashSet::new(),
            bound: HashMap::new(),
            latest: None,
        }))
    }

    /// The thumbnail of a page if it is ready; otherwise queues it to be made.
    pub(super) fn request(
        &mut self,
        index: usize,
        sender: &ComponentSender<ReaderWindow>,
    ) -> Option<gdk::Texture> {
        if let Some(texture) = self.cache.get(&index) {
            return Some(texture.clone());
        }
        if !self.bound.contains_key(&index) {
            self.latest = Some(index);
        }
        let known = self.running.contains(&index) || self.queue.contains(&index);
        if index < self.source.page_count() && !known {
            self.queue.push(index);
        }
        self.start(sender);
        None
    }

    /// Hands the latest requests still wanted to the free workers: those
    /// are on screen, while older ones have often been scrolled past.
    fn start(&mut self, sender: &ComponentSender<ReaderWindow>) {
        while self.running.len() < THUMBNAIL_WORKERS {
            let Some(index) = self.queue.pop() else {
                break;
            };
            if !self.bound.contains_key(&index) && self.latest != Some(index) {
                continue;
            }
            self.running.insert(index);
            let source = Arc::clone(&self.source);
            sender.spawn_oneshot_command(move || {
                let image = source
                    .load_thumbnail(index, THUMBNAIL_SIDE)
                    .map_err(|error| describe(&error));
                ReaderCommand::Thumbnail(ThumbnailLoaded { index, image })
            });
        }
    }

    pub(super) fn finish(
        &mut self,
        loaded: ThumbnailLoaded,
        sender: &ComponentSender<ReaderWindow>,
    ) {
        let index = loaded.index;
        self.running.remove(&index);
        self.start(sender);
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
        if self.latest != Some(index) {
            self.queue.retain(|queued| *queued != index);
        }
    }
}
