//! Temporary, mutually exclusive CPU5 probes. No scheduling decisions use them.
use std::cell::RefCell;
use std::sync::{Mutex, OnceLock, RwLock, RwLockReadGuard};
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode { Off, Upload, Cache }

fn parse(value: Option<&str>) -> Mode {
    match value {
        Some("upload") => Mode::Upload,
        Some("cache") => Mode::Cache,
        _ => Mode::Off,
    }
}

fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| {
        if crate::cardzones::times() {
            Mode::Off
        } else {
            parse(std::env::var("CPU5_DIAG_MODE").ok().as_deref())
        }
    })
}

#[derive(Clone, Copy)]
pub(crate) enum Stage { Mip, Texture, Objects, Batch, Signal, Sparse }

#[derive(Default)]
pub(crate) struct Counts {
    // Durations are disjoint, including sparse work inside the batch.
    ns: [u64; 6],
    submissions: u64,
    pub mip_ops: u64,
    mips: MipStats,
    pub event_uploads: u64,
    pub made: [u64; 2],
    pub allocation: [u64; 2],
    pub scanned: u64,
    pub unique: u64,
    pub sent: u64,
    pub sent_bytes: u64,
    pub copies: [u64; 8],
    pub signals: u64,
    pub sparse_calls: u64,
    pub maps: u64,
    pub unmaps: u64,
}

// Collected per nonempty mips_send during a late UPLOAD sample only. The
// texture search and the ResourceBarrier call are timed separately, never
// materialization, allocations, command-list submission or GPU execution.
const MIP_INDEX_THRESHOLD: usize = 96;
const MIP_SAMPLE_PERIOD: u64 = 64;

#[derive(Default)]
struct MipWork {
    calls: u64,
    items: u64, // Linear comparisons for lookups, transitions for barriers.
    samples: u64,
    ns: u64,
}

impl MipWork {
    #[inline]
    fn record(&mut self, items: usize, sample_ns: Option<u64>) {
        self.calls += 1;
        self.items += items as u64;
        if let Some(ns) = sample_ns {
            self.samples += 1;
            self.ns += ns;
        }
    }

    fn merge(&mut self, other: Self) {
        self.calls += other.calls;
        self.items += other.items;
        self.samples += other.samples;
        self.ns += other.ns;
    }
}

#[derive(Default)]
struct MipStats {
    batches: u64,
    unique_sum: u64,
    unique_max: u64,
    ge96: u64,
    lookup: MipWork,
    eligible: MipWork,
    barrier: MipWork,
}

impl MipStats {
    fn merge(&mut self, other: Self) {
        self.batches += other.batches;
        self.unique_sum += other.unique_sum;
        self.unique_max = self.unique_max.max(other.unique_max);
        self.ge96 += other.ge96;
        self.lookup.merge(other.lookup);
        self.eligible.merge(other.eligible);
        self.barrier.merge(other.barrier);
    }
}

// Rotate offsets so short batches aren't always timed at the first lookup.
// At most ceil(calls/64) sampled calls of each kind per batch. Timings are
// raw sample sums, not per-frame estimates or additions to mip_ms.
pub(crate) struct MipBatch(Option<(u64, MipStats)>);

impl MipBatch {
    pub(crate) fn begin(ops: usize) -> Self {
        let mut probe = Self(None);
        if ops != 0 {
            count(|c| {
                c.mip_ops += ops as u64;
                thread_local! { static PHASE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) }; }
                let phase = PHASE.with(|p| p.replace((p.get() + 17) % MIP_SAMPLE_PERIOD));
                probe.0 = Some((phase, MipStats::default()));
            });
        }
        probe
    }

    #[inline]
    pub(crate) fn lookup(&mut self, len: usize, search: impl FnOnce() -> Option<usize>) -> Option<usize> {
        let Some((phase, c)) = &mut self.0 else { return search() };
        let start = (c.lookup.calls % MIP_SAMPLE_PERIOD == *phase).then(Instant::now);
        let found = search();
        let ns = start.map(|s| s.elapsed().as_nanos() as u64);
        // Recover the comparison count without instrumenting the inner loop.
        let comparisons = found.map_or(len, |i| i + 1);
        c.lookup.record(comparisons, ns);
        // The lookup that *adds* the 96th distinct texture still scans a
        // short vector. Only subsequent lookups would use an index.
        if len >= MIP_INDEX_THRESHOLD {
            c.eligible.record(comparisons, ns);
        }
        found
    }

    #[inline]
    pub(crate) fn barrier(&mut self, transitions: usize, emit: impl FnOnce()) {
        let Some((phase, c)) = &mut self.0 else { return emit() };
        let start = (c.barrier.calls % MIP_SAMPLE_PERIOD == *phase).then(Instant::now);
        emit();
        c.barrier.record(transitions, start.map(|s| s.elapsed().as_nanos() as u64));
    }

    fn close(self, unique: usize) -> Option<MipStats> {
        let (_, mut c) = self.0?;
        c.batches = 1;
        c.unique_sum = unique as u64;
        c.unique_max = unique as u64;
        c.ge96 = u64::from(unique >= MIP_INDEX_THRESHOLD);
        Some(c)
    }

    pub(crate) fn finish(self, unique: usize) {
        if let Some(batch) = self.close(unique) {
            count(|c| c.mips.merge(batch));
        }
    }
}

struct Active {
    last: Instant,
    stage: Stage,
    counts: Counts,
}

impl Active {
    fn advance(&mut self, now: Instant, next: Stage) {
        self.counts.ns[self.stage as usize] += now.duration_since(self.last).as_nanos() as u64;
        self.last = now;
        self.stage = next;
    }
}

thread_local! {
    static ACTIVE: RefCell<Option<Active>> = const { RefCell::new(None) };
}

// Called once inside the existing submit lock. The same thread runs all
// stages, even when a different queue will execute the resulting copies.
pub(crate) fn begin(late: bool, at: Instant, batched: bool) {
    if late && mode() == Mode::Upload {
        ACTIVE.with(|a| a.replace(Some(Active {
            last: at,
            stage: if batched { Stage::Mip } else { Stage::Batch },
            counts: Counts { submissions: 1, ..Default::default() },
        })));
    }
}

#[inline]
fn active(f: impl FnOnce(&mut Active)) {
    if mode() == Mode::Upload {
        ACTIVE.with(|slot| {
            if let Some(sample) = slot.borrow_mut().as_mut() {
                f(sample);
            }
        });
    }
}

pub(crate) fn next(stage: Stage) {
    active(|sample| sample.advance(Instant::now(), stage));
}

pub(crate) fn count(f: impl FnOnce(&mut Counts)) {
    active(|sample| f(&mut sample.counts));
}

pub(crate) fn texture_created(bytes: u64) {
    active(|s| {
        let i = match s.stage {
            Stage::Mip => 0,
            Stage::Texture => 1,
            _ => return,
        };
        s.counts.made[i] += 1;
        s.counts.allocation[i] += bytes;
    });
}

pub(crate) fn finish(late: bool, at: Instant) -> Option<Counts> {
    if !late || mode() != Mode::Upload { return None; }
    let mut sample = ACTIVE.with(|slot| slot.take())?;
    sample.advance(at, Stage::Sparse);
    Some(sample.counts)
}

fn add<const N: usize>(to: &mut [u64; N], from: [u64; N]) {
    for (dst, n) in to.iter_mut().zip(from) {
        *dst += n;
    }
}

impl Counts {
    fn merge(&mut self, other: Self) {
        add(&mut self.ns, other.ns);
        add(&mut self.made, other.made);
        add(&mut self.allocation, other.allocation);
        add(&mut self.copies, other.copies);
        self.submissions += other.submissions;
        self.mip_ops += other.mip_ops;
        self.mips.merge(other.mips);
        self.event_uploads += other.event_uploads;
        self.scanned += other.scanned;
        self.unique += other.unique;
        self.sent += other.sent;
        self.sent_bytes += other.sent_bytes;
        self.signals += other.signals;
        self.sparse_calls += other.sparse_calls;
        self.maps += other.maps;
        self.unmaps += other.unmaps;
    }
}

static TOTAL: std::sync::LazyLock<Mutex<Counts>> = std::sync::LazyLock::new(Default::default);

// Only after releasing the host submission lock. Never log in its critical section.
pub(crate) fn publish(sample: Option<Counts>) {
    if let Some(sample) = sample {
        TOTAL.lock().unwrap_or_else(|e| e.into_inner()).merge(sample);
    }
}

pub(crate) fn uploading() -> bool {
    mode() == Mode::Upload
}

fn upload_report(frames: f64) {
    crate::next::upload_window(frames);
    let c = std::mem::take(&mut *TOTAL.lock().unwrap_or_else(|e| e.into_inner()));
    let [mip, texture, objects, batch, signal, sparse] = c.ns.map(|n| n as f64 / 1e6 / frames);
    let [heap, hb, object, ob, taken, tb, pieces, pb] = c.copies;
    tracing::info!(
        "cpu5 upload: frames={frames:.0} submissions={} mip_ms={mip:.4} texture_ms={texture:.4} objects_ms={objects:.4} batch_ms={batch:.4} signal_ms={signal:.4} sparse_ms={sparse:.4}",
        c.submissions
    );
    tracing::info!(
        "cpu5 work: frames={frames:.0} mip_ops={} event_uploads={} mip_made={} mip_alloc_b={} event_made={} event_alloc_b={} scanned={} unique={} sent={} sent_b={} heap={heap} heap_b={hb} object={object} object_b={ob} taken={taken} taken_b={tb} pieces={pieces} pieces_b={pb} signals={} sparse_calls={} maps={} unmaps={}",
        c.mip_ops, c.event_uploads, c.made[0], c.allocation[0], c.made[1], c.allocation[1],
        c.scanned, c.unique, c.sent, c.sent_bytes, c.signals, c.sparse_calls, c.maps, c.unmaps
    );
    let m = c.mips;
    tracing::info!(
        "cpu5 mip: frames={frames:.0} batches={} unique_sum={} unique_max={} ge96={} lookups={} comparisons={} eligible_lookups={} eligible_comparisons={} barrier_calls={} transitions={} lookup_samples={} lookup_ns={} eligible_samples={} eligible_ns={} barrier_samples={} barrier_ns={}",
        m.batches, m.unique_sum, m.unique_max, m.ge96,
        m.lookup.calls, m.lookup.items, m.eligible.calls, m.eligible.items,
        m.barrier.calls, m.barrier.items, m.lookup.samples, m.lookup.ns,
        m.eligible.samples, m.eligible.ns, m.barrier.samples, m.barrier.ns
    );
}

// Preserve the exact lookup and reset paths. A cache line is owned by
// one OS thread until process exit. The last slot aggregates overflow.
const SLOTS: usize = 64;
#[repr(align(64))]
struct Thread {
    tid: AtomicU32,
    hits: AtomicU64,
    tracks: Reads,
    shadows: Reads,
    resets: Reads,
    new_tracks: AtomicU64,
    new_shadows: AtomicU64,
}

struct Reads {
    calls: AtomicU64,
    samples: AtomicU64,
    ns: AtomicU64,
}

impl Reads {
    const fn new() -> Self {
        Self { calls: AtomicU64::new(0), samples: AtomicU64::new(0), ns: AtomicU64::new(0) }
    }

    fn read<'a, T>(&self, lock: &'a RwLock<T>) -> RwLockReadGuard<'a,T> {
        // First access and then one in 256. This measures acquisition
        // latency including clock overhead, not proven contention.
        let sample = self.calls.fetch_add(1, Relaxed) & 255 == 0;
        let start = sample.then(Instant::now);
        let guard = lock.read().unwrap_or_else(|e| e.into_inner());
        if let Some(start) = start {
            self.ns.fetch_add(start.elapsed().as_nanos() as u64, Relaxed);
            self.samples.fetch_add(1, Relaxed);
        }
        guard
    }

    fn take(&self) -> [u64;3] {
        [&self.calls, &self.samples, &self.ns].map(|v| v.swap(0, Relaxed))
    }
}

static THREADS: [Thread; SLOTS] = [const { Thread {
    tid: AtomicU32::new(0), hits: AtomicU64::new(0),
    tracks: Reads::new(), shadows: Reads::new(), resets: Reads::new(),
    new_tracks: AtomicU64::new(0), new_shadows: AtomicU64::new(0),
} }; SLOTS];

fn local() -> &'static Thread {
    thread_local! {
        static SLOT: &'static Thread = {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let i = NEXT.fetch_add(1, Relaxed).min(SLOTS-1);
            if i < SLOTS-1 {
                THREADS[i].tid.store(crate::host::thread_id(), Relaxed);
            }
            &THREADS[i]
        };
    }
    SLOT.with(|t| *t)
}

#[inline]
pub fn track_hit() {
    if mode() == Mode::Cache {
        local().hits.fetch_add(1, Relaxed);
    }
}

#[derive(Clone, Copy)]
pub enum Table { Track, Shadow, Reset }

pub fn read<T>(lock: &RwLock<T>, table: Table) -> RwLockReadGuard<'_,T> {
    if mode() != Mode::Cache {
        return lock.read().unwrap_or_else(|e| e.into_inner());
    }
    let t = local();
    match table {
        Table::Track => t.tracks.read(lock),
        Table::Shadow => t.shadows.read(lock),
        Table::Reset => t.resets.read(lock),
    }
}

pub fn inserted(table: Table) {
    if mode() == Mode::Cache {
        let counter = match table {
            Table::Track => &local().new_tracks,
            Table::Shadow => &local().new_shadows,
            Table::Reset => return,
        };
        counter.fetch_add(1, Relaxed);
    }
}

fn cache_report(frames: f64) {
    for (slot, t) in THREADS.iter().enumerate() {
        let tid = t.tid.load(Relaxed);
        if tid == 0 && slot != SLOTS-1 { continue; }
        let [hits, new_tracks, new_shadows] = [&t.hits, &t.new_tracks, &t.new_shadows].map(|v| v.swap(0,Relaxed));
        let [miss, ts, tn] = t.tracks.take();
        let [shadow, ss, sn] = t.shadows.take();
        let [reset, rs, rn] = t.resets.take();
        if hits | miss | shadow | reset | ts | ss | rs | tn | sn | rn | new_tracks | new_shadows != 0 {
            tracing::info!(
                "cpu5 cache: frames={frames:.0} tid={tid} slot={slot} hits={hits} misses={miss} inserted={new_tracks} samples={ts} read_ns={tn} shadow={shadow} shadow_new={new_shadows} shadow_samples={ss} shadow_ns={sn} resets={reset} reset_samples={rs} reset_ns={rn}"
            );
        }
    }
}

pub(crate) fn report(frames: f64) {
    if frames <= 0.0 { return; }
    match mode() {
        Mode::Off => (),
        Mode::Upload => upload_report(frames),
        Mode::Cache => {
            tracing::info!("cpu5 cache window: frames={frames:.0}");
            cache_report(frames);
        }
    }
}

pub(crate) fn copies(values: [u64; 8]) {
    count(|c| add(&mut c.copies, values));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn mip_threshold_counts_later_lookups_not_the_insertion() {
        let mut window = MipStats::default();
        for unique in [0, 95, 96, 97] {
            let mut batch = MipBatch(Some((0, MipStats::default())));
            for n in 0..unique {
                assert_eq!(batch.lookup(n, || None), None);
            }
            // A failed materialization still does a lookup but adds no texture.
            if unique == 0 {
                assert_eq!(batch.lookup(0, || None), None);
            }
            let sample = batch.close(unique).unwrap();
            assert_eq!(sample.ge96, u64::from(unique >= 96));
            assert_eq!(sample.eligible.calls, u64::from(unique > 96));
            assert_eq!(sample.eligible.items, if unique > 96 { 96 } else { 0 });
            window.merge(sample);
        }
        assert_eq!((window.batches, window.ge96, window.unique_sum, window.unique_max), (4, 2, 288, 97));
        assert_eq!((window.lookup.calls, window.eligible.calls), (289, 1));
        assert_eq!(window.lookup.items, (94*95 + 95*96 + 96*97) / 2);
        assert_eq!(std::mem::take(&mut window).unique_max, 97);
        assert_eq!(window.batches, 0);
    }

    #[test]
    fn mip_sampling_is_bounded_and_never_replays_work() {
        let mut calls = 0;
        let mut barriers = 0;
        let mut window = MipStats::default();
        for phase in 0..MIP_SAMPLE_PERIOD {
            let mut batch = MipBatch(Some((phase, MipStats::default())));
            for i in 0..129 {
                let index = batch.lookup(96, || { calls += 1; Some(i % 96) });
                assert_eq!(index, Some(i % 96));
                batch.barrier(2, || barriers += 1);
            }
            let sample = batch.close(96).unwrap();
            assert!(sample.lookup.samples <= 3 && sample.barrier.samples <= 3);
            assert_eq!(sample.lookup.samples, sample.eligible.samples);
            assert_eq!(sample.lookup.ns, sample.eligible.ns);
            assert_eq!(sample.eligible.items, (96*97 + 33*34) / 2);
            window.merge(sample);
        }
        assert_eq!((calls, barriers), (129*64, 129*64));
        assert_eq!((window.lookup.samples, window.barrier.samples), (129, 129));
        assert_eq!((window.barrier.calls, window.barrier.items), (129*64, 129*64*2));
        let mut off = MipBatch(None);
        assert_eq!(off.lookup(96, || Some(2)), Some(2));
        off.barrier(1, || barriers += 1);
        assert_eq!(barriers, 129*64 + 1);
        assert!(off.close(96).is_none());
        assert!(MipBatch::begin(0).close(0).is_none());
    }

    #[test]
    fn unknown_or_combined_modes_are_off() {
        for m in [None, Some("1"), Some("upload,cache"), Some("UPLOAD"),Some("control")] {
            assert_eq!(parse(m),Mode::Off);
        }
        assert_eq!(parse(Some("cache")),Mode::Cache);
        assert_eq!(parse(Some("upload")),Mode::Upload);
    }

    #[test]
    fn stage_partitions_cover_both_batch_paths_and_nested_sparse_once() {
        for batch in [true,false] {
            let start = Instant::now();
            let mut a = Active { last:start, stage:if batch { Stage::Mip } else { Stage::Batch }, counts:Counts::default() };
            let mut t=0;
            let mut advance=|stage| {
                t+=375;
                a.advance(start+Duration::from_nanos(t),stage);
            };
            if !batch { advance(Stage::Sparse); advance(Stage::Batch); advance(Stage::Mip); }
            advance(Stage::Texture);
            advance(Stage::Objects);
            advance(Stage::Batch);
            if batch { advance(Stage::Sparse); advance(Stage::Batch); }
            advance(Stage::Signal);
            advance(Stage::Sparse);
            advance(Stage::Sparse);
            assert_eq!(a.counts.ns,[375,375,375,if batch {750} else {1125},375,750]);
            assert_eq!(a.counts.ns.iter().sum::<u64>(),t);
        }
    }

    #[test]
    fn read_sampling_survives_window_reset_and_preserves_the_lock() {
        let r=Reads::new();
        let lock=RwLock::new(7);
        for _ in 0..256 {
            let held=r.read(&lock);
            assert_eq!(*held,7);
            assert!(lock.try_write().is_err());
        }
        assert_eq!(r.take()[..2],[256,1]);
        assert_eq!(r.take(),[0,0,0]);
        *lock.write().unwrap()=9;
        assert_eq!(*r.read(&lock),9);
        assert_eq!(r.take()[..2],[1,1]);
    }

    #[test]
    fn mode_isolates_real_hooks_and_preserves_counts() {
        let emit = std::env::var_os("CPU5_TEST_LOG").is_some();
        if emit { cinder_core::logging::init(); }
        let start = Instant::now();
        begin(false, start, true);
        assert!(finish(false,start).is_none());
        begin(true,start,true);
        let mut mip = MipBatch::begin(3);
        assert_eq!(mip.lookup(0, || None), None);
        assert_eq!(mip.lookup(1, || Some(0)), Some(0));
        assert_eq!(mip.lookup(1, || None), None);
        mip.barrier(2, || {});
        mip.finish(2);
        texture_created(900);
        next(Stage::Texture);
        texture_created(256);
        copies([1,2,3,4,5,6,7,8]);
        copies([0,4,0,0,0,0,0,0]);
        count(|c| { c.signals+=1;c.maps+=4; });
        let end=Instant::now();
        let sample=finish(true,end);
        assert!(finish(true,end).is_none());
        let lock=RwLock::new(12);
        assert_eq!(*read(&lock,Table::Track),12);
        track_hit();
        match mode() {
            Mode::Upload => {
                let mut c = Counts::default();
                c.merge(sample.unwrap());
                assert_eq!(c.ns.iter().sum::<u64>(),(end-start).as_nanos() as u64);
                assert_eq!(c.copies,[1,6,3,4,5,6,7,8]);
                assert_eq!(c.made,[1,1]);
                assert_eq!((c.mip_ops, c.mips.batches, c.mips.unique_sum), (3, 1, 2));
                assert_eq!((c.mips.lookup.calls, c.mips.lookup.items), (3, 2));
                assert_eq!((c.mips.barrier.calls, c.mips.barrier.items), (1, 2));
                assert_eq!(c.allocation,[900,256]);
                assert_eq!((c.signals, c.maps, c.submissions), (1, 4, 1));
                publish(Some(c));
            }
            Mode::Cache => {
                assert!(sample.is_none());
                assert_eq!(local().hits.load(Relaxed),1);
                assert_eq!(local().tracks.calls.load(Relaxed), 1);
                assert_eq!(local().tracks.samples.load(Relaxed), 1);
            }
            Mode::Off => assert!(sample.is_none()),
        }
        if emit { report(1.0); }
    }
}
