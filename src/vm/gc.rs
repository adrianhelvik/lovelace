//! Simple mark-and-sweep garbage collector for Lovelace VM.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;
use std::ops::Deref;
use std::ptr::NonNull;
use std::rc::Rc;

/// A garbage-collected pointer.
///
/// `Gc<T>` is intentionally `!Send + !Sync` because the mark bit inside
/// `GcBox` uses `Cell<bool>` (not an atomic) and the GC heap uses `RefCell`
/// — neither is safe to access from multiple threads concurrently. The
/// `PhantomData<Rc<()>>` field makes the compiler enforce this statically
/// rather than relying on a comment.
pub struct Gc<T> {
    ptr: NonNull<GcBox<T>>,
    /// Carries `!Send + !Sync` so the compiler rejects any attempt to move
    /// a `Gc` across thread boundaries.
    _not_send_sync: PhantomData<Rc<()>>,
}

struct GcBox<T> {
    marked: Cell<bool>,
    value: T,
}

impl<T> Gc<T> {
    /// Create a new garbage-collected value.
    pub fn new(value: T) -> Self {
        let boxed = Box::new(GcBox {
            marked: Cell::new(false),
            value,
        });
        Self {
            ptr: NonNull::new(Box::into_raw(boxed)).unwrap(),
            _not_send_sync: PhantomData,
        }
    }

    /// Mark this object as reachable.
    pub fn mark(&self) {
        unsafe {
            self.ptr.as_ref().marked.set(true);
        }
    }

    /// Check if this object is marked.
    pub fn is_marked(&self) -> bool {
        unsafe { self.ptr.as_ref().marked.get() }
    }

    /// Unmark this object.
    pub fn unmark(&self) {
        unsafe {
            self.ptr.as_ref().marked.set(false);
        }
    }

    /// Get the raw pointer (for tracking).
    pub fn as_ptr(&self) -> *const T {
        unsafe { &self.ptr.as_ref().value as *const T }
    }
}

// A `Gc<T>` is a pointer, so it copies for any `T`. `#[derive]` would ask
// for `T: Clone` and `T: Copy`.
impl<T> Clone for Gc<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Gc<T> {}

impl<T> Deref for Gc<T> {
    type Target = T;

    fn deref(&self) -> &T {
        unsafe { &self.ptr.as_ref().value }
    }
}

impl<T: fmt::Debug> fmt::Debug for Gc<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&**self, f)
    }
}

impl<T: PartialEq> PartialEq for Gc<T> {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl<T: Eq> Eq for Gc<T> {}

impl<T: Hash> Hash for Gc<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (**self).hash(state);
    }
}

/// The garbage collector heap.
pub struct GcHeap {
    /// All allocated objects.
    objects: RefCell<Vec<ErasedGcPtr>>,
    /// Number of allocations before next GC.
    threshold: Cell<usize>,
    /// Current allocation count.
    allocations: Cell<usize>,
}

/// Type-erased GC pointer for storage in the heap's object list.
///
/// Stores function pointers for the operations that need knowledge of the
/// concrete type `T` — unmark, is_marked, and drop — so the heap can manage
/// heterogeneous allocations without generics.
struct ErasedGcPtr {
    ptr: *mut (),
    unmark_fn: fn(*mut ()),
    is_marked_fn: fn(*const ()) -> bool,
    drop_fn: fn(*mut ()),
}

impl ErasedGcPtr {
    fn new<T>(gc: Gc<T>) -> Self {
        Self {
            ptr: gc.ptr.as_ptr() as *mut (),
            unmark_fn: |ptr| unsafe {
                let gc_box = ptr as *const GcBox<T>;
                (*gc_box).marked.set(false);
            },
            is_marked_fn: |ptr| unsafe {
                let gc_box = ptr as *const GcBox<T>;
                (*gc_box).marked.get()
            },
            drop_fn: |ptr| unsafe {
                let _ = Box::from_raw(ptr as *mut GcBox<T>);
            },
        }
    }

    fn unmark(&self) {
        (self.unmark_fn)(self.ptr);
    }

    fn is_marked(&self) -> bool {
        (self.is_marked_fn)(self.ptr as *const ())
    }

    fn drop_value(&self) {
        (self.drop_fn)(self.ptr);
    }
}

impl GcHeap {
    /// Initial GC threshold.
    const INITIAL_THRESHOLD: usize = 1024;

    /// Growth factor for threshold after GC.
    const GROWTH_FACTOR: usize = 2;

    pub fn new() -> Self {
        Self {
            objects: RefCell::new(Vec::new()),
            threshold: Cell::new(Self::INITIAL_THRESHOLD),
            allocations: Cell::new(0),
        }
    }

    /// Allocate a new GC'd value.
    pub fn alloc<T>(&self, value: T) -> Gc<T> {
        let gc = Gc::new(value);
        self.objects.borrow_mut().push(ErasedGcPtr::new(gc));
        self.allocations.set(self.allocations.get() + 1);
        gc
    }

    /// Check if GC should run.
    pub fn should_gc(&self) -> bool {
        self.allocations.get() >= self.threshold.get()
    }

    /// Override the allocation threshold that triggers a collection.
    ///
    /// Set to `1` to collect after (almost) every allocation — useful in tests
    /// to surface GC soundness bugs deterministically.
    pub fn set_threshold(&self, threshold: usize) {
        self.threshold.set(threshold.max(1));
    }

    /// Run the sweep phase of garbage collection.
    ///
    /// **Callers are responsible for the mark phase**: before calling this
    /// method, trace every live `Gc<T>` root by calling `gc.mark()` on it
    /// (and recursively marking anything it points to). This method only
    /// sweeps — it frees every unmarked object, unmarks every marked object,
    /// and adjusts the GC threshold.
    ///
    /// Splitting marking from sweeping lets the VM control exactly which
    /// roots are live (see `Vm::collect_garbage`) without this method needing
    /// to know about `Value`, `Closure`, or any other VM type.
    pub fn collect(&self) {
        // Sweep phase
        let mut objects = self.objects.borrow_mut();
        let mut live = Vec::with_capacity(objects.len());

        for obj in objects.drain(..) {
            if obj.is_marked() {
                obj.unmark();
                live.push(obj);
            } else {
                obj.drop_value();
            }
        }

        let live_count = live.len();
        *objects = live;

        // Adjust threshold
        self.threshold.set(live_count * Self::GROWTH_FACTOR);
        self.allocations.set(0);
    }

    /// Get allocation count.
    pub fn allocation_count(&self) -> usize {
        self.objects.borrow().len()
    }
}

impl Default for GcHeap {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for GcHeap {
    fn drop(&mut self) {
        for obj in self.objects.borrow().iter() {
            obj.drop_value();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_gc_basic() {
        let gc = Gc::new(42);
        assert_eq!(*gc, 42);
    }

    #[test]
    fn test_gc_clone() {
        let gc1 = Gc::new(42);
        let gc2 = gc1;
        assert_eq!(*gc1, *gc2);
    }

    #[test]
    fn test_gc_mark() {
        let gc = Gc::new(42);
        assert!(!gc.is_marked());
        gc.mark();
        assert!(gc.is_marked());
        gc.unmark();
        assert!(!gc.is_marked());
    }

    #[test]
    fn test_gc_heap_alloc() {
        let heap = GcHeap::new();
        let gc = heap.alloc(42);
        assert_eq!(*gc, 42);
        assert_eq!(heap.allocation_count(), 1);
    }

    #[test]
    fn test_gc_heap_collect() {
        let heap = GcHeap::new();
        let gc1 = heap.alloc(1);
        let _gc2 = heap.alloc(2);

        // Mark gc1 as reachable (caller's responsibility), then sweep.
        // gc2 was not marked, so it will be freed.
        gc1.mark();
        heap.collect();

        // gc1 should survive, gc2 should be collected
        assert_eq!(*gc1, 1);
    }
}
