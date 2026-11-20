//! The hand-back of memory the audio thread stops using.
//!
//! The audio thread never frees memory. A processor that a replacement takes
//! out of the graph, and a note expression that a voice stops using, go into
//! a [`RetireQueue`]: a ring of fixed size, made before the first block, that
//! the audio thread writes and another thread empties. Emptying it with
//! [`RetireQueue::collect`] frees the memory on the thread that calls it.

use std::cell::UnsafeCell;
use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use super::graph::Processor;
use super::scheduler::NoteExpression;

/// How many items the queue holds before [`RetireQueue::collect`] must run.
pub const RETIRE_CAPACITY: usize = 4096;

/// Something the audio thread stopped using.
pub enum Retired {
    /// A processor and its output buffer, taken out of the graph.
    Processor(Box<dyn Processor>, Vec<f32>),
    /// A note expression a voice replaced. Its points are shared memory.
    Expression(NoteExpression),
}

struct Ring {
    slots: Box<[UnsafeCell<MaybeUninit<Retired>>]>,
    /// The next slot the collector reads. Only the collector writes it.
    head: AtomicUsize,
    /// The next slot the audio thread writes. Only the audio thread writes it.
    tail: AtomicUsize,
    /// Whether a collector is reading. A second collector waits its turn by
    /// returning at once.
    collecting: AtomicBool,
    /// Items that found the ring full. They are kept forever instead of
    /// being freed on the audio thread.
    lost: AtomicUsize,
}

// SAFETY: a slot is written only by the producer between reading `head` and
// publishing `tail`, and read only by the one collector between reading
// `tail` and publishing `head`, so no slot is touched by two threads at once.
// `Retired` is `Send`.
unsafe impl Sync for Ring {}
unsafe impl Send for Ring {}

impl Drop for Ring {
    fn drop(&mut self) {
        let head = *self.head.get_mut();
        let tail = *self.tail.get_mut();
        let capacity = self.slots.len();
        let mut at = head;
        while at != tail {
            // SAFETY: the slots from head to tail hold written items.
            unsafe { (*self.slots[at % capacity].get()).assume_init_drop() };
            at = at.wrapping_add(1);
        }
    }
}

/// A handle on one engine's hand-back ring. Clones share the ring. The
/// audio thread retires items into it, and any other thread calls
/// [`RetireQueue::collect`] to free them.
#[derive(Clone)]
pub struct RetireQueue {
    ring: Arc<Ring>,
}

impl Default for RetireQueue {
    fn default() -> Self {
        Self::new(RETIRE_CAPACITY)
    }
}

impl RetireQueue {
    /// A ring with room for `capacity` items.
    pub fn new(capacity: usize) -> Self {
        let slots = (0..capacity.max(1)).map(|_| UnsafeCell::new(MaybeUninit::uninit())).collect();
        Self {
            ring: Arc::new(Ring {
                slots,
                head: AtomicUsize::new(0),
                tail: AtomicUsize::new(0),
                collecting: AtomicBool::new(false),
                lost: AtomicUsize::new(0),
            }),
        }
    }

    /// Hand `item` back. It never frees memory, so the audio thread may call
    /// it. When the ring is full the item is kept forever and counted in
    /// [`RetireQueue::lost`].
    pub fn retire(&self, item: Retired) {
        let ring = &*self.ring;
        let tail = ring.tail.load(Ordering::Relaxed);
        let head = ring.head.load(Ordering::Acquire);
        if tail.wrapping_sub(head) >= ring.slots.len() {
            std::mem::forget(item);
            ring.lost.fetch_add(1, Ordering::Relaxed);
            return;
        }
        // SAFETY: the slot at `tail` is outside head..tail, so the collector
        // does not read it until `tail` is published below.
        unsafe { (*ring.slots[tail % ring.slots.len()].get()).write(item) };
        ring.tail.store(tail.wrapping_add(1), Ordering::Release);
    }

    /// Hand back an expression a voice stopped using. An expression without
    /// ranges owns no memory and is dropped at once.
    pub fn retire_expression(&self, expression: NoteExpression) {
        if expression.holds_memory() {
            self.retire(Retired::Expression(expression));
        }
    }

    /// Free every item handed back so far, and return how many there were.
    /// Call it from a thread other than the audio thread, or between blocks
    /// of an offline render.
    pub fn collect(&self) -> usize {
        let ring = &*self.ring;
        if ring.collecting.swap(true, Ordering::Acquire) {
            return 0;
        }
        let mut freed = 0;
        let mut head = ring.head.load(Ordering::Relaxed);
        let tail = ring.tail.load(Ordering::Acquire);
        while head != tail {
            // SAFETY: the slots from head to tail hold items the producer
            // published, and only this collector reads them.
            let item = unsafe { (*ring.slots[head % ring.slots.len()].get()).assume_init_read() };
            head = head.wrapping_add(1);
            ring.head.store(head, Ordering::Release);
            drop(item);
            freed += 1;
        }
        ring.collecting.store(false, Ordering::Release);
        freed
    }

    /// How many items wait for [`RetireQueue::collect`].
    pub fn pending(&self) -> usize {
        let ring = &*self.ring;
        ring.tail.load(Ordering::Acquire).wrapping_sub(ring.head.load(Ordering::Acquire))
    }

    /// How many items found the ring full and were kept forever.
    pub fn lost(&self) -> usize {
        self.ring.lost.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::graph::PassThrough;

    #[test]
    fn collect_frees_what_was_retired_and_a_full_ring_keeps_the_rest() {
        let queue = RetireQueue::new(2);
        for _ in 0..3 {
            queue.retire(Retired::Processor(Box::new(PassThrough), vec![0.0; 4]));
        }
        assert_eq!(queue.pending(), 2);
        assert_eq!(queue.lost(), 1);
        assert_eq!(queue.collect(), 2);
        assert_eq!(queue.pending(), 0);
    }
}
