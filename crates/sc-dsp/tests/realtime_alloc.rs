//! Verifies the real-time contract: `Analyzer::process` performs no heap
//! allocation in steady state (allocations could block in the audio path).
use sc_dsp::{Analyzer, AnalyzerConfig};
use sc_testgen::{Style, render, scenarios};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

struct Counting;
static ARMED: AtomicBool = AtomicBool::new(false);
static COUNT: AtomicUsize = AtomicUsize::new(0);
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if ARMED.load(Ordering::Relaxed) {
            COUNT.fetch_add(1, Ordering::Relaxed);
        }
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        if ARMED.load(Ordering::Relaxed) {
            COUNT.fetch_add(1, Ordering::Relaxed);
        }
        unsafe { System.realloc(p, l, n) }
    }
}
#[global_allocator]
static A: Counting = Counting;

#[test]
fn process_does_not_allocate() {
    let t = render(&scenarios::break_and_drop(126.0));
    let mut a = Analyzer::new(t.sample_rate, AnalyzerConfig::default());
    let mut ev = Vec::with_capacity(1024);
    // warm-up (first lock etc.)
    let (warm, rest) = t.samples.split_at(t.sample_rate as usize * 12);
    for b in warm.chunks(512) {
        ev.clear();
        a.process(b, &mut ev);
    }
    ARMED.store(true, Ordering::SeqCst);
    for b in rest.chunks(512) {
        ev.clear();
        a.process(b, &mut ev);
    }
    ARMED.store(false, Ordering::SeqCst);
    assert_eq!(
        COUNT.load(Ordering::SeqCst),
        0,
        "allocations in the real-time path"
    );
}
