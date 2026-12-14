//! A least-recently-used cache bounded by the total size of its values.

use std::borrow::Borrow;
use std::collections::HashMap;
use std::hash::Hash;

/// Keeps values until their combined cost exceeds a budget, then drops the
/// least recently used ones. The value type is up to the caller, so a GUI can
/// cache its own texture type and the bytes are held only once.
#[derive(Debug)]
pub struct PageCache<K, V> {
    budget: usize,
    used: usize,
    clock: u64,
    entries: HashMap<K, Entry<V>>,
}

#[derive(Debug)]
struct Entry<V> {
    value: V,
    cost: usize,
    last_used: u64,
}

impl<K: Hash + Eq + Clone, V> PageCache<K, V> {
    /// A cache that holds values up to `budget` in total cost, in bytes.
    #[must_use]
    pub fn new(budget: usize) -> Self {
        Self {
            budget,
            used: 0,
            clock: 0,
            entries: HashMap::new(),
        }
    }

    /// Stores `value`, evicting older values to stay within the budget. The
    /// new value is kept even when it alone exceeds the budget.
    pub fn insert(&mut self, key: K, value: V, cost: usize) {
        self.remove(&key);
        while self.used + cost > self.budget {
            let oldest = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(candidate, _)| candidate.clone());
            let Some(oldest) = oldest else { break };
            self.remove(&oldest);
        }
        let last_used = self.tick();
        self.used += cost;
        self.entries.insert(
            key,
            Entry {
                value,
                cost,
                last_used,
            },
        );
    }

    /// Looks a value up, marking it as recently used.
    pub fn get<Q>(&mut self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        let now = self.tick();
        let entry = self.entries.get_mut(key)?;
        entry.last_used = now;
        Some(&entry.value)
    }

    /// Looks a value up without marking it as used.
    #[must_use]
    pub fn peek<Q>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.entries.get(key).map(|entry| &entry.value)
    }

    /// What the value of `key` was said to cost, if it is kept.
    #[must_use]
    pub fn cost<Q>(&self, key: &Q) -> Option<usize>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.entries.get(key).map(|entry| entry.cost)
    }

    #[must_use]
    pub fn contains<Q>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.entries.contains_key(key)
    }

    pub fn remove<Q>(&mut self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        let entry = self.entries.remove(key)?;
        self.used -= entry.cost;
        Some(entry.value)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn tick(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evicts_the_least_recently_used_value_over_budget() {
        let mut cache = PageCache::new(30);
        cache.insert(1, "one", 10);
        cache.insert(2, "two", 10);
        cache.insert(3, "three", 10);
        assert_eq!(cache.get(&1), Some(&"one"));

        cache.insert(4, "four", 10);

        assert!(!cache.contains(&2), "2 was the least recently used");
        assert!(cache.contains(&1) && cache.contains(&3) && cache.contains(&4));
    }

    #[test]
    fn keeps_a_value_larger_than_the_whole_budget() {
        let mut cache = PageCache::new(10);
        cache.insert(1, "small", 5);
        cache.insert(2, "huge", 100);
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.get(&2), Some(&"huge"));
    }

    #[test]
    fn replacing_a_key_releases_its_old_cost() {
        let mut cache = PageCache::new(20);
        cache.insert(1, "a", 15);
        cache.insert(1, "b", 5);
        cache.insert(2, "c", 15);
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.remove(&1), Some("b"));
        assert!(!cache.is_empty());
    }
}
