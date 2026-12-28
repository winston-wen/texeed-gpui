//! Included only in the temporary binaries created by measure-workspace.ps1.
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::time::Instant;

thread_local! {
    static BYTES: Cell<u64> = const { Cell::new(0) };
}
struct Probe;

#[global_allocator]
static ALLOCATOR: Probe = Probe;

// Forward all operations unchanged, counting requested bytes on the calling thread.
// The counter is a constant-initialized TLS integer and performs no heap allocation.
unsafe impl GlobalAlloc for Probe {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        BYTES.with(|n| n.set(n.get().wrapping_add(layout.size() as u64)));
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        BYTES.with(|n| n.set(n.get().wrapping_add(layout.size() as u64)));
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        BYTES.with(|n| n.set(n.get().wrapping_add(size as u64)));
        unsafe { System.realloc(ptr, layout, size) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

pub fn start(window: &gpui::Window, opening: bool) {
    let start = Instant::now();
    let before = BYTES.with(Cell::get);
    window.on_next_frame(move |window, _| {
        let first = start.elapsed().as_micros();
        window.on_next_frame(move |_, _| {
            let elapsed = start.elapsed().as_micros();
            let bytes = BYTES.with(Cell::get).wrapping_sub(before);
            println!("{opening},{first},{elapsed},{bytes}");
        })
    })
}

// Form input also schedules a delayed database write. Report the end of
// that work separately so it cannot disappear behind a fast first paint.
thread_local! {
    static EDIT: Cell<Option<(Instant,u64,bool)>> = const { Cell::new(None) };
}
pub fn begin_edit(window: &gpui::Window, checked: bool) {
    EDIT.with(|s| s.set(Some((Instant::now(), BYTES.with(Cell::get), checked))));
    start(window, checked);
}
pub fn saved() {
    if let Some((start, bytes, checked)) = EDIT.with(Cell::take) {
        let elapsed = start.elapsed().as_micros();
        let total = BYTES.with(Cell::get).wrapping_sub(bytes);
        println!("saved,{checked},{elapsed},{total}");
    }
}
