//! Bounded, opt-in observations of streamed-resource state transitions.
//!
//! This is deliberately an event ledger rather than a resource manager. It
//! records only facts already established by the caller and never changes a
//! request, an allocation, a view, or a residency decision. The last bounded
//! window is retained for inspection. Bound log writes during streaming bursts.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

const MAX_EVENTS: usize = 4096;
const LOG_BUDGET: u64 = 128;

/// A state that the current call path can observe directly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Status {
    /// The requested source or registry entry was not present.
    SourceMissing,
    /// A source exists, but its contents or host copy is not ready.
    NotReady,
    /// An upload or copy was queued.
    UploadQueued,
    /// A resource or host view was bound to the observed entry.
    Bound,
    /// A resource stopped being the current entry while it lingered.
    Expired,
    /// The backing range or record was returned to its allocator.
    Reclaimed,
    /// The call path could not establish the state.
    Unknown,
}

impl Status {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::SourceMissing => "source_missing",
            Self::NotReady => "not_ready",
            Self::UploadQueued => "upload_queued",
            Self::Bound => "bound",
            Self::Expired => "expired",
            Self::Reclaimed => "reclaimed",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Event {
    sequence: u64,
    frame: u64,
    kind: &'static str,
    status: Status,
    resource: u64,
    bytes: u64,
    detail: &'static str,
}

#[derive(Default)]
struct Ledger {
    events: VecDeque<Event>,
    dropped: u64,
    second: u64,
    emitted: u64,
    suppressed: u64,
}

impl Ledger {
    fn retain(&mut self, event: Event, second: u64) -> Option<u64> {
        if self.events.len() == MAX_EVENTS {
            self.events.pop_front();
            self.dropped += 1;
        }
        self.events.push_back(event);
        if second > self.second {
            self.second = second;
            self.emitted = 0;
        }
        if self.emitted >= LOG_BUDGET {
            self.suppressed += 1;
            return None;
        }
        self.emitted += 1;
        Some(std::mem::take(&mut self.suppressed))
    }
}

static ENABLED: OnceLock<bool> = OnceLock::new();
static LEDGER: OnceLock<Mutex<Ledger>> = OnceLock::new();
static SEQUENCE: AtomicU64 = AtomicU64::new(1);
static MISSED_LOCK: AtomicU64 = AtomicU64::new(0);

/// Whether stream tracing was explicitly enabled for this process.
#[inline]
pub(crate) fn enabled() -> bool {
    *ENABLED.get_or_init(|| {
        let on = cinder_core::switch::asked("CINDER_STREAM_TRACE") == Some(true);
        if on {
            tracing::info!(
                target: "cinder::stream_trace",
                "stream trace enabled (CINDER_STREAM_TRACE=1, {MAX_EVENTS} retained, up to {LOG_BUDGET} logged/s)"
            );
        }
        on
    })
}

fn ledger() -> &'static Mutex<Ledger> {
    LEDGER.get_or_init(|| Mutex::new(Ledger::default()))
}

/// Record an already observed state without taking part in the operation.
/// `resource` is an address or handle when the caller has one, and zero means
/// that the operation has no stable identity at this point.
pub(crate) fn record(status: Status, kind: &'static str, resource: u64, bytes: u64, detail: &'static str) {
    if !enabled() {
        return;
    }
    let event = Event {
        sequence: SEQUENCE.fetch_add(1, Relaxed),
        frame: crate::frame::current(),
        kind,
        status,
        resource,
        bytes,
        detail,
    };
    let Ok(mut state) = ledger().try_lock() else {
        MISSED_LOCK.fetch_add(1, Relaxed);
        return;
    };
    let Some(skipped) = state.retain(event, crate::host::now_us() / 1_000_000) else { return };
    drop(state);
    tracing::info!(
        target: "cinder::stream_trace",
        sequence = event.sequence,
        skipped = skipped,
        frame = event.frame,
        kind = event.kind,
        status = event.status.as_str(),
        resource = format_args!("{:#x}", event.resource),
        bytes = event.bytes,
        detail = event.detail,
        "stream trace"
    );
}

/// Emits a bounded-ledger summary. The caller may invoke this from an
/// existing diagnostic report path without changing the runtime path.
#[cfg(feature = "diagnostics")]
pub(crate) fn report() {
    if !enabled() {
        return;
    }
    let state = ledger().lock().unwrap_or_else(|e| e.into_inner());
    let mut counts = [0u64; 7];
    for event in &state.events {
        counts[event.status as usize] = counts[event.status as usize].saturating_add(1);
    }
    tracing::info!(
        target: "cinder::stream_trace",
        retained = state.events.len(),
        dropped = state.dropped,
        suppressed = state.suppressed,
        missed_lock = MISSED_LOCK.load(Relaxed),
        source_missing = counts[Status::SourceMissing as usize],
        not_ready = counts[Status::NotReady as usize],
        upload_queued = counts[Status::UploadQueued as usize],
        bound = counts[Status::Bound as usize],
        expired = counts[Status::Expired as usize],
        reclaimed = counts[Status::Reclaimed as usize],
        unknown = counts[Status::Unknown as usize],
        "stream trace ledger"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_names_are_stable_for_the_parser() {
        assert_eq!(Status::SourceMissing.as_str(), "source_missing");
        assert_eq!(Status::NotReady.as_str(), "not_ready");
        assert_eq!(Status::UploadQueued.as_str(), "upload_queued");
        assert_eq!(Status::Bound.as_str(), "bound");
        assert_eq!(Status::Expired.as_str(), "expired");
        assert_eq!(Status::Reclaimed.as_str(), "reclaimed");
        assert_eq!(Status::Unknown.as_str(), "unknown");
    }

    #[test]
    fn bounded_ledger_discards_oldest_events() {
        let mut ledger = Ledger::default();
        for sequence in 0..(MAX_EVENTS as u64 + 3) {
            let emitted = ledger.retain(Event {
                sequence,
                frame: 0,
                kind: "test",
                status: Status::Unknown,
                resource: 0,
                bytes: 0,
                detail: "test",
            }, 0);
            assert_eq!(emitted.is_some(), sequence < LOG_BUDGET);
        }
        assert_eq!(ledger.events.len(), MAX_EVENTS);
        assert_eq!(ledger.dropped, 3);
        assert_eq!(ledger.events.front().map(|event| event.sequence), Some(3));
        let event = *ledger.events.back().unwrap();
        assert_eq!(ledger.retain(event, 1), Some(MAX_EVENTS as u64 + 3 - LOG_BUDGET));
    }
}
