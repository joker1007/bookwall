//! Telling a server how far a book has been read, and asking it.

use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::json;
use url::Url;

use crate::catalog::Catalog;
use crate::epub::EpubPosition;
use crate::opds::{Book, FeedLinks};
use crate::remote::{RemoteError, Verb};
use crate::server::Server;

/// Positions closer than this are the same place in an EPUB.
const SAME_PLACE: f64 = 0.001;

/// How far a book has been read.
#[derive(Debug, Clone, PartialEq)]
pub enum Progress {
    /// The page shown, counted from 0.
    Page(usize),
    Epub(EpubPosition),
}

/// What a server knows of how far a book has been read.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ServerProgress {
    /// Counted from 0.
    pub page: Option<usize>,
    pub epub: Option<EpubPosition>,
}

#[derive(Deserialize)]
struct ProgressDocument {
    current_page: Option<usize>,
    epub_cfi: Option<String>,
    progress_fraction: Option<f64>,
}

/// Where the progress of one book is kept on its server.
#[derive(Debug, Clone)]
pub struct ProgressSync {
    catalog: Arc<Catalog>,
    url: Url,
}

impl ProgressSync {
    /// `None` when the server keeps no progress or the book has no id it knows.
    #[must_use]
    pub fn for_book(catalog: Arc<Catalog>, server: &Server, book: &Book) -> Option<Self> {
        let template = server.progress_sync.as_deref()?;
        let href = FeedLinks::progress_href(template, book.numeric_id()?);
        let url = server.profile.base_url().join(&href).ok()?;
        Some(Self { catalog, url })
    }

    /// # Errors
    ///
    /// Fails when the server cannot be reached or refuses the progress.
    pub fn push(&self, progress: &Progress) -> Result<(), RemoteError> {
        let body = match progress {
            Progress::Page(page) => json!({ "current_page": page }),
            Progress::Epub(position) => json!({
                "epub_cfi": position.cfi,
                "progress_fraction": position.fraction,
            }),
        };
        let remote = self.catalog.remote();
        remote.send_json(Verb::Put, &self.url, body.to_string())
    }

    /// # Errors
    ///
    /// Fails when the server cannot be reached or its answer cannot be understood.
    pub fn pull(&self) -> Result<ServerProgress, RemoteError> {
        let body = self.catalog.remote().json(&self.url)?;
        let document: ProgressDocument =
            serde_json::from_str(&body).map_err(|error| RemoteError::Answer(error.into()))?;
        let epub = document.epub_cfi.filter(|cfi| !cfi.is_empty());
        Ok(ServerProgress {
            page: document.current_page,
            epub: epub.map(|cfi| EpubPosition {
                cfi,
                fraction: document.progress_fraction.unwrap_or(0.0),
            }),
        })
    }
}

/// The position to resume an EPUB from: the one further into the book. The
/// one kept here wins a tie, so that a position just saved is not replaced by
/// a slightly older one from the server.
#[must_use]
pub fn furthest_epub(
    local: Option<EpubPosition>,
    server: Option<EpubPosition>,
) -> Option<EpubPosition> {
    match (local, server) {
        (Some(local), Some(server)) if server.fraction > local.fraction + SAME_PLACE => {
            Some(server)
        }
        (Some(local), _) => Some(local),
        (None, server) => server,
    }
}

/// Counts the progress still on its way to a server, so that the application
/// can wait for it before it exits.
#[derive(Debug, Default)]
pub struct SyncActivity {
    pending: Mutex<usize>,
    settled: Condvar,
}

impl SyncActivity {
    fn started(&self) {
        *self.pending.lock().expect("lock poisoned") += 1;
    }

    fn finished(&self, count: usize) {
        let mut pending = self.pending.lock().expect("lock poisoned");
        *pending = pending.saturating_sub(count);
        if *pending == 0 {
            self.settled.notify_all();
        }
    }

    /// Waits until nothing is on its way, for `limit` at most. Returns
    /// whether everything arrived.
    ///
    /// # Panics
    ///
    /// Panics when a thread panicked while it counted.
    pub fn wait_idle(&self, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
        let mut pending = self.pending.lock().expect("lock poisoned");
        while *pending > 0 {
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                return false;
            };
            let (guard, _) = self
                .settled
                .wait_timeout(pending, left)
                .expect("lock poisoned");
            pending = guard;
        }
        true
    }
}

/// Sends the progress of one book to its server from a thread of its own.
/// Only the latest progress is sent when several wait; one that fails to
/// arrive is dropped, and the next one makes up for it.
#[derive(Debug)]
pub struct ProgressPusher {
    queue: Sender<Progress>,
    activity: Arc<SyncActivity>,
}

impl ProgressPusher {
    #[must_use]
    pub fn new(sync: ProgressSync, activity: Arc<SyncActivity>) -> Self {
        let (queue, waiting) = mpsc::channel::<Progress>();
        let worker = {
            let activity = Arc::clone(&activity);
            move || {
                while let Ok(mut progress) = waiting.recv() {
                    let mut taken = 1;
                    while let Ok(newer) = waiting.try_recv() {
                        progress = newer;
                        taken += 1;
                    }
                    if let Err(error) = sync.push(&progress) {
                        tracing::warn!(
                            error = &error as &dyn std::error::Error,
                            "cannot send the progress to the server"
                        );
                    }
                    activity.finished(taken);
                }
            }
        };
        if let Err(error) = thread::Builder::new()
            .name("progress-sync".to_owned())
            .spawn(worker)
        {
            tracing::warn!(%error, "cannot start the progress sync thread");
        }
        Self { queue, activity }
    }

    pub fn push(&self, progress: Progress) {
        self.activity.started();
        if self.queue.send(progress).is_err() {
            // The thread could not be started.
            self.activity.finished(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(fraction: f64) -> Option<EpubPosition> {
        Some(EpubPosition {
            cfi: format!("cfi-{fraction}"),
            fraction,
        })
    }

    #[test]
    fn the_position_further_into_the_book_is_resumed() {
        assert_eq!(furthest_epub(None, None), None);
        assert_eq!(furthest_epub(at(0.2), None), at(0.2));
        assert_eq!(furthest_epub(None, at(0.4)), at(0.4));
        assert_eq!(furthest_epub(at(0.2), at(0.4)), at(0.4));
        assert_eq!(furthest_epub(at(0.4), at(0.2)), at(0.4));
        assert_eq!(furthest_epub(at(0.4), at(0.4005)), at(0.4));
    }
}
