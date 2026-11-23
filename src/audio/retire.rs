//! The hand-back of memory the audio thread stops using.
//!
//! The audio thread never frees memory. What it stops using goes into a
//! ring through the ring's one [`Retirer`], and a [`RetireCollector`] frees
//! it on another thread. The two halves come from [`retire_channel`]:
//!
//! - The [`Retirer`] cannot be cloned and needs `&mut self` to hand an item
//!   back, so only one thread at a time can write to the ring. The engine
//!   owns it. Before an item can come back, the engine reserves room for it
//!   with [`Retirer::reserve`], off the audio thread, so the ring never fills.
//! - A [`RetireCollector`] can be cloned and sent to any thread. Collectors
//!   take turns: a second collector waits for the first to finish.
//!
//! Whatever is still in the ring is freed when the last half is dropped.

use std::cell::UnsafeCell;
use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use super::graph::Processor;
use super::scheduler::NoteExpression;

/// How many items a new ring holds before [`Retirer::reserve`] grows it.
pub const RETIRE_CAPACITY: usize = 1024;

/// Something the audio thread stopped using.
pub enum Retired {
    /// A processor and its output buffer, taken out of the graph.
    Processor(Box<dyn Processor>, Vec<f32>),
    /// A note expression a voice replaced. Its points are shared memory.
    Expression(NoteExpression),
    /// An audio clip that was taken off the timeline.
    Clip(super::RetiredClip),
}

type Slots = Box<[UnsafeCell<MaybeUninit<Retired>>]>;

struct Ring {
    /// The slots. Only [`Retirer::reserve`] replaces them, while it holds
    /// `collector` and no item is being written, because the retirer is
    /// borrowed mutably.
    slots: UnsafeCell<Slots>,
    /// The next slot a collector reads. Only a collector holding `collector`
    /// writes it.
    head: AtomicUsize,
    /// The next slot the retirer writes. Only the retirer writes it.
    tail: AtomicUsize,
    /// Held by a collector while it reads, and by the retirer while it
    /// grows the ring.
    collector: Mutex<()>,
    /// Items that found the ring full because no room was reserved for them.
    /// They are kept until the ring is dropped.
    lost: AtomicUsize,
    /// Those items, by their place in `overflow`, freed when the ring drops.
    overflow: UnsafeCell<Vec<Retired>>,
}

// SAFETY: a slot is written only by the one retirer (which `&mut self`
// keeps to one thread) between reading `head` and publishing `tail`, and read
// only by a collector holding `collector` between reading `tail` and
// publishing `head`. The slot array is replaced only under `collector` by the
// retirer itself. `overflow` is touched only by the retirer and by `Drop`.
// `Retired` is `Send`.
unsafe impl Sync for Ring {}
unsafe impl Send for Ring {}

impl Ring {
    fn capacity(&self) -> usize {
        // SAFETY: the slot array is only replaced by the retirer under
        // `collector`; every caller is the retirer or holds `collector`.
        unsafe { (&*self.slots.get()).len() }
    }
}

impl Drop for Ring {
    fn drop(&mut self) {
        let head = *self.head.get_mut();
        let tail = *self.tail.get_mut();
        let slots = self.slots.get_mut();
        let capacity = slots.len();
        let mut at = head;
        while at != tail {
            // SAFETY: the slots from head to tail hold written items.
            unsafe { (*slots[at % capacity].get()).assume_init_drop() };
            at = at.wrapping_add(1);
        }
    }
}

/// Make a ring with room for `capacity` items, and its two halves.
pub fn retire_channel(capacity: usize) -> (Retirer, RetireCollector) {
    let slots: Slots = (0..capacity.max(1)).map(|_| UnsafeCell::new(MaybeUninit::uninit())).collect();
    let ring = Arc::new(Ring {
        slots: UnsafeCell::new(slots),
        head: AtomicUsize::new(0),
        tail: AtomicUsize::new(0),
        collector: Mutex::new(()),
        lost: AtomicUsize::new(0),
        overflow: UnsafeCell::new(Vec::new()),
    });
    (Retirer { ring: Arc::clone(&ring), promised: 0 }, RetireCollector { ring })
}

/// The one writer of a hand-back ring. It cannot be cloned.
pub struct Retirer {
    ring: Arc<Ring>,
    /// Items reserved with [`Retirer::reserve`] and not handed back yet.
    promised: usize,
}

impl Retirer {
    /// Hand `item` back. It never allocates or frees, so the audio thread
    /// may call it.
    pub fn retire(&mut self, item: Retired) {
        self.promised = self.promised.saturating_sub(1);
        let ring = &*self.ring;
        let tail = ring.tail.load(Ordering::Relaxed);
        let head = ring.head.load(Ordering::Acquire);
        let capacity = ring.capacity();
        if tail.wrapping_sub(head) >= capacity {
            // No room was reserved for this item. Keep it, without freeing,
            // until the ring is dropped. Pushing within the overflow's
            // capacity does not allocate. Past it, the item is kept forever.
            // SAFETY: only the retirer touches `overflow` while the ring lives.
            let overflow = unsafe { &mut *ring.overflow.get() };
            if overflow.len() < overflow.capacity() {
                overflow.push(item);
            } else {
                std::mem::forget(item);
            }
            ring.lost.fetch_add(1, Ordering::Relaxed);
            return;
        }
        // SAFETY: the slot at `tail` is outside head..tail, so no collector
        // reads it until `tail` is published below.
        let slots = unsafe { &*ring.slots.get() };
        unsafe { (*slots[tail % capacity].get()).write(item) };
        ring.tail.store(tail.wrapping_add(1), Ordering::Release);
    }

    /// Hand back an expression a voice stopped using. An expression without
    /// ranges owns no memory and is dropped at once.
    pub fn retire_expression(&mut self, expression: NoteExpression) {
        if expression.holds_memory() {
            self.retire(Retired::Expression(expression));
        }
    }

    /// Make room for `items` more items to come back, growing the ring when
    /// the items waiting plus the ones promised would not fit. It allocates,
    /// so call it off the audio thread, such as when scheduling.
    pub fn reserve(&mut self, items: usize) {
        self.promised += items;
        let ring = &*self.ring;
        let waiting = ring.tail.load(Ordering::Acquire).wrapping_sub(ring.head.load(Ordering::Acquire));
        let needed = waiting + self.promised;
        if needed <= ring.capacity() {
            return;
        }
        let _turn = ring.collector.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        // SAFETY: the retirer is borrowed mutably, so nothing writes a slot,
        // and `collector` is held, so nothing reads one.
        let slots = unsafe { &mut *ring.slots.get() };
        let capacity = slots.len();
        let head = ring.head.load(Ordering::Relaxed);
        let tail = ring.tail.load(Ordering::Relaxed);
        let waiting = tail.wrapping_sub(head);
        let grown = needed.max(2 * capacity);
        let mut fresh: Slots = (0..grown).map(|_| UnsafeCell::new(MaybeUninit::uninit())).collect();
        for i in 0..waiting {
            let from = head.wrapping_add(i) % capacity;
            // SAFETY: the slots from head to tail hold written items. Each is
            // moved once into the new array.
            let item = unsafe { (*slots[from].get()).assume_init_read() };
            fresh[i] = UnsafeCell::new(MaybeUninit::new(item));
        }
        *slots = fresh;
        ring.head.store(0, Ordering::Release);
        ring.tail.store(waiting, Ordering::Release);
    }

    /// Make room in the overflow store for `items` items that may find the
    /// ring full, so even they are freed when the ring is dropped. Call it
    /// off the audio thread.
    pub fn reserve_overflow(&mut self, items: usize) {
        // SAFETY: only the retirer touches `overflow` while the ring lives.
        let overflow = unsafe { &mut *self.ring.overflow.get() };
        overflow.reserve(items);
    }

    /// Count `items` that were kept forever before they reached the ring,
    /// so [`RetireCollector::lost`] reports them.
    pub fn count_lost(&mut self, items: usize) {
        if items > 0 {
            self.ring.lost.fetch_add(items, Ordering::Relaxed);
        }
    }

    /// A collector for this ring, to send to another thread.
    pub fn collector(&self) -> RetireCollector {
        RetireCollector { ring: Arc::clone(&self.ring) }
    }

    /// How many items the ring holds before it must grow or be collected.
    pub fn capacity(&self) -> usize {
        self.ring.capacity()
    }
}

/// A reader of a hand-back ring that frees what it reads. Clones share the
/// ring, and any thread may hold one.
#[derive(Clone)]
pub struct RetireCollector {
    ring: Arc<Ring>,
}

impl RetireCollector {
    /// Free every item handed back so far, and return how many there were.
    /// It may wait for another collector, so call it from a thread other
    /// than the audio thread, or between blocks of an offline render.
    pub fn collect(&self) -> usize {
        let ring = &*self.ring;
        let _turn = ring.collector.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let capacity = ring.capacity();
        let mut freed = 0;
        let mut head = ring.head.load(Ordering::Relaxed);
        let tail = ring.tail.load(Ordering::Acquire);
        while head != tail {
            // SAFETY: the slots from head to tail hold items the retirer
            // published, and `collector` makes this the only reader.
            let slots = unsafe { &*ring.slots.get() };
            let item = unsafe { (*slots[head % capacity].get()).assume_init_read() };
            head = head.wrapping_add(1);
            ring.head.store(head, Ordering::Release);
            drop(item);
            freed += 1;
        }
        freed
    }

    /// How many items wait to be collected.
    pub fn pending(&self) -> usize {
        let ring = &*self.ring;
        ring.tail.load(Ordering::Acquire).wrapping_sub(ring.head.load(Ordering::Acquire))
    }

    /// How many items found no room: in the ring, because none was reserved
    /// for them, or before it, in a voice's set-aside buffer. Those that the
    /// ring's spare store holds are freed when the ring is dropped. The rest
    /// are kept forever.
    pub fn lost(&self) -> usize {
        self.ring.lost.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::graph::PassThrough;

    fn item() -> Retired {
        Retired::Processor(Box::new(PassThrough), vec![0.0; 4])
    }

    #[test]
    fn reserving_grows_the_ring_and_keeps_what_is_waiting() {
        let (mut retirer, collector) = retire_channel(2);
        retirer.retire(item());
        retirer.reserve(5);
        assert!(retirer.capacity() >= 6);
        for _ in 0..5 {
            retirer.retire(item());
        }
        assert_eq!(collector.lost(), 0);
        assert_eq!(collector.collect(), 6);
    }

    #[test]
    fn a_collector_on_another_thread_frees_everything_the_retirer_hands_back() {
        let (mut retirer, collector) = retire_channel(64);
        let marker = std::sync::Arc::new(());
        let total = 20_000;
        let reader = {
            let collector = collector.clone();
            let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let flag = std::sync::Arc::clone(&done);
            let handle = std::thread::spawn(move || {
                let mut freed = 0;
                while !flag.load(Ordering::Acquire) || collector.pending() > 0 {
                    freed += collector.collect();
                }
                freed
            });
            (handle, done)
        };
        let points: std::sync::Arc<[super::super::scheduler::NoteExpressionPoint]> =
            std::sync::Arc::from(Vec::new());
        let mut sent = 0;
        while sent < total {
            // The ring holds 64 items. Wait for the reader when it is full,
            // the way an engine reserves before it hands back.
            if collector.pending() < 64 {
                let expression = NoteExpression {
                    bend: Some(super::super::scheduler::NoteExpressionRange {
                        points: std::sync::Arc::clone(&points),
                        ..Default::default()
                    }),
                    ..Default::default()
                };
                retirer.retire(Retired::Expression(expression));
                sent += 1;
            }
        }
        let _ = &marker;
        reader.1.store(true, Ordering::Release);
        let freed = reader.0.join().unwrap();
        assert_eq!(freed, total, "the reader must free every item");
        assert_eq!(collector.lost(), 0);
        assert_eq!(std::sync::Arc::strong_count(&points), 1, "no expression may be left alive");
    }

    #[test]
    fn dropping_both_halves_frees_what_was_never_collected() {
        let points: std::sync::Arc<[super::super::scheduler::NoteExpressionPoint]> =
            std::sync::Arc::from(Vec::new());
        let (mut retirer, collector) = retire_channel(1);
        retirer.reserve_overflow(4);
        for _ in 0..3 {
            let expression = NoteExpression {
                bend: Some(super::super::scheduler::NoteExpressionRange {
                    points: std::sync::Arc::clone(&points),
                    ..Default::default()
                }),
                ..Default::default()
            };
            retirer.retire(Retired::Expression(expression));
        }
        assert_eq!(std::sync::Arc::strong_count(&points), 4);
        drop(retirer);
        drop(collector);
        assert_eq!(std::sync::Arc::strong_count(&points), 1, "dropping the ring must free every item");
    }
}
