//! Saving where a book was left.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use bookwall_core::epub::EpubPosition;
use bookwall_core::store::{BookKey, SavedReaderState, Store};
use bookwall_core::sync::{Progress, ProgressPusher};
use relm4::gtk::glib;

/// How long changes are collected before the latest one is written.
const SAVE_DELAY: Duration = Duration::from_millis(500);

/// Writes a value that changes in bursts, such as the position while pages
/// are turned: only the latest value of a burst is written.
pub(super) struct Debounced<T> {
    write: Box<dyn Fn(T)>,
    pending: Cell<Option<T>>,
    timer: RefCell<Option<glib::SourceId>>,
}

impl<T> fmt::Debug for Debounced<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Debounced")
            .field("waiting", &self.timer.borrow().is_some())
            .finish_non_exhaustive()
    }
}

impl<T: 'static> Debounced<T> {
    pub(super) fn new(write: impl Fn(T) + 'static) -> Rc<Self> {
        Rc::new(Self {
            write: Box::new(write),
            pending: Cell::new(None),
            timer: RefCell::new(None),
        })
    }

    /// Writes `value` after a short delay, replacing a value still waiting to be written.
    pub(super) fn schedule(self: &Rc<Self>, value: T) {
        self.pending.set(Some(value));
        let mut timer = self.timer.borrow_mut();
        if timer.is_some() {
            return;
        }
        let saver = Rc::downgrade(self);
        *timer = Some(glib::timeout_add_local_once(SAVE_DELAY, move || {
            if let Some(saver) = saver.upgrade() {
                // The source is gone once it has fired; it must not be removed again.
                saver.timer.take();
                saver.write_pending();
            }
        }));
    }

    /// Writes the waiting value now.
    pub(super) fn flush(&self) {
        if let Some(timer) = self.timer.take() {
            timer.remove();
        }
        self.write_pending();
    }

    fn write_pending(&self) {
        if let Some(value) = self.pending.take() {
            (self.write)(value);
        }
    }
}

pub(super) type ProgressSaver = Debounced<SavedReaderState>;

/// Saves the page and settings of a book read page by page, and tells the
/// book's server the page through `pusher`.
pub(super) fn page_saver(
    store: Rc<Store>,
    book: BookKey,
    pusher: Option<ProgressPusher>,
) -> Rc<ProgressSaver> {
    let sent = Cell::new(None);
    Debounced::new(move |state: SavedReaderState| {
        if let Err(error) = store.save_reader_state(&book, &state) {
            tracing::warn!(%error, book = book.as_str(), "cannot save the reader state");
        }
        // A change of settings alone is nothing the server keeps.
        let page = Some(state.current_page);
        if let Some(pusher) = &pusher
            && sent.replace(page) != page
        {
            pusher.push(Progress::Page(state.current_page));
        }
    })
}

/// Saves the position in an EPUB, and tells the book's server through `pusher`.
pub(super) fn epub_saver(
    store: Rc<Store>,
    book: BookKey,
    pusher: Option<ProgressPusher>,
) -> Rc<Debounced<EpubPosition>> {
    Debounced::new(move |position: EpubPosition| {
        if let Err(error) = store.save_epub_position(&book, &position) {
            tracing::warn!(%error, book = book.as_str(), "cannot save the EPUB position");
        }
        if let Some(pusher) = &pusher {
            pusher.push(Progress::Epub(position));
        }
    })
}
