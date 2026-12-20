//! Page ordering shared with the server (`Parsers.natural_sort`) and the Android
//! app, so a page index means the same page everywhere.

use std::cmp::Ordering;
use std::collections::HashMap;

/// Case-insensitive order where digit runs compare numerically, so `2.jpg`
/// precedes `10.jpg`. Ties fall back to the raw name.
#[must_use]
pub fn compare(a: &str, b: &str) -> Ordering {
    let (lower_a, lower_b) = (a.to_lowercase(), b.to_lowercase());
    let (mut chunks_a, mut chunks_b) = (Chunks(&lower_a), Chunks(&lower_b));
    loop {
        match (chunks_a.next(), chunks_b.next()) {
            (Some(x), Some(y)) => match compare_chunk(x, y) {
                Ordering::Equal => {}
                unequal => return unequal,
            },
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
        }
    }
}

/// [`compare`] order, except that a directory whose file names all share one
/// length (zero-padded, or base-36 IDs like `image_rsrc3A0`) is put in
/// lexicographic order among the slots it already holds.
#[must_use]
pub fn sort(names: Vec<String>) -> Vec<String> {
    sort_by_name(names, String::as_str)
}

/// [`sort`] order of `items` by the name `name` gives each.
///
/// # Panics
///
/// Never, unless this function is wrong: each item is placed once.
#[must_use]
pub fn sort_by_name<T>(mut items: Vec<T>, name: impl Fn(&T) -> &str) -> Vec<T> {
    items.sort_by(|a, b| compare(name(a), name(b)));

    let mut by_dir: HashMap<&str, Vec<usize>> = HashMap::new();
    for (slot, item) in items.iter().enumerate() {
        by_dir.entry(dir_name(name(item))).or_default().push(slot);
    }
    let mut placed: Vec<usize> = (0..items.len()).collect();
    for slots in by_dir.into_values() {
        let mut lengths = slots
            .iter()
            .map(|&slot| base_name(name(&items[slot])).chars().count());
        let Some(first) = lengths.next() else {
            continue;
        };
        if slots.len() < 2 || lengths.any(|length| length != first) {
            continue;
        }
        let mut lexical = slots.clone();
        lexical.sort_by(|&a, &b| {
            let (a, b) = (name(&items[a]), name(&items[b]));
            a.to_lowercase()
                .cmp(&b.to_lowercase())
                .then_with(|| a.cmp(b))
        });
        for (slot, item) in slots.into_iter().zip(lexical) {
            placed[slot] = item;
        }
    }

    let mut items: Vec<Option<T>> = items.into_iter().map(Some).collect();
    placed
        .into_iter()
        .map(|item| items[item].take().expect("each item is placed once"))
        .collect()
}

/// [`sort`] order, with the first file explicitly named as a front cover moved
/// to the front.
#[must_use]
pub fn order_pages(names: Vec<String>) -> Vec<String> {
    order_pages_by_name(names, String::as_str)
}

/// [`order_pages`] order of `items` by the name `name` gives each.
#[must_use]
pub fn order_pages_by_name<T>(items: Vec<T>, name: impl Fn(&T) -> &str) -> Vec<T> {
    let mut sorted = sort_by_name(items, &name);
    if let Some(position) = sorted.iter().position(|item| is_cover_name(name(item))) {
        let cover = sorted.remove(position);
        sorted.insert(0, cover);
    }
    sorted
}

fn is_cover_name(name: &str) -> bool {
    let base = base_name(name);
    let stem = base
        .rsplit_once('.')
        .map_or(base, |(stem, _)| stem)
        .to_lowercase();
    let front = contains_word(&stem, "cover") || stem.contains("表紙");
    let back = contains_word(&stem, "back") || contains_word(&stem, "ura") || stem.contains('裏');
    front && !back
}

/// Whether `word` occurs in `text` without an ASCII letter right before or after it.
fn contains_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(start, _)| {
        let before = text[..start].chars().next_back();
        let after = text[start + word.len()..].chars().next();
        !before.is_some_and(|c| c.is_ascii_lowercase())
            && !after.is_some_and(|c| c.is_ascii_lowercase())
    })
}

fn dir_name(name: &str) -> &str {
    name.rsplit_once('/').map_or(".", |(dir, _)| dir)
}

fn base_name(name: &str) -> &str {
    name.rsplit_once('/').map_or(name, |(_, base)| base)
}

/// Splits a string into maximal runs of ASCII digits and of everything else.
struct Chunks<'a>(&'a str);

impl<'a> Iterator for Chunks<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<&'a str> {
        let first = self.0.chars().next()?;
        let digits = first.is_ascii_digit();
        let end = self
            .0
            .find(|c: char| c.is_ascii_digit() != digits)
            .unwrap_or(self.0.len());
        let (chunk, rest) = self.0.split_at(end);
        self.0 = rest;
        Some(chunk)
    }
}

fn compare_chunk(a: &str, b: &str) -> Ordering {
    let a_digits = a.starts_with(|c: char| c.is_ascii_digit());
    let b_digits = b.starts_with(|c: char| c.is_ascii_digit());
    match (a_digits, b_digits) {
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        (false, false) => a.cmp(b),
        (true, true) => {
            let (a, b) = (a.trim_start_matches('0'), b.trim_start_matches('0'));
            a.len().cmp(&b.len()).then_with(|| a.cmp(b))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(names: &[&str]) -> Vec<String> {
        names.iter().map(ToString::to_string).collect()
    }

    // Vectors shared with server/spec/services/parsers_spec.rb and the Android NaturalOrderTest.
    #[test]
    fn sorts_digit_runs_numerically_and_case_insensitively() {
        let mut names = strings(&[
            "Page10.jpg",
            "page2.jpg",
            "page1.jpg",
            "page01.jpg",
            "Page1.jpg",
            "ch10/001.jpg",
            "ch2/010.jpg",
            "ch2/2.jpg",
            "cover.jpg",
            "a.jpg",
        ]);
        names.sort_by(|a, b| compare(a, b));
        assert_eq!(
            names,
            [
                "a.jpg",
                "ch2/2.jpg",
                "ch2/010.jpg",
                "ch10/001.jpg",
                "cover.jpg",
                "Page1.jpg",
                "page01.jpg",
                "page1.jpg",
                "page2.jpg",
                "Page10.jpg",
            ]
        );
    }

    #[test]
    fn sorts_a_directory_of_equal_length_names_lexicographically() {
        let names = strings(&[
            "x/cover.jpeg",
            "x/o/image_rsrc3A0.jpg",
            "x/o/image_rsrc300.jpg",
            "x/o/image_rsrc2ZZ.jpg",
            "x/o/image_rsrc39Z.jpg",
        ]);
        assert_eq!(
            sort(names),
            [
                "x/cover.jpeg",
                "x/o/image_rsrc2ZZ.jpg",
                "x/o/image_rsrc300.jpg",
                "x/o/image_rsrc39Z.jpg",
                "x/o/image_rsrc3A0.jpg",
            ]
        );
    }

    #[test]
    fn moves_the_first_front_cover_named_file_to_the_front() {
        let names = strings(&[
            "10.jpg",
            "2.jpg",
            "back-cover.jpg",
            "表紙裏.jpg",
            "x/Cover.JPG",
            "discover.jpg",
            "covers/1.jpg",
            "表紙.jpg",
        ]);
        assert_eq!(
            order_pages(names),
            [
                "x/Cover.JPG",
                "2.jpg",
                "10.jpg",
                "back-cover.jpg",
                "covers/1.jpg",
                "discover.jpg",
                "表紙.jpg",
                "表紙裏.jpg",
            ]
        );
    }
}
