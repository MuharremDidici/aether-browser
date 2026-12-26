use aether_pilot::{PilotPosture, PilotSlot};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct ThreadLocalCountingAllocator;

thread_local! {
    static TRACK_ALLOCS: Cell<bool> = const { Cell::new(false) };
    static ALLOC_BYTES: Cell<usize> = const { Cell::new(0) };
    static ALLOC_COUNT: Cell<usize> = const { Cell::new(0) };
}

// SAFETY: Delegates all allocation and deallocation directly to `std::alloc::System` with
// identical layout/pointer invariants while updating only thread-local `Cell` counters.
unsafe impl GlobalAlloc for ThreadLocalCountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        TRACK_ALLOCS.with(|tracking| {
            if tracking.get() {
                ALLOC_BYTES.with(|b| b.set(b.get().saturating_add(layout.size())));
                ALLOC_COUNT.with(|c| c.set(c.get().saturating_add(1)));
            }
        });
        // SAFETY: Forwards the caller's valid `layout` contract unchanged to `System::alloc`.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: Forwards the caller's matching `(ptr, layout)` from `alloc` unchanged to `System::dealloc`.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: ThreadLocalCountingAllocator = ThreadLocalCountingAllocator;

#[test]
fn pure_posture_performs_zero_heap_allocations_and_spawns_zero_threads() {
    ALLOC_BYTES.with(|b| b.set(0));
    ALLOC_COUNT.with(|c| c.set(0));
    TRACK_ALLOCS.with(|t| t.set(true));

    let mut slot = PilotSlot::new(PilotPosture::Pure);
    let dormant = slot.is_dormant();
    let posture = slot.posture();
    let threads = slot.active_thread_count();
    let procs = slot.active_subprocess_count();
    slot.transition(PilotPosture::Pure);

    TRACK_ALLOCS.with(|t| t.set(false));

    let bytes = ALLOC_BYTES.with(|b| b.get());
    let count = ALLOC_COUNT.with(|c| c.get());
    assert!(dormant);
    assert_eq!(posture, PilotPosture::Pure);
    assert_eq!(threads, 0);
    assert_eq!(procs, 0);
    assert_eq!(bytes, 0, "Pure posture must perform 0 heap allocations");
    assert_eq!(count, 0, "Pure posture must perform 0 alloc calls");
}
