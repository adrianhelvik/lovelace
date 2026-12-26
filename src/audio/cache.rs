//! A memory-bounded cache for results that are slow to compute.
//!
//! The DAW renders the whole song on every play and every edit. A decoded WAV
//! file or a vocal render does not change between two renders, so the second
//! render reads it from here instead.
//!
//! The cache has two rules:
//!
//! - The values it holds add up to at most a fixed number of bytes. When a new
//!   value does not fit, the entries that were used longest ago go first.
//! - When two threads ask for the same key at the same time, one computes the
//!   value and the other waits for it. Nobody computes the same thing twice.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Arc, Mutex, MutexGuard};

/// The value of one key. It is empty until the first caller has computed it.
type Slot<V> = Arc<Mutex<Option<V>>>;

struct Entry<V> {
    slot: Slot<V>,
    /// Size of the value, or `0` while the value is still being computed.
    bytes: usize,
    /// True once the value is computed and counted against the budget. Only
    /// such an entry can be dropped to make room.
    ready: bool,
    /// The tick of the last lookup. The entry with the lowest tick leaves first.
    last_used: u64,
}

struct State<K, V> {
    entries: HashMap<K, Entry<V>>,
    used_bytes: usize,
    budget_bytes: usize,
    tick: u64,
}

/// A cache from `K` to `V`. `V` should be cheap to clone, such as an `Arc`.
pub struct ComputeCache<K, V> {
    state: Mutex<State<K, V>>,
}

/// Lock a mutex even when another thread panicked while holding it. Every
/// critical section in this file leaves the data consistent at each step, so
/// the data is still valid after such a panic.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl<K: Hash + Eq + Clone, V: Clone> ComputeCache<K, V> {
    /// An empty cache that holds values of at most `budget_bytes` bytes in total.
    pub fn new(budget_bytes: usize) -> Self {
        Self {
            state: Mutex::new(State {
                entries: HashMap::new(),
                used_bytes: 0,
                budget_bytes,
                tick: 0,
            }),
        }
    }

    /// The value for `key`. When the cache has none, `compute` makes it and
    /// `size_of` says how many bytes it takes.
    ///
    /// `compute` runs without any lock held on the cache, so lookups of other
    /// keys do not wait for it. When `compute` fails or panics, nothing is
    /// stored and the next call for the key computes again.
    ///
    /// A value larger than the whole budget is returned but not kept.
    pub fn get_or_try_compute<E>(
        &self,
        key: &K,
        size_of: impl Fn(&V) -> usize,
        compute: impl FnOnce() -> Result<V, E>,
    ) -> Result<V, E> {
        let mut compute = Some(compute);
        loop {
            let slot = self.slot_for(key);

            // Holding the slot lock while computing makes a second caller for
            // the same key wait here, and then find the value ready.
            let mut value = lock(&slot);
            if let Some(ready) = value.as_ref() {
                return Ok(ready.clone());
            }
            // The caller this one waited for may have failed. Its entry is
            // then gone, and another caller may already compute the key under
            // a new entry. Starting over joins that caller.
            if !self.holds(key, &slot) {
                continue;
            }
            // Until the value is stored, the entry is an empty placeholder.
            // This removes the placeholder when `compute` fails or panics.
            let placeholder = Placeholder { cache: self, key, slot: &slot, filled: false };
            let compute = compute.take().expect("the loop ends when the computation has run");
            let computed = compute()?;
            // The size is measured before the value is stored. When measuring
            // panics, the placeholder is removed and nothing is kept.
            let bytes = size_of(&computed);
            *value = Some(computed.clone());
            placeholder.keep();
            drop(value);

            self.record_size(key, &slot, bytes);
            return Ok(computed);
        }
    }

    /// Like [`ComputeCache::get_or_try_compute`] for a computation that cannot fail.
    pub fn get_or_compute(
        &self,
        key: &K,
        size_of: impl Fn(&V) -> usize,
        compute: impl FnOnce() -> V,
    ) -> V {
        match self.get_or_try_compute::<std::convert::Infallible>(key, size_of, || Ok(compute())) {
            Ok(value) => value,
            Err(never) => match never {},
        }
    }

    /// Number of keys that hold a finished value.
    pub fn len(&self) -> usize {
        lock(&self.state).entries.values().filter(|entry| entry.ready).count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Sum of the sizes of the finished values the cache holds.
    pub fn used_bytes(&self) -> usize {
        lock(&self.state).used_bytes
    }

    /// True when the cache holds a finished value for `key`. A lookup for this
    /// does not count as a use.
    pub fn contains(&self, key: &K) -> bool {
        lock(&self.state).entries.get(key).is_some_and(|entry| entry.ready)
    }

    /// Return a finished cached value for `key` immediately without computing.
    pub fn get_ready(&self, key: &K) -> Option<V> {
        let slot = {
            let mut state = lock(&self.state);
            let tick = state.tick + 1;
            let entry = state.entries.get_mut(key)?;
            if !entry.ready {
                return None;
            }
            entry.last_used = tick;
            let slot = Arc::clone(&entry.slot);
            state.tick = tick;
            slot
        };
        let out = lock(&slot).clone();
        out
    }

    /// The slot of `key`, created empty when the key is new. The lookup counts
    /// as a use of the key.
    fn slot_for(&self, key: &K) -> Slot<V> {
        let mut state = lock(&self.state);
        state.tick += 1;
        let tick = state.tick;
        let entry = state.entries.entry(key.clone()).or_insert_with(|| Entry {
            slot: Arc::new(Mutex::new(None)),
            bytes: 0,
            ready: false,
            last_used: tick,
        });
        entry.last_used = tick;
        Arc::clone(&entry.slot)
    }

    /// True when the entry of `key` holds `slot`.
    fn holds(&self, key: &K, slot: &Slot<V>) -> bool {
        lock(&self.state).entries.get(key).is_some_and(|entry| Arc::ptr_eq(&entry.slot, slot))
    }

    /// Remove the entry of `key` when it still holds `slot`.
    fn forget(&self, key: &K, slot: &Slot<V>) {
        let mut state = lock(&self.state);
        if state.entries.get(key).is_some_and(|entry| Arc::ptr_eq(&entry.slot, slot)) {
            state.entries.remove(key);
        }
    }

    /// Count the finished value of `key` against the budget, then drop the
    /// entries used longest ago until the cache fits again.
    fn record_size(&self, key: &K, slot: &Slot<V>, bytes: usize) {
        let mut state = lock(&self.state);
        state.tick += 1;
        let tick = state.tick;
        match state.entries.get_mut(key) {
            // The entry could have been replaced since `slot_for` ran. Then it
            // belongs to another computation and its size is not ours to set.
            Some(entry) if Arc::ptr_eq(&entry.slot, slot) => {
                entry.bytes = bytes;
                entry.ready = true;
                // A value counts as used when it is finished. Other keys may
                // have been used while it was computed, and it must not leave
                // before them.
                entry.last_used = tick;
            }
            _ => return,
        }
        if bytes > state.budget_bytes {
            // The value fits nowhere, and making room for it would only empty
            // the cache.
            state.entries.remove(key);
            return;
        }
        state.used_bytes += bytes;
        while state.used_bytes > state.budget_bytes {
            let oldest = state
                .entries
                .iter()
                .filter(|(_, entry)| entry.ready)
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(key, _)| key.clone());
            let Some(oldest) = oldest else { break };
            if let Some(removed) = state.entries.remove(&oldest) {
                state.used_bytes -= removed.bytes;
            }
        }
    }
}

/// The empty entry of a key whose value is being computed. Dropping it
/// removes the entry, unless [`Placeholder::keep`] ran first.
struct Placeholder<'a, K: Hash + Eq + Clone, V: Clone> {
    cache: &'a ComputeCache<K, V>,
    key: &'a K,
    slot: &'a Slot<V>,
    filled: bool,
}

impl<K: Hash + Eq + Clone, V: Clone> Placeholder<'_, K, V> {
    /// The value is stored, so the entry stays.
    fn keep(mut self) {
        self.filled = true;
    }
}

impl<K: Hash + Eq + Clone, V: Clone> Drop for Placeholder<'_, K, V> {
    fn drop(&mut self) {
        if !self.filled {
            self.cache.forget(self.key, self.slot);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A cache of `u32` values whose size is the value itself in bytes.
    fn cache(budget: usize) -> ComputeCache<&'static str, u32> {
        ComputeCache::new(budget)
    }

    fn size(value: &u32) -> usize {
        *value as usize
    }

    #[test]
    fn a_second_lookup_returns_the_stored_value_without_computing() {
        let cache = cache(100);
        let runs = AtomicUsize::new(0);
        let compute = || {
            runs.fetch_add(1, Ordering::SeqCst);
            10
        };
        assert_eq!(cache.get_or_compute(&"a", size, compute), 10);
        assert_eq!(cache.get_or_compute(&"a", size, compute), 10);
        assert_eq!(runs.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn different_keys_compute_separately() {
        let cache = cache(100);
        assert_eq!(cache.get_or_compute(&"a", size, || 10), 10);
        assert_eq!(cache.get_or_compute(&"b", size, || 20), 20);
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.used_bytes(), 30);
    }

    #[test]
    fn the_entry_used_longest_ago_leaves_first() {
        let cache = cache(30);
        cache.get_or_compute(&"a", size, || 10);
        cache.get_or_compute(&"b", size, || 10);
        cache.get_or_compute(&"c", size, || 10);
        // Using "a" again makes "b" the oldest.
        cache.get_or_compute(&"a", size, || unreachable!("a is stored"));
        cache.get_or_compute(&"d", size, || 10);

        assert!(cache.contains(&"a"));
        assert!(!cache.contains(&"b"));
        assert!(cache.contains(&"c"));
        assert!(cache.contains(&"d"));
    }

    #[test]
    fn the_stored_bytes_never_exceed_the_budget() {
        let cache = cache(50);
        for (index, key) in ["a", "b", "c", "d", "e", "f", "g"].iter().enumerate() {
            cache.get_or_compute(key, size, || 8 + index as u32);
            assert!(cache.used_bytes() <= 50, "used {} after {key}", cache.used_bytes());
        }
        assert!(cache.len() >= 3);
    }

    #[test]
    fn a_value_larger_than_the_budget_is_returned_but_not_kept() {
        let cache = cache(20);
        cache.get_or_compute(&"small", size, || 5);
        assert_eq!(cache.get_or_compute(&"huge", size, || 500), 500);
        assert!(!cache.contains(&"huge"));
        // Making room for the oversized value must not drop the small one.
        assert!(cache.contains(&"small"));
        assert_eq!(cache.used_bytes(), 5);
    }

    #[test]
    fn an_evicted_key_is_computed_again() {
        let cache = cache(10);
        let runs = AtomicUsize::new(0);
        let compute = |value| {
            runs.fetch_add(1, Ordering::SeqCst);
            value
        };
        cache.get_or_compute(&"a", size, || compute(10));
        cache.get_or_compute(&"b", size, || compute(10));
        cache.get_or_compute(&"a", size, || compute(10));
        assert_eq!(runs.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn a_failed_computation_stores_nothing_and_is_tried_again() {
        let cache = cache(100);
        let first: Result<u32, &str> = cache.get_or_try_compute(&"a", size, || Err("disk"));
        assert_eq!(first, Err("disk"));
        assert!(!cache.contains(&"a"));
        let second: Result<u32, &str> = cache.get_or_try_compute(&"a", size, || Ok(7));
        assert_eq!(second, Ok(7));
        assert!(cache.contains(&"a"));
    }

    /// Number of entries the cache holds, finished or not.
    fn entry_count<K, V>(cache: &ComputeCache<K, V>) -> usize {
        lock(&cache.state).entries.len()
    }

    #[test]
    fn failed_computations_leave_no_entries_behind() {
        let cache: ComputeCache<u32, u32> = ComputeCache::new(100);
        for key in 0..50 {
            let failed: Result<u32, &str> = cache.get_or_try_compute(&key, size, || Err("disk"));
            assert_eq!(failed, Err("disk"));
        }
        assert_eq!(entry_count(&cache), 0);
    }

    #[test]
    fn a_panicking_computation_leaves_no_entry_behind() {
        let cache = Arc::new(cache(100));
        let failing = Arc::clone(&cache);
        let outcome = std::thread::spawn(move || failing.get_or_compute(&"a", size, || panic!("engine")))
            .join();
        assert!(outcome.is_err());
        assert_eq!(entry_count(&cache), 0);
    }

    #[test]
    fn a_value_that_took_long_to_compute_does_not_leave_before_older_values() {
        let cache = Arc::new(cache(30));
        cache.get_or_compute(&"old", size, || 10);
        let (started, wait_for_start) = std::sync::mpsc::channel();
        let (release, wait_for_release) = std::sync::mpsc::channel::<()>();
        let slow = {
            let cache = Arc::clone(&cache);
            std::thread::spawn(move || {
                cache.get_or_compute(&"slow", size, || {
                    started.send(()).expect("send");
                    wait_for_release.recv().expect("release");
                    10
                })
            })
        };
        wait_for_start.recv().expect("slow computation started");
        // Two more keys are used while "slow" is still being computed.
        cache.get_or_compute(&"old", size, || unreachable!("old is stored"));
        cache.get_or_compute(&"other", size, || 10);
        release.send(()).expect("send");
        slow.join().expect("thread");

        // The cache is full. The next value pushes out the one used longest
        // ago, which is "old" and not the value that just finished.
        cache.get_or_compute(&"new", size, || 10);
        assert!(cache.contains(&"slow"));
        assert!(!cache.contains(&"old"));
    }

    #[test]
    fn the_budget_holds_while_another_thread_reads_the_stored_values() {
        let cache = cache(10);
        cache.get_or_compute(&"a", size, || 10);
        // A reader of "a" holds its value for a moment, as a cache hit does
        // while it copies the value out.
        let slot = cache.slot_for(&"a");
        let reader = lock(&slot);
        cache.get_or_compute(&"b", size, || 10);
        drop(reader);
        assert!(cache.used_bytes() <= 10, "the cache holds {} bytes of a budget of 10", cache.used_bytes());
    }

    #[test]
    fn callers_that_waited_for_a_failed_computation_compute_the_value_once_between_them() {
        let cache = Arc::new(cache(100));
        let runs = Arc::new(AtomicUsize::new(0));
        let (started, wait_for_start) = std::sync::mpsc::channel();
        let (release, wait_for_release) = std::sync::mpsc::channel::<()>();

        let failing = {
            let cache = Arc::clone(&cache);
            std::thread::spawn(move || {
                let result: Result<u32, &str> = cache.get_or_try_compute(&"a", size, || {
                    started.send(()).expect("send");
                    wait_for_release.recv().expect("release");
                    Err("disk")
                });
                result
            })
        };
        wait_for_start.recv().expect("the failing computation started");

        let caller = || {
            let cache = Arc::clone(&cache);
            let runs = Arc::clone(&runs);
            std::thread::spawn(move || {
                cache.get_or_compute(&"a", size, || {
                    runs.fetch_add(1, Ordering::SeqCst);
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    7
                })
            })
        };
        // This caller waits for the failing computation.
        let waiting = caller();
        std::thread::sleep(std::time::Duration::from_millis(50));
        release.send(()).expect("send");
        assert_eq!(failing.join().expect("thread"), Err("disk"));
        // This caller arrives after the failure, while the first one computes.
        let late = caller();

        assert_eq!(waiting.join().expect("thread"), 7);
        assert_eq!(late.join().expect("thread"), 7);
        assert_eq!(runs.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_panic_while_measuring_a_value_keeps_nothing() {
        let cache = Arc::new(cache(10));
        let measuring = Arc::clone(&cache);
        let outcome =
            std::thread::spawn(move || measuring.get_or_compute(&"a", |_| panic!("no size"), || 100)).join();
        assert!(outcome.is_err());
        assert_eq!(entry_count(&cache), 0);
        assert_eq!(cache.used_bytes(), 0);
    }

    #[test]
    fn a_panicking_computation_leaves_the_cache_usable() {
        let cache = Arc::new(cache(100));
        let failing = Arc::clone(&cache);
        let outcome = std::thread::spawn(move || failing.get_or_compute(&"a", size, || panic!("engine")))
            .join();
        assert!(outcome.is_err());
        assert_eq!(cache.get_or_compute(&"a", size, || 3), 3);
        assert_eq!(cache.get_or_compute(&"b", size, || 4), 4);
    }

    #[test]
    fn two_threads_asking_for_one_key_compute_it_once() {
        let cache = Arc::new(cache(100));
        let runs = Arc::new(AtomicUsize::new(0));
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let cache = Arc::clone(&cache);
                let runs = Arc::clone(&runs);
                std::thread::spawn(move || {
                    cache.get_or_compute(&"a", size, || {
                        runs.fetch_add(1, Ordering::SeqCst);
                        std::thread::sleep(std::time::Duration::from_millis(30));
                        10
                    })
                })
            })
            .collect();
        for thread in threads {
            assert_eq!(thread.join().expect("thread"), 10);
        }
        assert_eq!(runs.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_slow_computation_does_not_block_other_keys() {
        let cache = Arc::new(cache(100));
        let (started, wait_for_start) = std::sync::mpsc::channel();
        let (release, wait_for_release) = std::sync::mpsc::channel::<()>();
        let slow = {
            let cache = Arc::clone(&cache);
            std::thread::spawn(move || {
                cache.get_or_compute(&"slow", size, || {
                    started.send(()).expect("send");
                    wait_for_release.recv().expect("release");
                    10
                })
            })
        };
        wait_for_start.recv().expect("slow computation started");
        // This lookup would hang if the slow computation held a cache-wide lock.
        assert_eq!(cache.get_or_compute(&"fast", size, || 5), 5);
        release.send(()).expect("send");
        assert_eq!(slow.join().expect("thread"), 10);
    }
}
