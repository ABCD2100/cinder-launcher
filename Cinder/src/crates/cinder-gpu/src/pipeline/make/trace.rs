//! Stable entry only. These samples never participate in scheduling or retention.
//! A queue promotion must not overwrite the beginning of the same queue visit.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};

use super::Pending;

pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    super::safe_entry() && *ON.get_or_init(|| std::env::var("CINDER_PSO_TRACE").as_deref() != Ok("0"))
}

pub(super) fn begin() -> Option<u64> {
    (enabled() && super::in_world()).then(crate::host::now_ms)
}

// The trace uses the host's monotonic epoch. Reserve zero for an absent
// sample, including times outside the representable range (~49 days).
fn stamp(ms: u64) -> u32 {
    u32::try_from(ms).ok().and_then(|v| v.checked_add(1)).unwrap_or(0)
}

fn time(value: &AtomicU32) -> Option<u64> {
    value.load(Relaxed).checked_sub(1).map(u64::from)
}

#[derive(Default)]
pub(super) struct Timeline {
    listed: AtomicBool,
    title: AtomicU32,
    queued: AtomicU32,
    asked: AtomicU32,
    // Independent of the Stable trace (whose listed flag is base-only).
    pub(super) observed_listed: AtomicBool,
    pub(super) generation: AtomicU32,
}

impl Timeline {
    pub(super) fn listed(&self) {
        self.listed.store(true, Relaxed);
    }

    pub(super) fn title_created(&self) {
        if self.title.load(Relaxed) == 0 {
            self.note_title(crate::host::now_ms());
        }
    }

    fn note_title(&self, ms: u64) {
        let _ = self.title.compare_exchange(0, stamp(ms), Relaxed, Relaxed);
    }

    pub(super) fn enqueued(&self) {
        self.queued.store(stamp(crate::host::now_ms()), Relaxed);
    }

    pub(super) fn first_request(&self, p: &Pending) {
        self.asked.store(stamp(crate::host::now_ms()), Relaxed);
        let ready = p.made.get().map(Option::is_some);
        WINDOW.first(ready, p.base.is_some(), ready == Some(false) && p.left_out.load(Relaxed));
    }

    pub(super) fn slow(&self, p: &Pending, start_ms: u64) {
        let title = time(&self.title);
        let ask = time(&self.asked);
        let queued = time(&self.queued);
        // 'warmed' includes a manifest/disk pass-over. It does not prove
        // that a live driver object was created and then destroyed.
        tracing::info!(
            pso = %p.key(), listed = self.listed.load(Relaxed),
            warmed = p.warmed.load(Relaxed), world_load = p.world.load(Relaxed),
            budget_miss = p.dropped_once.load(Relaxed), quad = p.base.is_some(),
            title_ms = title, enqueue_ms = queued, start_ms, first_ask_ms = ask,
            queue_to_make_ms = queued.and_then(|t| start_ms.checked_sub(t)),
            title_lead_ms = lead(title, ask),
            first_frame = ask.map(|_| p.asked.load(Relaxed)),
            "pipeline: slow path in play"
        );
    }
}

fn lead(title: Option<u64>, ask: Option<u64>) -> Option<u64> {
    ask?.checked_sub(title?)
}

#[derive(Default)]
struct Window {
    live: AtomicU64,
    pending: AtomicU64,
    failed: AtomicU64,
    // Subset of failed, retaining the existing total for older log consumers.
    left_out: AtomicU64,
    quad_pending: AtomicU64,
    fallback: AtomicU64,
    masked: AtomicU64,
}

impl Window {
    fn first(&self, ready: Option<bool>, quad: bool, left_out: bool) {
        let counter = match ready {
            Some(true) => &self.live,
            Some(false) => {
                if left_out {
                    self.left_out.fetch_add(1, Relaxed);
                }
                &self.failed
            }
            None => {
                if quad {
                    self.quad_pending.fetch_add(1, Relaxed);
                }
                &self.pending
            }
        };
        counter.fetch_add(1, Relaxed);
    }

    fn take(&self) -> [u64; 7] {
        [&self.live, &self.pending, &self.failed, &self.quad_pending, &self.fallback, &self.masked, &self.left_out]
            .map(|c| c.swap(0, Relaxed))
    }
}

static WINDOW: std::sync::LazyLock<Window> = std::sync::LazyLock::new(Window::default);

pub(crate) fn quad_fallback() {
    if enabled() && super::in_world() {
        WINDOW.fallback.fetch_add(1, Relaxed);
    }
}

pub(crate) fn masked_out() {
    if enabled() && super::in_world() {
        WINDOW.masked.fetch_add(1, Relaxed);
    }
}

pub(crate) fn report() {
    if enabled() && super::in_world() {
        let [first_live, first_pending, first_failed, quad_pending, quad_fallback, zero_mask, first_left_out] = WINDOW.take();
        tracing::info!(
            first_live, first_pending, first_failed, quad_pending, quad_fallback, zero_mask, first_left_out,
            "pipeline: first use window"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creation_lead_uses_first_title_call_and_never_invents_missing_time() {
        let sample = Timeline::default();
        assert_eq!(lead(time(&sample.title), Some(45)), None);
        sample.note_title(0);
        sample.note_title(24);
        assert_eq!(lead(time(&sample.title), Some(45)), Some(45));
        assert_eq!(lead(Some(25), None), None);
        assert_eq!(lead(Some(25), Some(24)), None);
        assert_eq!(stamp(u64::MAX), 0);
    }

    #[test]
    fn pending_quads_are_a_subset_and_not_automatically_dropped() {
        let w = Window::default();
        w.first(Some(true), true, false);
        w.first(Some(false), false, false);
        w.first(None, true, false);
        w.first(None, false, false);
        assert_eq!(w.take(), [1, 2, 1, 1, 0, 0, 0]);
        w.first(Some(false), false, true);
        w.first(Some(false), false, false);
        assert_eq!(w.take(), [0, 0, 2, 0, 0, 0, 1]);
        assert_eq!(w.take(), [0; 7]);
    }
}
