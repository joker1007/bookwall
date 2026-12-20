//! Downloaded pages, covers and books kept on disk, up to a size limit.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

use crate::server::ServerId;

/// The share of its capacity a full cache frees at once: a tenth.
const SHED_SHARE: u64 = 10;
/// How files still being written are named; no entry's name starts with a dot.
const UNFINISHED_PREFIX: &str = ".tmp";
/// Longest file name component the cache writes, in bytes.
const MAX_NAME: usize = 120;

/// Names one cached resource of a server.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CacheKey {
    server: ServerId,
    group: String,
    name: String,
}

impl CacheKey {
    /// A page of the book the server calls `book`, counted from 0.
    #[must_use]
    pub fn page(server: ServerId, book: &str, index: usize) -> Self {
        Self::new(server, book, &index.to_string())
    }

    /// The file of the book the server calls `book`.
    #[must_use]
    pub fn file(server: ServerId, book: &str, extension: &str) -> Self {
        Self::new(server, book, &format!("book.{extension}"))
    }

    /// A response of the server kept to be revalidated, by its URL.
    #[must_use]
    pub fn response(server: ServerId, url: &str) -> Self {
        Self::new(server, "responses", url)
    }

    /// A cover image, by the URL it is served at.
    #[must_use]
    pub fn cover(server: ServerId, url: &str) -> Self {
        Self::new(server, "covers", url)
    }

    fn new(server: ServerId, group: &str, name: &str) -> Self {
        Self {
            server,
            group: file_name(group),
            name: file_name(name),
        }
    }

    fn relative_path(&self) -> PathBuf {
        [&self.server.to_string(), &self.group, &self.name]
            .iter()
            .collect()
    }
}

/// A name that is safe as one path component: other characters are escaped,
/// and a long name is cut and told apart by a hash.
fn file_name(name: &str) -> String {
    let mut safe = String::with_capacity(name.len());
    for byte in name.bytes() {
        let plain = byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_');
        // A leading dot would make a hidden file, or a parent directory.
        if plain || (byte == b'.' && !safe.is_empty()) {
            safe.push(char::from(byte));
        } else {
            let _ = write!(safe, "%{byte:02x}");
        }
    }
    if safe.len() <= MAX_NAME {
        return safe;
    }
    safe.truncate(MAX_NAME - 17);
    format!("{safe}~{:016x}", fnv1a(name.as_bytes()))
}

/// A hash that stays the same across Rust releases, unlike `DefaultHasher`,
/// so that the names of files kept from earlier runs are found again.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[derive(Debug)]
struct Entry {
    size: u64,
    /// When the entry was last used, on the index's clock.
    used: u64,
}

#[derive(Debug, Default)]
struct Index {
    entries: HashMap<PathBuf, Entry>,
    total: u64,
    clock: u64,
}

impl Index {
    fn touch(&mut self, path: &Path) -> bool {
        self.clock += 1;
        let clock = self.clock;
        self.entries
            .get_mut(path)
            .map(|entry| entry.used = clock)
            .is_some()
    }

    fn insert(&mut self, path: PathBuf, size: u64) {
        self.clock += 1;
        let entry = Entry {
            size,
            used: self.clock,
        };
        if let Some(old) = self.entries.insert(path, entry) {
            self.total -= old.size;
        }
        self.total += size;
    }

    fn remove(&mut self, path: &Path) {
        if let Some(entry) = self.entries.remove(path) {
            self.total -= entry.size;
        }
    }

    /// Forgets the least recently used entries until the rest fits
    /// `capacity`, and returns them. The entry at `keep` stays, even when
    /// it alone is too large.
    fn shed(&mut self, capacity: u64, keep: &Path) -> Vec<PathBuf> {
        let Some(mut excess) = self
            .total
            .checked_sub(capacity)
            .filter(|excess| *excess > 0)
        else {
            return Vec::new();
        };
        let mut by_use: Vec<(&PathBuf, &Entry)> = self
            .entries
            .iter()
            .filter(|(path, _)| path.as_path() != keep)
            .collect();
        by_use.sort_unstable_by_key(|(_, entry)| entry.used);
        let mut shed = Vec::new();
        for (path, entry) in by_use {
            if excess == 0 {
                break;
            }
            excess = excess.saturating_sub(entry.size);
            shed.push(path.clone());
        }
        for path in &shed {
            self.remove(path);
        }
        shed
    }
}

/// Files under one directory, the least recently used of which are deleted
/// when their total size passes the capacity, down to a little below it.
#[derive(Debug)]
pub struct DiskCache {
    root: PathBuf,
    capacity: u64,
    index: Mutex<Index>,
    /// Deletes the directory with the cache, when it is a temporary one.
    temporary: Option<tempfile::TempDir>,
}

impl DiskCache {
    /// Opens the cache in `root`, creating it as needed, to hold `capacity` bytes.
    ///
    /// # Errors
    ///
    /// Fails when the directory cannot be created or read.
    pub fn open(root: &Path, capacity: u64) -> io::Result<Self> {
        fs::create_dir_all(root)?;
        let mut files = Vec::new();
        collect_files(root, root, &mut files)?;
        // Entries from earlier runs are ordered by when they were last used.
        files.sort_by_key(|(_, _, modified)| *modified);
        let mut index = Index::default();
        for (path, size, _) in files {
            index.insert(path, size);
        }
        let cache = Self {
            root: root.to_owned(),
            capacity,
            index: Mutex::new(index),
            temporary: None,
        };
        let shed = cache.index().shed(capacity, Path::new(""));
        cache.delete(shed);
        Ok(cache)
    }

    /// Opens a cache in a new temporary directory, which goes with the cache.
    ///
    /// # Errors
    ///
    /// Fails when the directory cannot be created.
    pub fn temporary(capacity: u64) -> io::Result<Self> {
        let dir = tempfile::Builder::new().prefix("bookwall-").tempdir()?;
        let mut cache = Self::open(dir.path(), capacity)?;
        cache.temporary = Some(dir);
        Ok(cache)
    }

    fn index(&self) -> std::sync::MutexGuard<'_, Index> {
        self.index.lock().expect("cache index lock poisoned")
    }

    /// The cached bytes of `key`, if they are kept.
    #[must_use]
    pub fn get(&self, key: &CacheKey) -> Option<Vec<u8>> {
        let path = self.path(key)?;
        if let Ok(bytes) = fs::read(&path) {
            return Some(bytes);
        }
        let mut index = self.index();
        // It may have been written again since the read failed.
        if !path.is_file() {
            index.remove(&key.relative_path());
        }
        None
    }

    /// Whether `key` is kept, without counting this as a use.
    #[must_use]
    pub fn contains(&self, key: &CacheKey) -> bool {
        self.index().entries.contains_key(&key.relative_path())
    }

    /// The file that holds `key`, if it is kept. The file can be deleted
    /// when room is needed later.
    #[must_use]
    pub fn path(&self, key: &CacheKey) -> Option<PathBuf> {
        let relative = key.relative_path();
        if !self.index().touch(&relative) {
            return None;
        }
        let path = self.root.join(relative);
        // Best effort: keeps the order of use across runs.
        if let Ok(file) = File::options().write(true).open(&path) {
            let _ = file.set_modified(SystemTime::now());
        }
        Some(path)
    }

    /// Keeps `bytes` as `key`.
    ///
    /// # Errors
    ///
    /// Fails when the file cannot be written.
    pub fn put(&self, key: &CacheKey, bytes: &[u8]) -> io::Result<()> {
        self.put_with(key, |file| file.write_all(bytes)).map(drop)
    }

    /// Keeps what `write` writes as `key` and returns the file that holds it.
    /// Nothing is kept when `write` fails.
    ///
    /// # Errors
    ///
    /// Fails when `write` does or the file cannot be put in place.
    pub fn put_with<E: From<io::Error>>(
        &self,
        key: &CacheKey,
        write: impl FnOnce(&mut File) -> Result<(), E>,
    ) -> Result<PathBuf, E> {
        let relative = key.relative_path();
        let path = self.root.join(&relative);
        let dir = path.parent().unwrap_or(&self.root);
        fs::create_dir_all(dir)?;
        let mut temporary = tempfile::Builder::new()
            .prefix(UNFINISHED_PREFIX)
            .tempfile_in(dir)?;
        write(temporary.as_file_mut())?;
        let size = temporary.as_file().metadata()?.len();

        let shed = {
            let mut index = self.index();
            // Put in place under the index's lock, or a clean-up of the old
            // entry could take the new file for one it forgot.
            temporary.persist(&path).map_err(|error| error.error)?;
            index.insert(relative.clone(), size);
            if index.total > self.capacity {
                // Room is made for more than this entry, so that a full
                // cache is not put in order again for each entry it takes.
                index.shed(self.capacity - self.capacity / SHED_SHARE, &relative)
            } else {
                Vec::new()
            }
        };
        self.delete(shed);
        Ok(path)
    }

    /// Deletes everything kept for `server`.
    pub fn remove_server(&self, server: ServerId) {
        let prefix = PathBuf::from(server.to_string());
        let mut index = self.index();
        let paths: Vec<PathBuf> = index
            .entries
            .keys()
            .filter(|path| path.starts_with(&prefix))
            .cloned()
            .collect();
        for path in paths {
            index.remove(&path);
        }
        // Readers of the index are not held up while the files go. Best
        // effort: files left behind are found again at the next start.
        drop(index);
        let _ = fs::remove_dir_all(self.root.join(prefix));
    }

    /// How many bytes the cache holds before it deletes files.
    #[must_use]
    pub fn capacity(&self) -> u64 {
        self.capacity
    }

    /// The size of everything kept, in bytes.
    #[must_use]
    pub fn size(&self) -> u64 {
        self.index().total
    }

    /// Deletes the files of entries the index has forgotten. The index is
    /// free between files, so readers are not held up by a large clean-up.
    fn delete(&self, paths: Vec<PathBuf>) {
        for path in paths {
            let index = self.index();
            // The entry may have been written again since it was forgotten.
            if !index.entries.contains_key(&path) {
                let _ = fs::remove_file(self.root.join(&path));
            }
        }
    }
}

type FoundFile = (PathBuf, u64, SystemTime);

fn collect_files(root: &Path, dir: &Path, files: &mut Vec<FoundFile>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let metadata = entry.metadata()?;
        if metadata.is_dir() {
            collect_files(root, &path, files)?;
        } else if is_unfinished(&entry.file_name()) {
            // Left by a run that ended while it was writing the file.
            let _ = fs::remove_file(&path);
        } else if let Ok(relative) = path.strip_prefix(root) {
            let modified = metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            files.push((relative.to_owned(), metadata.len(), modified));
        }
    }
    Ok(())
}

fn is_unfinished(name: &std::ffi::OsStr) -> bool {
    name.to_string_lossy().starts_with(UNFINISHED_PREFIX)
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    const SERVER: ServerId = ServerId::new(1);

    fn page(index: usize) -> CacheKey {
        CacheKey::page(SERVER, "urn:bookwall:book:42", index)
    }

    #[test]
    fn names_are_safe_path_components() {
        assert_eq!(
            file_name("urn:bookwall:book:42"),
            "urn%3abookwall%3abook%3a42"
        );
        assert_eq!(file_name("../etc"), "%2e.%2fetc");
        assert_eq!(file_name(".."), "%2e.");
        assert_eq!(file_name("book.epub"), "book.epub");
        let long = "x".repeat(500);
        let name = file_name(&long);
        assert_eq!(name.len(), MAX_NAME);
        assert_ne!(name, file_name(&"x".repeat(501)));
    }

    #[test]
    fn long_names_hash_the_same_in_every_build() {
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a(b"foobar"), 0x8594_4171_f739_67e8);
    }

    #[test]
    fn bytes_are_kept_per_key() {
        let dir = TempDir::new().expect("tempdir");
        let cache = DiskCache::open(dir.path(), 1000).expect("cache");
        assert_eq!(cache.get(&page(0)), None);
        cache.put(&page(0), b"zero").expect("kept");
        cache.put(&page(1), b"one").expect("kept");
        let elsewhere = CacheKey::page(ServerId::new(2), "urn:bookwall:book:42", 0);
        cache.put(&elsewhere, b"other").expect("kept");
        assert_eq!(cache.get(&page(0)).as_deref(), Some(b"zero".as_slice()));
        assert_eq!(cache.get(&page(1)).as_deref(), Some(b"one".as_slice()));
        assert_eq!(cache.size(), 12);

        cache.put(&page(0), b"replaced").expect("kept");
        assert_eq!(cache.get(&page(0)).as_deref(), Some(b"replaced".as_slice()));
        assert_eq!(cache.size(), 16);

        cache.remove_server(SERVER);
        assert_eq!(cache.get(&page(0)), None);
        assert_eq!(cache.get(&elsewhere).as_deref(), Some(b"other".as_slice()));
        assert_eq!(cache.size(), 5);
    }

    #[test]
    fn the_least_recently_used_entries_make_room() {
        let dir = TempDir::new().expect("tempdir");
        let cache = DiskCache::open(dir.path(), 10).expect("cache");
        cache.put(&page(0), b"aaaa").expect("kept");
        cache.put(&page(1), b"bbbb").expect("kept");
        assert!(cache.get(&page(0)).is_some(), "page 0 is used again");
        cache.put(&page(2), b"cccc").expect("kept");

        assert_eq!(
            cache.get(&page(1)),
            None,
            "the page unused for longest is dropped"
        );
        assert!(cache.get(&page(0)).is_some());
        assert!(cache.get(&page(2)).is_some());
        assert_eq!(cache.size(), 8);

        // An entry larger than the whole cache is still kept, alone.
        cache.put(&page(3), &[0; 64]).expect("kept");
        assert_eq!(cache.size(), 64);
        assert!(cache.path(&page(3)).is_some_and(|path| path.is_file()));
    }

    #[test]
    fn a_large_entry_makes_room_by_dropping_many_at_once() {
        let dir = TempDir::new().expect("tempdir");
        let cache = DiskCache::open(dir.path(), 100).expect("cache");
        for index in 0..20 {
            cache.put(&page(index), b"aaaaa").expect("kept");
        }
        assert!(cache.get(&page(3)).is_some(), "page 3 is used again");
        cache.put(&page(99), &[0; 80]).expect("kept");

        let kept: Vec<usize> = (0..20)
            .filter(|index| cache.path(&page(*index)).is_some_and(|path| path.is_file()))
            .collect();
        assert_eq!(kept, [3, 19], "the pages used last stay");
        assert_eq!(cache.size(), 90, "a tenth of the cache is free again");
        let files = fs::read_dir(dir.path().join("1/urn%3abookwall%3abook%3a42"));
        assert_eq!(files.expect("the book's directory").count(), 3);

        // The room made takes the next entries without dropping any.
        cache.put(&page(20), b"aaaaa").expect("kept");
        cache.put(&page(21), b"aaaaa").expect("kept");
        assert_eq!(cache.size(), 100);
        assert!(cache.get(&page(3)).is_some());
    }

    #[test]
    fn a_reopened_cache_knows_its_files_and_fits_a_smaller_capacity() {
        let dir = TempDir::new().expect("tempdir");
        {
            let cache = DiskCache::open(dir.path(), 100).expect("cache");
            cache.put(&page(0), b"aaaa").expect("kept");
            cache.put(&page(1), b"bbbb").expect("kept");
        }
        let cache = DiskCache::open(dir.path(), 100).expect("cache");
        assert_eq!(cache.size(), 8);
        assert_eq!(cache.get(&page(1)).as_deref(), Some(b"bbbb".as_slice()));
        drop(cache);

        let smaller = DiskCache::open(dir.path(), 4).expect("cache");
        assert_eq!(smaller.size(), 4);
    }

    #[test]
    fn a_failed_write_keeps_nothing() {
        let dir = TempDir::new().expect("tempdir");
        let cache = DiskCache::open(dir.path(), 100).expect("cache");
        let failed: Result<PathBuf, io::Error> = cache.put_with(&page(0), |file| {
            file.write_all(b"partial")?;
            Err(io::Error::other("the download broke off"))
        });
        assert!(failed.is_err());
        assert_eq!(cache.get(&page(0)), None);
        assert_eq!(cache.size(), 0);
    }

    #[test]
    fn files_left_unfinished_are_deleted_when_the_cache_opens() {
        let dir = TempDir::new().expect("tempdir");
        {
            let cache = DiskCache::open(dir.path(), 100).expect("cache");
            cache.put(&page(0), b"aaaa").expect("kept");
        }
        let book = dir.path().join(page(0).relative_path());
        let unfinished = book.with_file_name(".tmpAbC123");
        fs::write(&unfinished, b"half a book").expect("writable");

        let cache = DiskCache::open(dir.path(), 100).expect("cache");
        assert_eq!(cache.size(), 4);
        assert!(!unfinished.exists());
        assert_eq!(cache.get(&page(0)).as_deref(), Some(b"aaaa".as_slice()));
    }

    #[test]
    fn a_temporary_cache_takes_its_directory_with_it() {
        let cache = DiskCache::temporary(100).expect("cache");
        cache.put(&page(0), b"aaaa").expect("kept");
        let file = cache.path(&page(0)).expect("kept");
        assert!(file.is_file());
        drop(cache);
        assert!(!file.exists());
    }
}
