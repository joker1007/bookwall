//! Saving where a book was left.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use bookwall_core::store::{BookKey, SavedReaderState, Store};
use relm4::gtk::glib;

/// How long page turns are collected before the position is written.
const SAVE_DELAY: Duration = Duration::from_millis(500);

/// Writes a book's reader state to the store, coalescing rapid changes.
pub(super) struct ProgressSaver {
    store: Rc<Store>,
    book: BookKey,
    pending: Cell<Option<SavedReaderState>>,
    timer: RefCell<Option<glib::SourceId>>,
}

impl ProgressSaver {
    pub(super) fn new(store: Rc<Store>, book: BookKey) -> Rc<Self> {
        Rc::new(Self {
            store,
            book,
            pending: Cell::new(None),
            timer: RefCell::new(None),
        })
    }

    /// Saves `state` after a short delay, replacing a state still waiting to be saved.
    pub(super) fn schedule(self: &Rc<Self>, state: SavedReaderState) {
        self.pending.set(Some(state));
        let mut timer = self.timer.borrow_mut();
        if timer.is_some() {
            return;
        }
        let saver = Rc::downgrade(self);
        *timer = Some(glib::timeout_add_local_once(SAVE_DELAY, move || {
            if let Some(saver) = saver.upgrade() {
                // The source is gone once it has fired; it must not be removed again.
                saver.timer.take();
                saver.write();
            }
        }));
    }

    /// Saves the waiting state now.
    pub(super) fn flush(&self) {
        if let Some(timer) = self.timer.take() {
            timer.remove();
        }
        self.write();
    }

    fn write(&self) {
        let Some(state) = self.pending.take() else {
            return;
        };
        if let Err(error) = self.store.save_reader_state(&self.book, &state) {
            tracing::warn!(%error, book = self.book.as_str(), "cannot save the reader state");
        }
    }
}
