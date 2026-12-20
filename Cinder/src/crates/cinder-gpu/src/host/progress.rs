//! Small CPU-only history for diagnosing a host-GPU stall or removal.
//!
//! This module deliberately owns no D3D12 object and never queries a device,
//! queue, fence, or command list. The history is bounded so the removal path
//! can take a short snapshot without allocating one entry per submission.

use std::fmt::Write;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

const HISTORY: usize = 32;
const NO_QUEUE: u8 = u8::MAX;
pub(super) const COPY_QUEUE: usize = 2;

#[derive(Clone, Copy)]
struct Event {
    at_ms: u64,
    kind: u8,
    queue: u8,
    fence_queue: u8,
    reason: &'static str,
    submission: u64,
    fence: u64,
    lists: u32,
}

impl Event {
    const EMPTY: Self = Self {
        at_ms: 0, kind: 0, queue: NO_QUEUE, fence_queue: NO_QUEUE, reason: "", submission: 0, fence: 0, lists: 0,
    };
}

#[derive(Clone, Copy)]
struct Ring {
    events: [Event; HISTORY],
    next: usize,
    len: usize,
}

impl Ring {
    const fn new() -> Self {
        Self { events: [Event::EMPTY; HISTORY], next: 0, len: 0 }
    }

    fn push(&mut self, event: Event) {
        self.events[self.next] = event;
        self.next = (self.next + 1) % HISTORY;
        self.len = (self.len + 1).min(HISTORY);
    }

    fn iter(&self) -> impl Iterator<Item = &Event> {
        let first = (self.next + HISTORY - self.len) % HISTORY;
        (0..self.len).map(move |i| &self.events[(first + i) % HISTORY])
    }
}

static START: OnceLock<Instant> = OnceLock::new();
static EVENTS: Mutex<Ring> = Mutex::new(Ring::new());
static MISSED: AtomicU64 = AtomicU64::new(0);

/// Read the switch before device creation. Submission and removal paths
/// never initialize a clock, read the environment, or log under this lock.
pub(super) fn init() {
    if cinder_core::switch::asked("CINDER_GPU_PROGRESS") == Some(true) {
        let _ = START.set(Instant::now());
        tracing::info!("GPU progress history on (CINDER_GPU_PROGRESS)");
    }
}

fn record(event: Event) {
    let Some(start) = START.get() else { return };
    try_record(&EVENTS, &MISSED, start, event);
}

fn try_record(events: &Mutex<Ring>, missed: &AtomicU64, start: &Instant, mut event: Event) {
    let Ok(mut events) = events.try_lock() else {
        missed.fetch_add(1, Relaxed);
        return;
    };
    event.at_ms = start.elapsed().as_millis() as u64;
    events.push(event);
}

fn queue_index(queue: usize) -> u8 {
    u8::try_from(queue).unwrap_or(NO_QUEUE)
}

pub(crate) fn submission_started(number: u64, queue: usize, lists: usize) {
    record(Event { kind: 0, queue: queue_index(queue), submission: number,
        lists: lists.min(u32::MAX as usize) as u32, ..Event::EMPTY });
}

pub(crate) fn fence_signal_queued(queue: usize, reason: &'static str, value: u64) {
    let queue = queue_index(queue);
    record(Event { kind: 1, queue, fence_queue: queue, reason, fence: value, ..Event::EMPTY });
}

pub(crate) fn queue_wait_queued(queue: usize, source: usize, reason: &'static str, value: u64) {
    record(Event { kind: 2, queue: queue_index(queue), fence_queue: queue_index(source),
        reason, fence: value, ..Event::EMPTY });
}

pub(crate) fn cpu_wait(queue: usize, submission: u64, value: u64) {
    record(Event { kind: 3, fence_queue: queue_index(queue), reason: "sync-card",
        submission, fence: value, ..Event::EMPTY });
}

pub(crate) fn submission_retired_through(number: u64) {
    record(Event { kind: 4, submission: number, ..Event::EMPTY });
}

pub(crate) fn title_wait_held(queue: usize, value: u64) {
    record(Event { kind: 5, queue: queue_index(queue), reason: "title-fence", fence: value, ..Event::EMPTY });
}

fn event_kind(kind: u8) -> &'static str {
    match kind {
        0 => "submit_begin",
        1 => "signal_queued",
        2 => "queue_wait_queued",
        3 => "cpu_wait_begin",
        4 => "retired_through",
        5 => "title_wait_held",
        _ => "event",
    }
}

fn queue_name(queue: u8) -> &'static str {
    match queue { 0 => "graphics", 1 => "compute", 2 => "copy", NO_QUEUE => "-", _ => "other" }
}

/// Returns the bounded history for a device-removal message. This uses
/// `try_lock` so a reporting thread never waits behind a submission thread.
/// The returned string contains no data obtained from a D3D12 object.
pub(crate) fn snapshot() -> String {
    if START.get().is_none() {
        return String::new();
    }
    let missed = MISSED.load(Relaxed);
    // Copy the fixed-size ring and release its lock before formatting.
    let Ok(events) = EVENTS.try_lock().map(|events| *events) else {
        return format!("; gpu progress (CPU): history unavailable, missed={missed}");
    };
    let mut text = format!("; gpu progress (CPU): retained={} missed={missed}", events.len);
    for event in events.iter() {
        let _ = write!(text, " t={} {} q={} sub={} fence_q={} fence={} lists={}",
            event.at_ms, event_kind(event.kind), queue_name(event.queue), event.submission,
            queue_name(event.fence_queue), event.fence, event.lists);
        if !event.reason.is_empty() {
            text.push_str(" reason=");
            text.push_str(event.reason);
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_keeps_only_the_latest_bounded_events() {
        let mut ring = Ring::new();
        for i in 0..(HISTORY + 5) {
            ring.push(Event { submission: i as u64, ..Event::EMPTY });
        }
        let values: Vec<_> = ring.iter().map(|event| event.submission).collect();
        assert_eq!(values.len(), HISTORY);
        assert_eq!(values[0], 5);
        assert_eq!(values[HISTORY - 1], (HISTORY + 4) as u64);
    }

    #[test]
    fn a_contended_recorder_drops_the_sample_without_waiting() {
        let ring = Mutex::new(Ring::new());
        let missed = AtomicU64::new(0);
        let start = Instant::now();
        let held = ring.lock().unwrap();
        try_record(&ring, &missed, &start, Event::EMPTY);
        assert_eq!(held.len, 0);
        assert_eq!(missed.load(Relaxed), 1);
        drop(held);
        try_record(&ring, &missed, &start, Event::EMPTY);
        assert_eq!(ring.lock().unwrap().len, 1);
    }

    #[test]
    fn event_names_are_stable_for_offline_classification() {
        assert_eq!(event_kind(0), "submit_begin");
        assert_eq!(event_kind(1), "signal_queued");
        assert_eq!(event_kind(2), "queue_wait_queued");
        assert_eq!(event_kind(3), "cpu_wait_begin");
        assert_eq!(event_kind(4), "retired_through");
        assert_eq!(event_kind(5), "title_wait_held");
        assert_eq!(queue_name(0), "graphics");
        assert_eq!(queue_name(1), "compute");
        assert_eq!(queue_name(2), "copy");
        assert_eq!(queue_name(Event::EMPTY.queue), "-");
    }
}
