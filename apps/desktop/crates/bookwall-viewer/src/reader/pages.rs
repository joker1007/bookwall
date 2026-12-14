//! The pages of an open book: loading, caching and what to draw.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bookwall_core::cache::PageCache;
use bookwall_core::page::{PageImage, PagePoint, TextSelection};
use bookwall_core::reader::{Placement, ReaderSession, Size, prefetch_order};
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

/// The text between two points of a page, found on a worker thread.
#[derive(Debug)]
pub struct TextSelected {
    page: usize,
    /// Which selection this was found for: an older one has been dropped since.
    round: u64,
    selection: Option<TextSelection>,
}

#[derive(Debug, Clone, Copy)]
struct SelectionRequest {
    page: usize,
    from: PagePoint,
    to: PagePoint,
}

pub(super) struct Pages {
    pub(super) session: ReaderSession,
    source: Arc<dyn PageSource>,
    cache: PageCache<usize, gdk::Texture>,
    /// Pages being loaded by a worker.
    pending: HashSet<usize>,
    /// Pages that could not be loaded, with the reason. Forgotten once they
    /// are no longer wanted, so that they are tried again on the way back.
    failed: HashMap<usize, String>,
    /// What the largest page loaded so far costs, to guess at those to come.
    typical_cost: usize,
    /// The current page, shared with workers so they can skip stale requests.
    focus: Arc<AtomicUsize>,
    saver: Rc<ProgressSaver>,
    /// The text selected, and the page it is on.
    selection: Option<(usize, TextSelection)>,
    selection_round: u64,
    /// Whether a worker is looking for the text between two points.
    selecting: bool,
    /// What to look for once it is done: only the latest request matters.
    queued_selection: Option<SelectionRequest>,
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
            typical_cost: 0,
            saver,
            selection: None,
            selection_round: 0,
            selecting: false,
            queued_selection: None,
        }
    }

    pub(super) fn has_text(&self) -> bool {
        self.source.has_text()
    }

    pub(super) fn selected_text(&self) -> Option<&str> {
        self.selection
            .as_ref()
            .map(|(_, selection)| selection.text.as_str())
    }

    /// Selects the text between two points of the view, on the page under
    /// the first of them.
    pub(super) fn select_text(
        &mut self,
        from: (f32, f32),
        to: (f32, f32),
        sender: &ComponentSender<ReaderWindow>,
    ) {
        let layout = self.session.layout();
        let under = layout.iter().find(|placement| {
            let bounds = placement.bounds;
            (bounds.x..bounds.x + bounds.width).contains(&from.0)
                && (bounds.y..bounds.y + bounds.height).contains(&from.1)
        });
        let Some(placement) = under else {
            return;
        };
        let request = SelectionRequest {
            page: placement.page,
            from: page_point(placement, from),
            to: page_point(placement, to),
        };
        if self.selecting {
            self.queued_selection = Some(request);
        } else {
            self.start_selection(request, sender);
        }
    }

    fn start_selection(
        &mut self,
        request: SelectionRequest,
        sender: &ComponentSender<ReaderWindow>,
    ) {
        self.selecting = true;
        let source = Arc::clone(&self.source);
        let round = self.selection_round;
        sender.spawn_oneshot_command(move || {
            let SelectionRequest { page, from, to } = request;
            ReaderCommand::TextSelected(TextSelected {
                page,
                round,
                selection: source.select_text(page, from, to),
            })
        });
    }

    pub(super) fn finish_selection(
        &mut self,
        selected: TextSelected,
        sender: &ComponentSender<ReaderWindow>,
    ) {
        self.selecting = false;
        if selected.round == self.selection_round {
            self.selection = selected
                .selection
                .map(|selection| (selected.page, selection));
        }
        if let Some(request) = self.queued_selection.take() {
            self.start_selection(request, sender);
        }
    }

    /// Drops the selection. Returns whether there was one.
    pub(super) fn clear_selection(&mut self) -> bool {
        self.selection_round += 1;
        self.queued_selection = None;
        self.selection.take().is_some()
    }

    /// Starts loading the pages on screen and around them that are not loaded yet.
    pub(super) fn request_pages(&mut self, sender: &ComponentSender<ReaderWindow>) {
        let current = self.session.current_page();
        self.focus.store(current, Ordering::Relaxed);
        // A spread shows two pages per slot.
        let per_slot = if self.session.spread_enabled() { 2 } else { 1 };
        let reach = PREFETCH_AHEAD * per_slot;

        let visible = self.session.visible_pages();
        let mut wanted = visible.clone();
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
        self.failed.retain(|index, _| wanted.contains(index));
        // Pages around are loaded only as far as they all fit in the cache
        // with those on screen: one more would push out the oldest, which
        // would be loaded again, round and round.
        let mut planned = 0_usize;
        for (position, &index) in wanted.iter().enumerate() {
            let cost = self.cache.cost(&index).unwrap_or(self.typical_cost);
            planned = planned.saturating_add(cost);
            if position >= visible.len() && planned > PAGE_CACHE_BUDGET {
                break;
            }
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
        // Looked up last, the pages on screen are the last to be evicted.
        for index in &visible {
            self.cache.get(index);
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
                        self.typical_cost = self.typical_cost.max(cost);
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
                let selected = self.selection.as_ref();
                let selected = selected.filter(|(page, _)| *page == placement.page);
                Some(PlacedPage {
                    texture,
                    placement,
                    selected: selected.map_or_else(Vec::new, |(_, text)| text.areas.clone()),
                })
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

/// The point of a page that is drawn at a point of the view, or the nearest
/// one on the page.
fn page_point(placement: &Placement, (x, y): (f32, f32)) -> PagePoint {
    let bounds = placement.bounds;
    let strip = placement.source_right - placement.source_left;
    let across = placement.source_left + (x - bounds.x) / bounds.width * strip;
    PagePoint {
        x: across.clamp(0.0, 1.0),
        y: ((y - bounds.y) / bounds.height).clamp(0.0, 1.0),
    }
}
