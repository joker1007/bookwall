//! The pages of an open book: loading, caching and what to draw.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bookwall_core::cache::PageCache;
use bookwall_core::page::PageImage;
use bookwall_core::reader::{ReaderSession, Size, prefetch_order};
use bookwall_core::source::PageSource;
use bookwall_core::store::SavedReaderState;
use relm4::ComponentSender;
use relm4::gtk::gdk;

use super::page_view::PlacedPage;
use super::progress::ProgressSaver;
use super::texture::{describe, texture_from};
use super::window::{ReaderCommand, ReaderWindow};

/// Slots decoded ahead of and behind the current one.
const PREFETCH_AHEAD: usize = 4;
const PREFETCH_BEHIND: usize = 1;
/// Memory spent on decoded pages per reader window, in bytes. A page costs
/// width x height x 3 or 4, so this holds the prefetch window of ordinary scans.
const PAGE_CACHE_BUDGET: usize = 512 * 1024 * 1024;

/// The result of loading a page on a worker thread.
#[derive(Debug)]
pub struct PageLoaded {
    index: usize,
    outcome: LoadOutcome,
}

#[derive(Debug)]
enum LoadOutcome {
    Loaded(PageImage),
    Failed(String),
    /// The reader had moved away before the page was decoded.
    Skipped,
}

pub(super) struct Pages {
    pub(super) session: ReaderSession,
    source: Arc<dyn PageSource>,
    cache: PageCache<usize, gdk::Texture>,
    /// Pages being loaded by a worker.
    pending: HashSet<usize>,
    /// Pages that could not be loaded, with the reason.
    failed: HashMap<usize, String>,
    /// The current page, shared with workers so they can skip stale requests.
    focus: Arc<AtomicUsize>,
    saver: Rc<ProgressSaver>,
}

impl std::fmt::Debug for Pages {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pages")
            .field("session", &self.session)
            .field("pending", &self.pending)
            .finish_non_exhaustive()
    }
}

impl Pages {
    pub(super) fn new(
        source: Arc<dyn PageSource>,
        session: ReaderSession,
        saver: Rc<ProgressSaver>,
    ) -> Self {
        Self {
            focus: Arc::new(AtomicUsize::new(session.current_page())),
            session,
            source,
            cache: PageCache::new(PAGE_CACHE_BUDGET),
            pending: HashSet::new(),
            failed: HashMap::new(),
            saver,
        }
    }

    /// Starts loading the pages on screen and around them that are not loaded yet.
    pub(super) fn request_pages(&mut self, sender: &ComponentSender<ReaderWindow>) {
        let current = self.session.current_page();
        self.focus.store(current, Ordering::Relaxed);
        // A spread shows two pages per slot.
        let per_slot = if self.session.spread_enabled() { 2 } else { 1 };
        let reach = PREFETCH_AHEAD * per_slot;

        let mut wanted = self.session.visible_pages();
        let around = prefetch_order(
            current,
            self.session.page_count(),
            reach,
            PREFETCH_BEHIND * per_slot,
        );
        for page in around {
            if !wanted.contains(&page) {
                wanted.push(page);
            }
        }
        for index in wanted {
            // Looking a page up keeps it from being evicted while it is wanted.
            let known = self.cache.get(&index).is_some()
                || self.pending.contains(&index)
                || self.failed.contains_key(&index);
            if known {
                continue;
            }
            self.pending.insert(index);
            let source = Arc::clone(&self.source);
            let focus = Arc::clone(&self.focus);
            sender.spawn_oneshot_command(move || {
                let focus = focus.load(Ordering::Relaxed);
                let outcome = if index.abs_diff(focus) > reach + 1 {
                    LoadOutcome::Skipped
                } else {
                    match source.load_page(index) {
                        Ok(image) => LoadOutcome::Loaded(image),
                        Err(error) => LoadOutcome::Failed(describe(&error)),
                    }
                };
                ReaderCommand::Page(PageLoaded { index, outcome })
            });
        }
    }

    pub(super) fn finish_load(&mut self, loaded: PageLoaded) {
        let index = loaded.index;
        self.pending.remove(&index);
        match loaded.outcome {
            LoadOutcome::Loaded(image) => {
                let size = Size::new(image.width as f32, image.height as f32);
                match texture_from(image) {
                    Ok((texture, cost)) => {
                        self.session.set_page_size(index, size);
                        self.cache.insert(index, texture, cost);
                    }
                    Err(reason) => {
                        self.failed.insert(index, reason);
                    }
                }
            }
            LoadOutcome::Failed(reason) => {
                tracing::warn!(page = index, reason, "cannot load a page");
                self.failed.insert(index, reason);
            }
            LoadOutcome::Skipped => {}
        }
    }

    /// The loaded pages on screen and where they are drawn.
    pub(super) fn placed_pages(&self) -> Vec<PlacedPage> {
        self.session
            .layout()
            .into_iter()
            .filter_map(|placement| {
                let texture = self.cache.peek(&placement.page)?.clone();
                Some(PlacedPage { texture, placement })
            })
            .collect()
    }

    pub(super) fn texture(&self, page: usize) -> Option<&gdk::Texture> {
        self.cache.peek(&page)
    }

    /// Why a page on screen cannot be shown, if loading one failed.
    pub(super) fn error(&self) -> Option<&str> {
        self.session
            .visible_pages()
            .iter()
            .find_map(|page| self.failed.get(page))
            .map(String::as_str)
    }

    pub(super) fn save(&self) {
        self.saver.schedule(SavedReaderState {
            current_page: self.session.current_page(),
            settings: self.session.settings(),
        });
    }
}
