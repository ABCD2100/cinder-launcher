//! Opt-in census, independent of Stable's slow trace. No prediction, admission,
//! cache writes or ownership of Pending/host objects. Only the consumer formats
//! records and reads the frozen prefix of drawn-pipelines.txt.
use std::cell::Cell;
use std::sync::{Arc, OnceLock};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Sender, channel};

use super::Pending;

#[path = "observe_log.rs"]
mod log;

// More than five messages for each of the old 102,687 cold-start keys,
// without preallocating that much commit on every observed start.
const CAPACITY: u64 = 524_288;
const EVENT_LIMIT: u64 = 1_048_576;

fn enabled(raw: Option<&str>) -> bool {
    raw == Some("1")
}

fn sink() -> Option<&'static Sink> {
    static SINK: OnceLock<Option<Sink>> = OnceLock::new();
    SINK.get_or_init(|| {
        if !enabled(std::env::var("NEXT_PSO_OBSERVE").ok().as_deref()) {
            return None;
        }
        // Before first() can reach note_drawn. Do not use drawn_before:
        // that would initialise the *policy* and refresh its commit guard.
        let prefix = log::history_prefix(super::super::blobs::dir().map(|p| p.as_path()));
        let (tx, rx) = channel();
        let counts = Arc::new(Counts::default());
        let writer = Arc::clone(&counts);
        let started = std::thread::Builder::new()
            .name("cinder-pso-observe".into())
            .spawn(move || log::run(rx, prefix, &writer));
        if started.is_err() {
            log::unavailable();
            return None;
        }
        Some(Sink { tx, counts })
    }).as_ref()
}

type Key = [u8; 32];

fn key(text: &str) -> Option<Key> {
    text.as_bytes().try_into().ok()
}

fn low() -> bool {
    super::DRAWN_COMMIT_LOW.load(Relaxed)
}

fn ready(answer: Option<bool>) -> &'static str {
    match answer {
        Some(true) => "live",
        Some(false) => "failed",
        None => "pending",
    }
}

#[derive(Clone, Copy)]
struct Stamp {
    us: u64,
    tid: u32,
    frame: u64,
}

impl Stamp {
    fn at(frame: u64) -> Self {
        Self { us: crate::host::now_us(), tid: crate::host::thread_id(), frame }
    }

    fn now() -> Self {
        Self::at(crate::frame::current())
    }
}

struct Event {
    at: Stamp,
    pso: Option<Key>,
    generation: u32,
    detail: Detail,
}

enum Detail {
    Sample { source: Option<&'static str>, state: State },
    Queue { priority: &'static str, depth: u64 },
    Build { worker: u32 },
    Finish {
        result: &'static str,
        skip: &'static str,
        host: Option<(u8, u64)>,
        policy: Option<Policy>,
        low: bool,
    },
    Wait {
        issued: u64,
        returned: u64,
        span: Span,
        part: u8,
        parts: u8,
        mode: &'static str,
        ready: &'static str,
        missed: bool,
    },
    Drop { kind: &'static str, ready: &'static str },
    List { status: &'static str, bases: u64, quads: u64, without_shader: u64 },
}

#[derive(Default)]
struct Counts {
    attempts: AtomicU64,
    lost: AtomicU64,
    pending: AtomicU64,
}

struct Sink {
    tx: Sender<Event>,
    counts: Arc<Counts>,
}

impl Sink {
    // Sender::send does not wait for the receiver. Reserve before sending:
    // even if many producers race a stalled writer they cannot exceed the
    // cap. Return the reservation on failure or after the consumer flushes.
    fn send(&self, event: Event) {
        if self.counts.attempts.fetch_add(1, Relaxed) < EVENT_LIMIT {
            if self.counts.pending.fetch_add(1, Relaxed) < CAPACITY && self.tx.send(event).is_ok() {
                return;
            }
            self.counts.pending.fetch_sub(1, Relaxed);
        }
        self.counts.lost.fetch_add(1, Relaxed);
    }
}

fn record(tx: &Sink, p: &Pending, generation: u32, at: Stamp, detail: Detail) {
    tx.send(Event { at, pso: key(p.key()), generation, detail });
}

fn generation(p: &Pending) -> u32 {
    p.trace.generation.load(Relaxed)
}

struct State {
    base: Option<Key>,
    compute: bool,
    described: bool,
    listed: bool,
    warmed: bool,
    world_load: bool,
    ready: &'static str,
    low: bool,
    asked: bool,
    in_world: bool,
    holding: bool,
    queue_state: u8,
}

impl State {
    fn sample(p: &Pending) -> Self {
        let answer = p.made.get().map(Option::is_some);
        let base = p.base.as_deref();
        let compute = p.computes();
        Self {
            base: base.and_then(|b| key(b.key())),
            compute,
            described: !p.shaders.is_empty() && (compute || base.unwrap_or(p).graphics.is_some()),
            listed: p.trace.observed_listed.load(Relaxed),
            warmed: p.warmed.load(Relaxed),
            world_load: p.world.load(Relaxed),
            ready: ready(answer),
            low: low(),
            asked: p.asked.load(Relaxed) != u64::MAX,
            in_world: super::in_world(),
            holding: super::holding_input(),
            queue_state: p.queue_state.load(Relaxed),
        }
    }
}

pub(super) fn register(p: &Pending, source: &'static str) {
    if let Some(tx) = sink() {
        if matches!(source, "listed" | "quad_listed") {
            p.trace.observed_listed.store(true, Relaxed);
        }
        let at = Stamp::now();
        let detail = Detail::Sample { source: Some(source), state: State::sample(p) };
        record(tx, p, generation(p), at, detail);
    }
}

// Only the existing first-ask CAS winner emits this, in any phase.
pub(super) fn first(p: &Pending, frame: u64) {
    if let Some(tx) = sink() {
        let at = Stamp::at(frame);
        let detail = Detail::Sample { source: None, state: State::sample(p) };
        record(tx, p, generation(p), at, detail);
    }
}

pub(super) fn list(status: &'static str, bases: u64, quads: u64, without_shader: u64) {
    if let Some(tx) = sink() {
        let detail = Detail::List { status, bases, quads, without_shader };
        tx.send(Event { at: Stamp::now(), pso: None, generation: 0, detail });
    }
}

// Stamp the visit under QUEUE, send only after unlocking. The key has
// already been registered or asked for. A promotion is not a new visit.
pub(super) struct Enqueue<'a> {
    tx: &'a Sink,
    generation: u32,
    at: Stamp,
    priority: &'static str,
    depth: u64,
}

pub(super) fn enqueue(p: &Pending, priority: &'static str, depth: u64) -> Option<Enqueue<'static>> {
    Some(Enqueue::new(sink()?, p, priority, depth))
}

impl<'a> Enqueue<'a> {
    fn new(tx: &'a Sink, p: &Pending, priority: &'static str, depth: u64) -> Self {
        let generation = p.trace.generation.fetch_add(1, Relaxed).wrapping_add(1);
        Self { tx, generation, at: Stamp::now(), priority, depth }
    }

    pub(super) fn emit(self, p: &Pending) {
        let detail = Detail::Queue { priority: self.priority, depth: self.depth };
        record(self.tx, p, self.generation, self.at, detail);
    }
}

#[derive(Clone, Copy)]
struct Policy {
    low_start: bool,
    keep_drawn: bool,
    keep: bool,
    warming: bool,
    expected: bool,
}

// Keep the visit local. Immediately after release_if_unasked the next worker
// can change both maker and generation before the releasing thread logs it.
pub(super) struct Build<'a> {
    tx: Option<&'a Sink>,
    generation: u32,
    skip: Cell<&'static str>,
    policy: Cell<Option<Policy>>,
    host: Cell<(u8, u64)>,
}

impl<'a> Build<'a> {
    pub(super) fn begin(p: &Pending, worker: u32) -> Self {
        Self::start(sink(), p, worker)
    }

    fn start(tx: Option<&'a Sink>, p: &Pending, worker: u32) -> Self {
        let generation = if let Some(tx) = tx {
            let generation = generation(p);
            record(tx, p, generation, Stamp::now(), Detail::Build { worker });
            generation
        } else {
            0
        };
        Self {
            tx,
            generation,
            skip: Cell::new("na"),
            policy: Cell::new(None),
            host: Cell::new((0, 0)),
        }
    }

    pub(super) fn policy(
        &self, low_start: bool, keep_drawn: bool, keep: bool, warming: bool, expected: bool, skip: bool,
    ) {
        if self.tx.is_some() {
            self.policy.set(Some(Policy { low_start, keep_drawn, keep, warming, expected }));
            self.skip.set(if skip { "manifest" } else { "none" });
        }
    }

    pub(super) fn disk(&self) {
        self.skip.set("disk");
    }

    pub(super) fn host<T>(&self, f: impl FnOnce() -> T) -> T {
        if self.tx.is_none() {
            return f();
        }
        let start = crate::host::now_us();
        let made = f();
        let elapsed = crate::host::now_us().saturating_sub(start);
        let (n, us) = self.host.get();
        self.host.set((n + 1, us + elapsed));
        made
    }

    pub(super) fn finish(self, p: &Pending, result: &'static str) {
        if let Some(tx) = self.tx {
            let at = Stamp::now();
            let detail = Detail::Finish {
                result,
                skip: self.skip.get(),
                host: Some(self.host.get()),
                policy: self.policy.get(),
                low: low(),
            };
            record(tx, p, self.generation, at, detail);
        }
    }
}

// The guard's watcher, never the exception handler. No invented duration
// or cache path when the driver does not return to the original worker.
pub(super) fn lost_worker(p: &Pending, published: bool) {
    if let Some(tx) = sink() {
        let detail = Detail::Finish {
            result: if published { "crash" } else { "conflict" },
            skip: "na",
            host: None,
            policy: None,
            low: low(),
        };
        record(tx, p, generation(p), Stamp::now(), detail);
    }
}

#[derive(Clone, Copy)]
struct Span {
    start: u64,
    end: u64,
    here: bool,
}

pub(super) struct Wait {
    issued: Option<u64>,
    primary: Option<Span>,
    lasting: Option<Span>,
    pub(super) missed: bool,
}

impl Wait {
    pub(super) fn begin() -> Self {
        let issued = sink().map(|_| crate::host::now_us());
        Self { issued, primary: None, lasting: None, missed: false }
    }

    pub(super) fn start(&self) -> Option<u64> {
        self.issued.map(|_| crate::host::now_us())
    }

    pub(super) fn end(&mut self, started: Option<u64>, here: bool) {
        if let Some(start) = started {
            self.primary = Some(Span { start, end: crate::host::now_us(), here });
        }
    }

    // Reuse the original elapsed time in full/lasting waits. Preserve
    // disjoint waits rather than charging bookkeeping between the two.
    pub(super) fn measured(&mut self, elapsed: std::time::Duration, here: bool) {
        if let Some(issued) = self.issued {
            let end = crate::host::now_us();
            let start = end.saturating_sub(elapsed.as_micros() as u64).max(issued);
            let span = Some(Span { start, end, here });
            if self.primary.is_some() {
                self.lasting = span;
            } else {
                self.primary = span;
            }
        }
    }

    pub(super) fn finish(self, p: &Pending, frame: u64, mode: &'static str, answer: Option<bool>) {
        if let Some(tx) = sink() {
            self.emit(tx, p, Stamp::at(frame), mode, answer);
        }
    }

    fn emit(self, tx: &Sink, p: &Pending, at: Stamp, mode: &'static str, answer: Option<bool>) {
        let Some(issued) = self.issued else { return };
        let primary = self.primary.unwrap_or(Span { start: at.us, end: at.us, here: false });
        let parts = 1 + u8::from(self.lasting.is_some());
        let emit = |part, span: Span| {
            let detail = Detail::Wait {
                issued, returned: at.us, span, part, parts, mode,
                ready: ready(answer), missed: self.missed,
            };
            record(tx, p, generation(p), Stamp { us: span.end, ..at }, detail);
        };
        emit(1, primary);
        if let Some(span) = self.lasting {
            emit(2, span);
        }
    }
}

// A counted drop for a bound key is not necessarily a missing pipeline.
// Only resolve the pipeline pointer in observation mode, on the recording thread.
pub(in crate::pipeline) fn dropped<'a>(get: impl FnOnce() -> &'a Pending, kind: &'static str) {
    if let Some(tx) = sink() {
        let p = get();
        let ready = ready(p.made.get().map(Option::is_some));
        record(tx, p, generation(p), Stamp::now(), Detail::Drop { kind, ready });
    }
}
