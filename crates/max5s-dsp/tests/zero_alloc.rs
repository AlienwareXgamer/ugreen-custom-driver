use max5s_dsp::peq::PeqEngine;
use max5s_dsp::svf::{BandParams, FilterKind};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

struct CountingAlloc;

static ALLOC_CALLS: AtomicUsize = AtomicUsize::new(0);
static COUNTING_ENABLED: AtomicUsize = AtomicUsize::new(0);

// SAFETY: Delegates directly to `System` while counting allocation calls when enabled.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if COUNTING_ENABLED.load(Ordering::Relaxed) != 0 {
            ALLOC_CALLS.fetch_add(1, Ordering::Relaxed);
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if COUNTING_ENABLED.load(Ordering::Relaxed) != 0 {
            ALLOC_CALLS.fetch_add(1, Ordering::Relaxed);
        }
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

#[test]
fn peq_process_performs_zero_heap_allocations() {
    let mut peq = PeqEngine::new(96_000.0);
    let mut bands = [BandParams::default(); 16];
    bands[0] = BandParams {
        enabled: true,
        kind: FilterKind::LowShelf,
        freq_hz: 85.0,
        gain_db: 4.5,
        q: 0.707,
    };
    bands[1] = BandParams {
        enabled: true,
        kind: FilterKind::Peak,
        freq_hz: 1_000.0,
        gain_db: -2.5,
        q: 1.41,
    };
    peq.set_bands(&bands, None);
    peq.set_acoustic_drive_db(3.0);

    let mut left = [0.25_f32; 480];
    let mut right = [-0.25_f32; 480];

    ALLOC_CALLS.store(0, Ordering::SeqCst);
    COUNTING_ENABLED.store(1, Ordering::SeqCst);

    for _ in 0..1_000 {
        let m = peq.process_stereo_f32_with_metrics(&mut left, &mut right);
        assert!(m.peak_l.is_finite() && m.peak_l <= 0.99);
        assert!(m.peak_r.is_finite() && m.peak_r <= 0.99);
    }

    COUNTING_ENABLED.store(0, Ordering::SeqCst);
    let allocs = ALLOC_CALLS.load(Ordering::SeqCst);
    assert_eq!(allocs, 0, "real-time DSP path allocated {allocs} times");
}
