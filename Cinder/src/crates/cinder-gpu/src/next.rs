//! Local measurement only. One sample per successful AMD dispatch and one
//! compact log per meter window. No scheduling or cache policy reads these.
pub(crate) mod bounds;

use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

/// Per-dispatch CPU counters for the visual runner or an explicit tree trace.
pub(crate) fn visual() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("NEXT_CAPTURE").as_deref() == Ok("visual")
        || cinder_core::switch::asked("CINDER_TREE_TRACE") == Some(true))
}

pub(crate) fn capture() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        visual()
            || std::env::var("NEXT_CAPTURE").as_deref() == Ok("1")
    })
}

// CPU recording events between FSR calls, not GPU instance counts. These
// shaders are identified by the same container hashes as stripped_gone.rs.
#[derive(Default)]
pub(crate) struct Visual {
    tree: [AtomicU64; 2],
    dropped: [AtomicU64; 2],
    pub(crate) partial_mip: AtomicU64,
    pub(crate) no_source: AtomicU64,
    pub(crate) stale_linger: AtomicU64,
    pub(crate) query_fallback: AtomicU64,
}

pub(crate) static VISUAL: std::sync::LazyLock<Visual> = std::sync::LazyLock::new(Visual::default);

impl Visual {
    pub(crate) fn cull(&self, hash: &str, dropped: bool) {
        let i = match hash {
            "55679a0547649d0b" => 0,
            "89d08e561897d4e5" => 1,
            _ => return,
        };
        let counts = if dropped { &self.dropped } else { &self.tree };
        counts[i].fetch_add(1, Relaxed);
    }

    pub(crate) fn take(&self) -> [u64; 8] {
        [&self.tree[0], &self.tree[1], &self.dropped[0], &self.dropped[1],
         &self.partial_mip, &self.no_source, &self.stale_linger, &self.query_fallback]
            .map(|n| n.swap(0, Relaxed))
    }
}

#[derive(Default)]
struct Sizes {
    // An unexpected size stream must not grow without bound.
    bins: Vec<([u32; 2], u64)>,
    extra: u64,
    resets: u64,
    missing_masks: [u64; 2],
}

impl Sizes {
    fn add(&mut self, size: [u32; 2], reset: bool, absent: [bool; 2]) {
        if let Some((_, n)) = self.bins.iter_mut().find(|p| p.0 == size) {
            *n += 1;
        } else if self.bins.len() < 32 {
            self.bins.push((size, 1));
        } else {
            self.extra += 1;
        }
        self.resets += u64::from(reset);
        for (n, missing) in self.missing_masks.iter_mut().zip(absent) {
            *n += u64::from(missing);
        }
    }
}

static SIZES: Mutex<Sizes> = Mutex::new(Sizes {
    bins: Vec::new(), extra: 0, resets: 0, missing_masks: [0; 2],
});

/// Number successful records under the same lock as the meter snapshot.
/// An extra dispatch after the last complete window cannot hide a lost row.
pub(crate) fn dispatched(size: [u32; 2], reset: bool, absent: [bool; 2]) -> u64 {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    if !capture() { return 0; }
    let mut sizes = SIZES.lock().unwrap_or_else(|e| e.into_inner());
    sizes.add(size, reset, absent);
    if visual() { SEQ.fetch_add(1, Relaxed) + 1 } else { 0 }
}

pub(crate) fn window(times: &[u32], end: Instant) {
    if !capture() { return; }
    let sizes = std::mem::take(&mut *SIZES.lock().unwrap_or_else(|e| e.into_inner()));
    let bins = sizes.bins.iter().map(|([w,h],n)| format!("{w}x{h}:{n}")).collect::<Vec<_>>().join(",");
    let age = end.elapsed().as_micros();
    let us = crate::host::now_us().saturating_sub(age as u64);
    let [reactive, transparency] = sizes.missing_masks;
    // These are presentation intervals, not display or simulation timestamps.
    tracing::info!(
        "next sample: pid={} end_us={us} count={} sizes=[{bins}] overflow={} resets={} no_reactive={reactive} no_transparency={transparency} intervals_us={times:?}",
        std::process::id(), times.len(), sizes.extra, sizes.resets
    );
}

// Totals from all callers, including non-submit threads. These overlap the
// CPU5 stages. Swap only in UPLOAD, never from the diagnostic report path.
#[derive(Default)]
pub(crate) struct Cost {
    // Never wait under the caller's lock, and never split a peak and
    // its denominator between reports. Contention is explicit data loss.
    sample: Mutex<[u64; 4]>,
    lost: AtomicU64,
}

impl Cost {
    const fn new() -> Self {
        Self { sample: Mutex::new([0;4]), lost: AtomicU64::new(0) }
    }

    pub(crate) fn finish(&self, start: Option<Instant>, bytes: u64) {
        if let Some(t) = start {
            self.add(t.elapsed().as_nanos() as u64, bytes);
        }
    }

    fn add(&self, ns: u64, bytes: u64) {
        if let Ok(mut s) = self.sample.try_lock() {
            s[0] += 1;
            s[1] += ns;
            s[2] = s[2].max(ns);
            s[3] += bytes;
        } else {
            self.lost.fetch_add(1, Relaxed);
        }
    }

    fn take(&self) -> [u64; 4] {
        std::mem::take(&mut *self.sample.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

pub(crate) static TIGHT: Cost = Cost::new();
pub(crate) static TEXTURE: Cost = Cost::new();
pub(crate) static SLAB_LOCK: Cost = Cost::new();
pub(crate) static SLAB_MAKE: Cost = Cost::new();
pub(crate) static HEAP_DRAIN: Cost = Cost::new();
pub(crate) static HEAP_COMPLETED: Cost = Cost::new();
pub(crate) static TILE_UPDATE: Cost = Cost::new();
pub(crate) static TILE_WAITS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn start() -> Option<Instant> {
    crate::cpu5::uploading().then(Instant::now)
}

pub(crate) fn upload_window(frames: f64) {
    for (kind, c) in [
        ("tight",&TIGHT), ("texture",&TEXTURE), ("slab_lock",&SLAB_LOCK),
        ("slab_make",&SLAB_MAKE), ("heap_drain",&HEAP_DRAIN),
        ("completed",&HEAP_COMPLETED), ("tile_update",&TILE_UPDATE),
    ] {
        let [calls, ns, peak_ns, bytes] = c.take();
        let lost = c.lost.swap(0, Relaxed);
        tracing::info!("next cost: frames={frames:.0} kind={kind} calls={calls} ns={ns} peak_ns={peak_ns} bytes={bytes} lost={lost}");
    }
    let [buffers, reserved_b, held_b, mapped, maps, unmaps] = crate::sparse::geometry_snapshot();
    let waits = TILE_WAITS.swap(0, Relaxed);
    tracing::info!("next geometry: frames={frames:.0} buffers={buffers} reserved_b={reserved_b} held_b={held_b} mapped={mapped} maps_total={maps} unmaps_total={unmaps} copy_waits={waits}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visual_counters_keep_tree_variants_and_drops_separate() {
        let v = Visual::default();
        v.cull("55679a0547649d0b", false);
        v.cull("89d08e561897d4e5", true);
        v.cull("89d08e561897d4e50", true);
        v.cull("other", false);
        assert_eq!(v.take(), [1, 0, 0, 1, 0, 0, 0, 0]);
        assert_eq!(v.take(), [0; 8]);
    }

    #[test]
    fn size_overflow_does_not_create_a_fake_resolution() {
        let mut s = Sizes::default();
        for w in 1..=35 {
            s.add([w,1], w == 35, [w==2,true]);
        }
        s.add([1,1],false,[false,false]);
        assert_eq!((s.bins.len(),s.extra,s.resets,s.missing_masks),(32,3,1,[1,35]));
        assert_eq!(s.bins[0],([1,1],2));
    }

    #[test]
    fn cost_preserves_zero_duration_and_resets() {
        let c = Cost::new();
        let busy = c.sample.lock().unwrap();
        c.add(2, 3);
        drop(busy);
        assert_eq!(c.lost.load(Relaxed),1);
        c.add(0,1);
        c.add(65,12);
        c.add(22,20);
        assert_eq!(c.take(),[3,87,65,33]);
        assert_eq!(c.take(),[0;4]);
    }
}
