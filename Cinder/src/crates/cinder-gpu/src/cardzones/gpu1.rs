//! GPU1: count completed lists under the same lock as the timing sums.
//! A recorded-but-truncated list can still feed the historical top-40
//! report, but must never publish a trusted per-stage duration.
use super::{Mark, Sum};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

pub(crate) const INDEX: &str = "layer: RT packed index decode";
pub(crate) const POSITION: &str = "layer: RT quantized position decode";
pub(crate) const INSTANCES: &str = "layer: RT TLAS instance preparation";
pub(crate) const TRANSITIONS: &str = "layer: RT input transitions";
pub(crate) const AFTER: &str = "layer: after RT builds";
const NAMES: [&str; 8] = [
    INDEX, POSITION, INSTANCES, "layer: position copies for the builds",
    "layer: ray-tracing structure builds", "layer: FSR upscaling",
    "layer: mip handles' copies", "layer: texture uploads",
];

#[derive(Clone, Copy)]
pub(super) enum Setup { Device, Heap, Buffer, Map }

static FAILURES: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static UNREAD: AtomicU64 = AtomicU64::new(0);

pub(super) fn unread(layers: usize) {
    UNREAD.fetch_add(layers as u64, Relaxed);
}

static WARNED: AtomicU64 = AtomicU64::new(0);

pub(super) fn failed(stage: Setup, error: Option<windows::core::Error>) {
    let i = stage as usize;
    FAILURES[i].fetch_add(1, Relaxed);
    if WARNED.fetch_or(1 << i, Relaxed) & (1 << i) == 0 {
        let step = ["device", "query_heap", "readback_buffer", "map"][i];
        let reason = error.map_or_else(|| "missing_output".to_owned(), |e| format!("0x{:08x}", e.code().0 as u32));
        tracing::warn!("gpu1 timestamp setup failed: stage={step} reason={reason}");
    }
}

pub(super) fn setup_report(frames: u64, full: u64) {
    let [device, heap, buffer, map] = FAILURES.each_ref().map(|v| v.swap(0, Relaxed));
    let unread_layers = UNREAD.swap(0, Relaxed);
    tracing::info!(
        "gpu1 setup: frames={frames} device={device} heap={heap} buffer={buffer} map={map} lost_marks={full} unread_layers={unread_layers}"
    );
}

#[derive(Default)]
pub(super) struct Window {
    pub(super) kinds: HashMap<String, Sum>,
    landed: u64,
    discarded: u64,
    unmarked: u64,
    missing: u64,
    invalid: u64,
    truncated: u64,
    valid: u64,
    overflow: bool,
}

impl Window {
    // Empty lists skipped by the submitter still reach the landing loop.
    // Lists without any requested mark are outside the sampling population.
    pub(super) fn unmeasured(&mut self, discarded: bool, requested: bool) {
        if discarded {
            self.discarded += 1;
        } else if !requested {
            self.unmarked += 1;
        } else {
            self.missing();
        }
    }

    fn missing(&mut self) {
        self.landed += 1;
        self.missing += 1;
    }

    pub(super) fn record(&mut self, marks: &[Mark], ticks: &[u64], probed: bool, full: bool) -> bool {
        self.landed += 1;
        // Include the optional probe in the monotonicity check. Equal
        // adjacent ticks are valid, an entirely zero readback is suspect.
        if marks.is_empty() || ticks.len() != marks.len() + 1 + usize::from(probed)
            || ticks[marks.len()] == 0 || ticks.windows(2).any(|t| t[1] < t[0])
        {
            self.invalid += 1;
            return false;
        }
        if full { self.truncated += 1; } else { self.valid += 1; }
        for (mark, t) in marks.iter().zip(ticks.windows(2)) {
            let dt = t[1] - t[0];
            let sum = match self.kinds.get_mut(mark.name.as_ref()) {
                Some(s) => s,
                None => self.kinds.entry(mark.name.to_string()).or_default(),
            };
            sum.stretches += 1;
            sum.longest = sum.longest.max(dt);
            if let Some(n) = sum.ticks.checked_add(dt) {
                sum.ticks = n;
            } else {
                self.overflow = true;
                sum.ticks = u64::MAX;
            }
        }
        true
    }

    fn status(&self, hz: Option<u64>, frames: u64) -> &'static str {
        if frames == 0 { "no_frames" }
        else if self.landed == 0 { "idle" }
        else if hz.unwrap_or(0) == 0 { "no_clock" }
        else if self.overflow { "overflow" }
        else if self.valid == 0 { "unavailable" }
        else if self.valid != self.landed { "partial" }
        else { "ok" }
    }

    fn stage(&self, name: &str) -> String {
        match self.kinds.get(name) {
            Some(s) => format!("{}/{}", s.stretches, s.ticks),
            None => "na".to_owned(),
        }
    }

    pub(super) fn report(&self, queue: usize, hz: Option<u64>, frames: u64) {
        let status = self.status(hz, frames);
        let [idx, pos, tlas, copies, builds, fsr, mip, texture] = NAMES.map(|name| self.stage(name));
        tracing::info!(
            "gpu1 queue: frames={frames} queue={queue} status={status} hz={} landed={} discarded={} unmarked={} valid={} missing={} invalid={} truncated={} kinds={} index={idx} position={pos} tlas={tlas} copies={copies} builds={builds} fsr={fsr} mip={mip} texture={texture}",
            hz.unwrap_or(0), self.landed, self.discarded, self.unmarked, self.valid, self.missing, self.invalid, self.truncated, self.kinds.len()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::borrow::Cow;

    fn mark(name: &'static str) -> Mark {
        Mark { scope: None, name: Cow::Borrowed(name) }
    }

    #[test]
    fn disjoint_spans_zero_and_absent() {
        let mut w = Window::default();
        let marks = [mark(INDEX), mark(POSITION), mark(INSTANCES), mark(TRANSITIONS),
                     mark(NAMES[3]), mark(NAMES[4]), mark(AFTER)];
        assert!(w.record(&marks, &[9, 11, 11, 14, 20, 28, 43, 48, 52], true, false));
        assert_eq!(w.stage(INDEX), "1/2");
        assert_eq!(w.stage(POSITION), "1/0");
        assert_eq!(w.stage(INSTANCES), "1/3");
        assert_eq!(w.stage(NAMES[4]), "1/15");
        assert_eq!(w.stage(NAMES[5]), "na");
        assert_eq!(w.kinds.values().map(|s| s.ticks).sum::<u64>(), 39);
        assert_eq!(w.status(Some(1), 1), "ok");
        assert_eq!(w.status(None, 1), "no_clock");
        assert_eq!(w.status(Some(0), 1), "no_clock");
        assert_eq!(w.status(Some(1), 0), "no_frames");
        w.missing();
        assert_eq!(w.status(Some(1), 1), "partial");
        assert_eq!(w.landed, 2);
    }

    #[test]
    fn invalid_and_full_lists_are_not_complete() {
        let mut w = Window::default();
        let m = [mark(INDEX)];
        assert_eq!(w.status(None, 1), "idle");
        for t in [&[1][..], &[0, 0], &[5, 3], &[1, 2, 3]] {
            assert!(!w.record(&m, t, false, false));
        }
        assert!(!w.record(&m, &[1, 2, 1], true, false));
        assert_eq!(w.stage(INDEX), "na");
        assert!(w.record(&m, &[1, 4], false, true));
        assert_eq!(w.status(Some(10), 1), "unavailable");
        assert_eq!((w.invalid, w.truncated, w.landed), (5, 1, 6));
        assert!(w.record(&m, &[10, 10], false, false));
        assert_eq!(w.status(Some(10), 1), "partial");
    }

    #[test]
    fn tick_overflow_invalidates_window() {
        let mut w = Window::default();
        for _ in 0..2 {
            assert!(w.record(&[mark(INDEX)], &[0, u64::MAX], false, false));
        }
        assert_eq!(w.status(Some(1), 1), "overflow");
    }

    #[test]
    fn discarded_lists_are_separate_from_failed_requests() {
        let mut w = Window::default();
        w.unmeasured(true, false);
        w.unmeasured(false, false);
        assert_eq!((w.landed, w.discarded, w.unmarked), (0, 1, 1));
        w.unmeasured(false, true);
        assert_eq!((w.landed, w.missing), (1, 1));
        let prior = std::mem::take(&mut w);
        assert_eq!(prior.status(Some(1), 1), "unavailable");
        assert_eq!(w.status(Some(1), 1), "idle");
    }

    #[test]
    fn emit_fixture() {
        if std::env::var_os("GPU1_TEST_LOG").is_none() { return; }
        cinder_core::logging::init();
        let mut w = Window::default();
        w.record(&[mark(INDEX), mark(POSITION), mark(INSTANCES)], &[1, 201, 201, 301], false, false);
        setup_report(100, 0);
        w.report(0, Some(1000), 100);
        Window::default().report(1, None, 100);
        failed(Setup::Heap, Some(windows::core::Error::from_hresult(windows::core::HRESULT(0x8007000eu32 as i32))));
        failed(Setup::Heap, None);
        failed(Setup::Map, None);
        setup_report(100, 2);
        w.missing();
        w.report(0, Some(1000), 100);
    }
}
