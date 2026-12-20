//! Helpers for the heap buffer views pass (`crate::draw`'s `heap_buffers`).
//!
//! Ported from `vodka-rdna` v1.4.1-pre.4 (`VGLALALA/vodka-rdna`).
//!
//! The pass runs once a frame under one lock, and every other thread that
//! records a draw with a shader that picks buffers from the heap by index
//! waits for it. When the title writes thousands of buffer views at once
//! (a weapon raised: its model and the arms'), the pass makes each of them
//! in turn: [`premake`] remakes bursts of 64+ slots ahead of the loop on
//! persistent helper threads alongside the pass's own thread.
//!
//! `CINDER_HEAP_PASS_HELPERS=0` turns it off; a number sets the thread count.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

/// Below this many named slots the pass makes them itself.
pub(crate) const MIN_SLOTS: usize = 64;
/// Slots a thread takes at a time.
const CHUNK: usize = 8;

/// One pass's slots to make, for the helpers and the pass's thread.
struct Job {
    /// `*const crate::descriptor::Heap` (or test context A), kept live until
    /// [`premake_with`] returns, which happens only after `closed` is set under
    /// `Pool::lock` and `active_workers` reaches zero.
    heap: usize,
    /// `*const crate::descriptor::host::HostHeap` (or test context B), same lifetime.
    host: usize,
    /// Work callback invoked for each claimed slot index.
    run: unsafe fn(usize, usize, u32),
    slots: Box<[u32]>,
    /// The next slot not yet taken.
    next: AtomicUsize,
    /// Slots made (or passed over): the job is over at `slots.len()`.
    done: AtomicUsize,
    /// Helper threads that have claimed this job under `Pool::lock` and have
    /// not yet exited [`Job::work`].
    active_workers: AtomicUsize,
    /// Set under `Pool::lock` when the caller withdraws this job so no new
    /// helper can join afterwards.
    closed: AtomicBool,
}

impl Job {
    /// Takes chunks and makes their slots until none is left.
    fn work(&self) {
        loop {
            let start = self.next.fetch_add(CHUNK, Ordering::AcqRel);
            if start >= self.slots.len() {
                return;
            }
            let end = (start + CHUNK).min(self.slots.len());
            for &index in &self.slots[start..end] {
                // SAFETY: caller keeps both pointees alive until `closed` is set
                // and all helpers in `active_workers` have exited `work`, and we
                // only invoke `run` after claiming an in-bounds chunk.
                unsafe { (self.run)(self.heap, self.host, index) };
            }
            self.done.fetch_add(end - start, Ordering::AcqRel);
        }
    }
}

/// Decrements `active_workers` on scope exit (normal return or unwind) and
/// notifies `Pool::finished` when the last helper leaves the job.
struct WorkerGuard<'a> {
    pool: &'a Pool,
    job: Arc<Job>,
}

impl Drop for WorkerGuard<'_> {
    fn drop(&mut self) {
        if self.job.active_workers.fetch_sub(1, Ordering::AcqRel) == 1 {
            let _g = self.pool.lock.lock().unwrap_or_else(|e| e.into_inner());
            self.pool.finished.notify_all();
        }
    }
}

/// Withdraws `job` from `pool` and blocks until every joined helper has left
/// `Job::work`, preserving borrow soundness on both normal return and unwind.
struct CallerGuard<'a> {
    pool: &'a Pool,
    job: Arc<Job>,
}

impl Drop for CallerGuard<'_> {
    fn drop(&mut self) {
        let mut g = self.pool.lock.lock().unwrap_or_else(|e| e.into_inner());
        self.job.closed.store(true, Ordering::Release);
        if g.as_ref().is_some_and(|cur| Arc::ptr_eq(cur, &self.job)) {
            *g = None;
        }
        while self.job.active_workers.load(Ordering::Acquire) > 0 {
            g = self
                .pool
                .finished
                .wait_timeout(g, std::time::Duration::from_millis(2))
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
}

unsafe fn mirror_slot(heap: usize, host: usize, index: u32) {
    // SAFETY: called only while `premake` holds live `&Heap` and `&HostHeap`
    // references and keeps them alive until all helpers exit `Job::work`.
    let (heap, host) = unsafe {
        (
            &*(heap as *const crate::descriptor::Heap),
            &*(host as *const crate::descriptor::host::HostHeap),
        )
    };
    if !host.buffer_slot_held(index)
        && let Some(handle) = heap.handle(index)
    {
        host.mirror(index, handle, true);
    }
}

struct Pool {
    lock: Mutex<Option<Arc<Job>>>,
    /// A job was put up.
    posted: Condvar,
    /// The last active helper left a job.
    finished: Condvar,
    threads: usize,
}

impl Pool {
    fn new(threads: usize) -> Self {
        Self {
            lock: Mutex::new(None),
            posted: Condvar::new(),
            finished: Condvar::new(),
            threads,
        }
    }

    fn take_job(&self) -> Arc<Job> {
        let mut g = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(job) = g.as_ref()
                && !job.closed.load(Ordering::Acquire)
                && job.next.load(Ordering::Acquire) < job.slots.len()
            {
                // Register participation while still holding `pool.lock` so
                // `CallerGuard::drop` cannot observe 0 and return before this
                // helper finishes exiting `Job::work`.
                job.active_workers.fetch_add(1, Ordering::AcqRel);
                return job.clone();
            }
            g = self.posted.wait(g).unwrap_or_else(|e| e.into_inner());
        }
    }
}

fn helpers_for(asked: Option<&str>, cpus: usize) -> usize {
    match asked.map(str::trim) {
        Some(v) if matches!(v.to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no") => 0,
        Some(n) if n.parse::<usize>().is_ok() => n.parse::<usize>().unwrap_or(0).min(16),
        _ => (cpus / 2).clamp(2, 6),
    }
}

fn helpers() -> usize {
    static N: OnceLock<usize> = OnceLock::new();
    *N.get_or_init(|| {
        let asked = std::env::var("CINDER_HEAP_PASS_HELPERS").ok();
        let cpus = cinder_core::processors::logical();
        helpers_for(asked.as_deref(), cpus)
    })
}

fn pool() -> &'static Pool {
    static POOL: OnceLock<Pool> = OnceLock::new();
    POOL.get_or_init(|| {
        let threads = helpers();
        tracing::info!(threads, "heap buffer views pass: helper threads (CINDER_HEAP_PASS_HELPERS)");
        Pool::new(threads)
    })
}

fn start_helpers() {
    static STARTED: OnceLock<()> = OnceLock::new();
    STARTED.get_or_init(|| {
        for n in 0..pool().threads {
            let spawned = std::thread::Builder::new()
                .name(format!("heap pass helper {n}"))
                .spawn(|| {
                    cinder_tracy::thread_name("heap pass helper");
                    let pool = pool();
                    loop {
                        let job = pool.take_job();
                        let _guard = WorkerGuard { pool, job: job.clone() };
                        let _zone = cinder_tracy::zone!("heap pass helper: make slots");
                        job.work();
                    }
                });
            if let Err(e) = spawned {
                tracing::warn!(error = %e, "heap buffer views pass: a helper thread could not start");
            }
        }
    });
}

/// Posts `slots` to `pool`, helps process them on this thread, and blocks via
/// [`CallerGuard`] until the job is withdrawn and every helper that joined has
/// exited [`Job::work`].
///
/// # Safety
/// `heap` and `host` must remain valid for concurrent calls to `run(heap, host, slot)`
/// for the duration of this function call.
unsafe fn premake_with(
    pool: &Pool,
    heap: usize,
    host: usize,
    slots: &[u32],
    run: unsafe fn(usize, usize, u32),
) {
    let job = Arc::new(Job {
        heap,
        host,
        run,
        slots: slots.into(),
        next: AtomicUsize::new(0),
        done: AtomicUsize::new(0),
        active_workers: AtomicUsize::new(0),
        closed: AtomicBool::new(false),
    });
    let _caller = CallerGuard {
        pool,
        job: job.clone(),
    };
    {
        let mut g = pool.lock.lock().unwrap_or_else(|e| e.into_inner());
        *g = Some(job.clone());
        pool.posted.notify_all();
    }
    job.work();
}

/// Makes the buffer views of `slots` of `host` (the host side of `heap`)
/// on the helpers and this thread, and returns once all are made and every
/// participating helper has left the job.
pub(crate) fn premake(
    heap: &crate::descriptor::Heap,
    host: &crate::descriptor::host::HostHeap,
    slots: &[u32],
) {
    if slots.len() < MIN_SLOTS || helpers() == 0 {
        return;
    }
    let _zone = cinder_tracy::zone!("draw: heap pass premake", "{} slots", slots.len());
    start_helpers();
    let pool = pool();
    // SAFETY: `heap` and `host` are shared references that stay live across the
    // entire `premake_with` call, and `CallerGuard` ensures no helper can access
    // them after `premake_with` returns.
    unsafe {
        premake_with(
            pool,
            std::ptr::from_ref(heap) as usize,
            std::ptr::from_ref(host) as usize,
            slots,
            mirror_slot,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helper_count_parses_off_explicit_and_default() {
        assert_eq!(helpers_for(None, 12), 6);
        assert_eq!(helpers_for(None, 4), 2);
        assert_eq!(helpers_for(None, 32), 6);
        assert_eq!(helpers_for(Some("0"), 12), 0);
        assert_eq!(helpers_for(Some("off"), 12), 0);
        assert_eq!(helpers_for(Some("3"), 12), 3);
        assert_eq!(helpers_for(Some("99"), 12), 16);
    }

    #[test]
    fn delayed_helper_blocks_premake_return_until_worker_exits() {
        use std::sync::Barrier;
        use std::time::{Duration, Instant};

        struct Target {
            alive: AtomicBool,
            visited: AtomicUsize,
        }

        unsafe fn visit(a: usize, b: usize, _slot: u32) {
            let ta = unsafe { &*(a as *const Target) };
            let tb = unsafe { &*(b as *const Target) };
            assert!(ta.alive.load(Ordering::Acquire), "target A dropped while helper active");
            assert!(tb.alive.load(Ordering::Acquire), "target B dropped while helper active");
            ta.visited.fetch_add(1, Ordering::Relaxed);
            tb.visited.fetch_add(1, Ordering::Relaxed);
        }

        let pool = Arc::new(Pool::new(1));
        let taken = Arc::new(Barrier::new(2));
        let helper_done = Arc::new(AtomicBool::new(false));
        let helper_pool = pool.clone();
        let helper_taken = taken.clone();
        let helper_done_flag = helper_done.clone();

        let helper = std::thread::spawn(move || {
            let job = helper_pool.take_job();
            let _guard = WorkerGuard {
                pool: &helper_pool,
                job: job.clone(),
            };
            // Signal caller that we have cloned the job, then sleep so the
            // caller finishes every slot before we even enter `job.work()`.
            helper_taken.wait();
            std::thread::sleep(Duration::from_millis(60));
            job.work();
            helper_done_flag.store(true, Ordering::Release);
        });

        let a = Box::new(Target {
            alive: AtomicBool::new(true),
            visited: AtomicUsize::new(0),
        });
        let b = Box::new(Target {
            alive: AtomicBool::new(true),
            visited: AtomicUsize::new(0),
        });
        let slots: Vec<u32> = (0..MIN_SLOTS as u32).collect();

        // Post job on a short-lived scope so we can synchronize the helper
        // taking the job before main finishes all slots.
        let started = Instant::now();
        let job = Arc::new(Job {
            heap: std::ptr::from_ref(&*a) as usize,
            host: std::ptr::from_ref(&*b) as usize,
            run: visit,
            slots: slots.into_boxed_slice(),
            next: AtomicUsize::new(0),
            done: AtomicUsize::new(0),
            active_workers: AtomicUsize::new(0),
            closed: AtomicBool::new(false),
        });
        {
            let _caller = CallerGuard {
                pool: &pool,
                job: job.clone(),
            };
            {
                let mut g = pool.lock.lock().unwrap_or_else(|e| e.into_inner());
                *g = Some(job.clone());
                pool.posted.notify_all();
            }
            // Wait until helper has claimed participation, then finish all slots
            // immediately on this thread while helper is sleeping.
            taken.wait();
            job.work();
            assert_eq!(job.done.load(Ordering::Acquire), MIN_SLOTS);
            // CallerGuard::drop must block here until helper finishes sleeping and exits.
        }
        assert!(helper_done.load(Ordering::Acquire), "premake returned before delayed helper exited");
        assert!(started.elapsed() >= Duration::from_millis(50));
        // Now safe to mark dead and drop both targets.
        a.alive.store(false, Ordering::Release);
        b.alive.store(false, Ordering::Release);
        assert_eq!(a.visited.load(Ordering::Relaxed), MIN_SLOTS);
        assert_eq!(b.visited.load(Ordering::Relaxed), MIN_SLOTS);
        drop(a);
        drop(b);
        helper.join().unwrap();
    }

    #[test]
    fn panicking_helper_still_releases_caller_without_deadlock() {
        use std::sync::Barrier;

        unsafe fn boom(_a: usize, _b: usize, _slot: u32) {
            panic!("simulated helper failure");
        }

        let pool = Arc::new(Pool::new(1));
        let taken = Arc::new(Barrier::new(2));
        let helper_pool = pool.clone();
        let helper_taken = taken.clone();

        let helper = std::thread::spawn(move || {
            let job = helper_pool.take_job();
            let _guard = WorkerGuard {
                pool: &helper_pool,
                job: job.clone(),
            };
            helper_taken.wait();
            job.work();
        });

        let slots: Vec<u32> = (0..MIN_SLOTS as u32).collect();
        let job = Arc::new(Job {
            heap: 0,
            host: 0,
            run: boom,
            slots: slots.into_boxed_slice(),
            next: AtomicUsize::new(0),
            done: AtomicUsize::new(0),
            active_workers: AtomicUsize::new(0),
            closed: AtomicBool::new(false),
        });
        {
            let _caller = CallerGuard {
                pool: &pool,
                job: job.clone(),
            };
            {
                let mut g = pool.lock.lock().unwrap_or_else(|e| e.into_inner());
                *g = Some(job.clone());
                pool.posted.notify_all();
            }
            taken.wait();
            // Even without main running `job.work()`, once the panicking helper
            // unwinds its `WorkerGuard`, `CallerGuard::drop` must unblock.
        }
        assert!(helper.join().is_err());
    }
}
