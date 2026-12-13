//! Reads a document's outline, which poppler-rs does not bind.

use std::ffi::CStr;

use bookwall_core::pdf::TocEntry;
use gio::glib::translate::ToGlibPtr;
use poppler::ffi;

/// Outlines nested deeper than this are cut off: a guard against cycles in
/// damaged files.
const MAX_DEPTH: usize = 32;

pub(crate) fn read(document: &poppler::Document) -> Vec<TocEntry> {
    let mut entries = Vec::new();
    // SAFETY: `document` is a live PopplerDocument for the whole call.
    let root = unsafe { ffi::poppler_index_iter_new(document.to_glib_none().0) };
    // SAFETY: `root` is null or a fresh iterator that `walk` takes over.
    unsafe { walk(document, root, 0, &mut entries) };
    entries
}

/// Appends the entries of one outline level and those below it, then frees
/// the iterator.
///
/// # Safety
///
/// `iter` must be null or an iterator of `document` that the caller owns
/// and does not use afterwards.
unsafe fn walk(
    document: &poppler::Document,
    iter: *mut ffi::PopplerIndexIter,
    depth: usize,
    entries: &mut Vec<TocEntry>,
) {
    if iter.is_null() {
        return;
    }
    loop {
        // SAFETY: `iter` is a valid iterator; the action it returns is ours to free.
        let action = unsafe { ffi::poppler_index_iter_get_action(iter) };
        if !action.is_null() {
            // SAFETY: `action` is a valid PopplerAction until it is freed below.
            if let Some(entry) = unsafe { entry_of(document, action, depth) } {
                entries.push(entry);
            }
            // SAFETY: `action` came from poppler_index_iter_get_action and is not used again.
            unsafe { ffi::poppler_action_free(action) };
        }
        if depth < MAX_DEPTH {
            // SAFETY: `iter` is valid; the child is null or a new iterator we own.
            let child = unsafe { ffi::poppler_index_iter_get_child(iter) };
            // SAFETY: `child` is null or owned by us and handed over.
            unsafe { walk(document, child, depth + 1, entries) };
        }
        // SAFETY: `iter` is valid.
        if unsafe { ffi::poppler_index_iter_next(iter) } == 0 {
            break;
        }
    }
    // SAFETY: `iter` is owned by this call and not used after this.
    unsafe { ffi::poppler_index_iter_free(iter) };
}

/// # Safety
///
/// `action` must point to a valid PopplerAction.
unsafe fn entry_of(
    document: &poppler::Document,
    action: *const ffi::PopplerAction,
    depth: usize,
) -> Option<TocEntry> {
    // SAFETY: every member of the union starts with the type and the title.
    let any = unsafe { (*action).any };
    if any.title.is_null() {
        return None;
    }
    // SAFETY: a non-null title is a NUL-terminated string owned by the action.
    let title = unsafe { CStr::from_ptr(any.title) }
        .to_string_lossy()
        .trim()
        .to_owned();
    let page = if any.type_ == ffi::POPPLER_ACTION_GOTO_DEST {
        // SAFETY: the type says the action is the goto_dest member.
        let dest = unsafe { (*action).goto_dest.dest };
        // SAFETY: `dest` is null or a destination owned by the action.
        unsafe { page_of(document, dest) }
    } else {
        None
    };
    Some(TocEntry { title, page, depth })
}

/// The page a destination leads to, counted from 0.
///
/// # Safety
///
/// `dest` must be null or point to a valid PopplerDest.
unsafe fn page_of(document: &poppler::Document, dest: *const ffi::PopplerDest) -> Option<usize> {
    if dest.is_null() {
        return None;
    }
    // SAFETY: `dest` is valid, and these fields precede the part of the
    // struct the bindings cannot describe.
    let (kind, page_num, name) = unsafe { ((*dest).type_, (*dest).page_num, (*dest).named_dest) };
    if kind == ffi::POPPLER_DEST_NAMED {
        if name.is_null() {
            return None;
        }
        // SAFETY: `document` is live and `name` is a NUL-terminated string.
        let resolved = unsafe { ffi::poppler_document_find_dest(document.to_glib_none().0, name) };
        if resolved.is_null() {
            return None;
        }
        // SAFETY: `resolved` is a valid destination that we own.
        let page_num = unsafe { (*resolved).page_num };
        // SAFETY: `resolved` came from poppler_document_find_dest and is not used again.
        unsafe { ffi::poppler_dest_free(resolved) };
        return page_index(page_num);
    }
    page_index(page_num)
}

/// Poppler counts pages from 1 and uses 0 for "unknown".
fn page_index(page_num: i32) -> Option<usize> {
    usize::try_from(page_num).ok()?.checked_sub(1)
}
