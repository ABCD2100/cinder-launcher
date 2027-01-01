//! LarpCity 5e49110efe / Snap (GPL-3.0-or-later).
//! Opt-in awake-worker limit on small processors. Always watch both pools:
//! a worker may block inside a job while remaining marked awake. Release
//! the cap on stalled work, including work in a pool this one helps.

use std::ffi::OsStr;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering, fence};
use std::thread::Thread;
use std::time::{Duration, Instant};

use cinder_game::hooks::Function;

#[derive(Debug, Clone, Copy)]
struct JobPools {
    pub wake: Function,
    /// Pointer to the first of its rings, one for each priority.
    pub rings: usize,
    /// The pool's number (u32).
    pub id: usize,
    /// How many workers it has (u32).
    pub workers: usize,
    /// The index of its last ring (i32); below 0 without any.
    pub top: usize,
    /// 0 once the workers are to end (u32).
    pub running: usize,
    /// Pointer to the pool its workers help, or null (the other pool).
    pub helps: usize,
    /// The bytes of a ring.
    pub ring: usize,
    /// In a ring, how many jobs were put in and how many were taken (u32 each,
    /// they wrap). It is empty where the two are equal.
    pub put: usize,
    pub taken: usize,
}

const FIELDS: JobPools = JobPools {
    // push r14; push rsi; push rdi; push rbp; push rbx; sub rsp, 20h.
    wake: Function {
        rva: 0x4DA_4240,
        entry: &[0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x20],
        rip_relative: &[],
    },
    rings: 0x8,
    id: 0x10,
    workers: 0x14,
    top: 0x18,
    running: 0x20,
    helps: 0x30,
    ring: 0x6008,
    put: 0,
    taken: 4,
};

// These naturally aligned fields are concurrently updated by the title.
// Use atomic loads, including for the indices observed after publication.
mod foreign {
    use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
    pub(super) unsafe fn dword(at: usize) -> u32 {
        // SAFETY: the caller guarantees this is an aligned live pool field.
        unsafe { (&*(at as *const AtomicU32)).load(Ordering::Relaxed) }
    }
    pub(super) unsafe fn qword(at: usize) -> u64 {
        // SAFETY: the caller guarantees this is an aligned live pool pointer.
        unsafe { (&*(at as *const AtomicU64)).load(Ordering::Relaxed) }
    }
}

const SWITCH: &str = "CINDER_JOB_WORKER_CAP";

/// Between two looks at a pool in which a job waits.
const LOOK: Duration = Duration::from_millis(1);
/// So long no job of a pool may be taken while one waits there.
const STILL: Duration = Duration::from_millis(3);
/// So long the last job of a queue may wait while others are taken. One put in
/// behind it can wait for up to twice as long.
const LONGEST: Duration = Duration::from_millis(40);
/// More workers than a pool has. A larger number is not a count of them.
const WORKERS_MOST: u32 = 64;
/// The most rings looked at. A pool with more has no limit.
const RINGS_MOST: usize = 16;

/// The title's function as it was.
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static CAP: OnceLock<Cap> = OnceLock::new();

type Wake = unsafe extern "system" fn(*mut u8, i32);

struct Cap {
    fields: JobPools,
    /// By the pool's number.
    pools: [Pool; 2],
    /// The thread that runs [`watch`].
    watcher: Thread,
}

/// What is kept of one of the title's pools.
#[repr(align(64))]
struct Pool {
    /// The most workers awake; 0: as many as the title asks for.
    most: u32,
    /// Its address, from the first request on.
    at: AtomicUsize,
    /// A request came since the last look.
    asked: AtomicBool,
}

impl Pool {
    fn new(most: u32) -> Self {
        Self {
            most,
            at: AtomicUsize::new(0),
            asked: AtomicBool::new(false),
        }
    }

    /// Whether the pool with this number is the one at `at`. The first one that
    /// `fits` is.
    fn is(&self, at: usize, fits: impl FnOnce() -> bool) -> bool {
        // Relaxed: the look reads it behind `asked`, which is set after it.
        match self.at.load(Ordering::Relaxed) {
            0 => {
                fits()
                    && match self
                        .at
                        .compare_exchange(0, at, Ordering::Relaxed, Ordering::Relaxed)
                    {
                        Ok(_) => true,
                        Err(first) => first == at,
                    }
            }
            first => first == at,
        }
    }

    /// Has the pool looked at. `rouse` runs if no request came since the last look.
    fn ask(&self, rouse: impl FnOnce()) {
        // SeqCst, with the exchange in `Cap::look`: this thread moved the put
        // index of a ring and then reads `asked`; the other clears `asked` and
        // then reads the rings. One of the two sees what the other wrote.
        fence(Ordering::SeqCst);
        if !self.asked.load(Ordering::Relaxed) && !self.asked.swap(true, Ordering::SeqCst) {
            rouse();
        }
    }
}

/// How many jobs were put into a ring and taken from it. Both wrap.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Ring {
    put: u32,
    taken: u32,
}

/// The rings of a pool, by priority. Those it does not have are empty.
type Rings = [Ring; RINGS_MOST];

/// What the thread knows of a pool in which jobs wait.
#[derive(Clone, Copy)]
struct Held {
    /// What was taken from each ring, at the last look.
    taken: [u32; RINGS_MOST],
    /// When that was last seen to change.
    moved: Instant,
    /// For each ring its put index at an earlier look, and when that was. The
    /// jobs before it are not all taken yet.
    marks: [(u32, Instant); RINGS_MOST],
}

impl Held {
    fn new(rings: &Rings, now: Instant) -> Self {
        Self {
            taken: rings.map(|ring| ring.taken),
            moved: now,
            marks: rings.map(|ring| (ring.put, now)),
        }
    }

    /// Whether a job of `rings` waits too long.
    fn too_long(&mut self, rings: &Rings, now: Instant) -> bool {
        let taken = rings.map(|ring| ring.taken);
        if taken != self.taken {
            (self.taken, self.moved) = (taken, now);
        }
        let mut too_long = now.duration_since(self.moved) >= STILL;
        for (ring, mark) in rings.iter().zip(&mut self.marks) {
            // Signed: the indices wrap.
            if ring.taken.wrapping_sub(mark.0) as i32 >= 0 {
                *mark = (ring.put, now);
            }
            too_long |= now.duration_since(mark.1) >= LONGEST;
        }
        too_long
    }
}

#[derive(Clone, Copy, Default)]
struct Watch {
    /// For the pool and for the one it helps; `None`: no job waits there. Apart,
    /// as jobs taken in one say nothing of the other.
    held: [Option<Held>; 2],
    /// How often all workers were woken.
    gave_way: u64,
    /// The log has the pool's line.
    said: bool,
}

impl Watch {
    /// `queues` are the rings of the pool and of the one it helps at `now`.
    /// Whether all workers are to be woken.
    fn gives_way(&mut self, queues: &[Rings; 2], now: Instant) -> bool {
        let mut gives_way = false;
        for (held, rings) in self.held.iter_mut().zip(queues) {
            if rings.iter().all(|ring| ring.put == ring.taken) {
                *held = None;
            } else {
                gives_way |= held
                    .get_or_insert_with(|| Held::new(rings, now))
                    .too_long(rings, now);
            }
        }
        if gives_way {
            for (held, rings) in self.held.iter_mut().zip(queues) {
                *held = held.map(|_| Held::new(rings, now));
            }
            self.gave_way += 1;
        }
        gives_way
    }

    fn waits(&self) -> bool {
        self.held.iter().any(Option::is_some)
    }
}

impl Cap {
    /// The rings of the pool at `at`; `None` if they are not as expected.
    ///
    /// # Safety
    /// A pool of the title's is at `at`.
    unsafe fn rings(&self, at: usize) -> Option<Rings> {
        let f = &self.fields;
        // SAFETY: by contract; both are written as the pool is made.
        let (first, top) = unsafe {
            (
                foreign::qword(at + f.rings) as usize,
                foreign::dword(at + f.top) as i32,
            )
        };
        let mut rings = Rings::default();
        if top < 0 {
            return Some(rings);
        }
        if first == 0 || first & 3 != 0 {
            return None;
        }
        for (i, ring) in rings.get_mut(..=top as usize)?.iter_mut().enumerate() {
            let at = first + i * f.ring;
            // The taken ones first: a job taken in between seems to wait, and
            // none that waits is overlooked.
            // SAFETY: `top` is the index of the last ring, so this one is there
            // as long as the pool; other threads change the two meanwhile.
            unsafe {
                ring.taken = foreign::dword(at + f.taken);
                ring.put = foreign::dword(at + f.put);
            }
        }
        Some(rings)
    }

    /// Where its workers look for jobs: its own rings, and those of the pool
    /// they help. `None` if they are not as expected.
    ///
    /// # Safety
    /// A pool of the title's is at `at`.
    unsafe fn queues(&self, at: usize) -> Option<[Rings; 2]> {
        // SAFETY: by contract.
        let helped = unsafe { foreign::qword(at + self.fields.helps) } as usize;
        if helped & 7 != 0 {
            return None;
        }
        // SAFETY: by contract; the pool it helps is one as well.
        unsafe {
            Some([
                self.rings(at)?,
                if helped == 0 {
                    Rings::default()
                } else {
                    self.rings(helped)?
                },
            ])
        }
    }

    /// The number to ask the title's function for in place of `asked`.
    ///
    /// # Safety
    /// `pool` is null or what the title gives that function.
    unsafe fn given(&self, pool: usize, asked: i32) -> i32 {
        if pool == 0 || pool & 7 != 0 || asked <= 0 {
            return asked;
        }
        // SAFETY: by contract; both are written as the pool is made.
        let (id, workers) = unsafe {
            (
                foreign::dword(pool + self.fields.id),
                foreign::dword(pool + self.fields.workers),
            )
        };
        let Some(ours) = self.pools.get(id as usize) else {
            return asked;
        };
        if ours.most == 0 || workers <= ours.most || workers > WORKERS_MOST {
            return asked;
        }
        // SAFETY: by contract.
        if !ours.is(pool, || unsafe { self.queues(pool) }.is_some()) {
            return asked;
        }
        // Not only where the number is lowered: it has the jobs of this pool
        // alone, and a worker can be in one of the pool it helps.
        ours.ask(|| self.watcher.unpark());
        // (`most` is below WORKERS_MOST here.)
        asked.min(ours.most as i32)
    }

    /// One look at the pools asked for or with jobs that wait. Has `wake` wake
    /// all workers of one that needs it. Whether to look again in a while.
    fn look(&self, watches: &mut [Watch; 2], now: Instant, wake: impl Fn(usize, i32)) -> bool {
        let mut again = false;
        for (id, (pool, watch)) in self.pools.iter().zip(watches).enumerate() {
            // SeqCst: see `Pool::ask`.
            if !pool.asked.swap(false, Ordering::SeqCst) && !watch.waits() {
                continue;
            }
            let at = pool.at.load(Ordering::Relaxed);
            // SAFETY: a request came for the pool, so its address is there; the
            // title keeps its pools until it ends.
            let (running, workers) = unsafe {
                (
                    foreign::dword(at + self.fields.running),
                    foreign::dword(at + self.fields.workers),
                )
            };
            if running == 0 {
                // Its workers are to end.
                watch.held = [None; 2];
                continue;
            }
            // SAFETY: as above.
            let queues = unsafe { self.queues(at) };
            // Only a pool that is as expected comes here: without this line
            // the limit does nothing.
            if !std::mem::replace(&mut watch.said, true) {
                tracing::info!(
                    "job workers: pool {id} has {workers}, of which at most {} are awake ({SWITCH})",
                    pool.most
                );
            }
            let gives_way = match queues {
                Some(queues) => watch.gives_way(&queues, now),
                // They were as expected at the first request. What cannot be
                // looked at has no limit.
                None => {
                    watch.held = [None; 2];
                    watch.gave_way += 1;
                    true
                }
            };
            if gives_way {
                wake(at, workers as i32);
                if watch.gave_way.is_power_of_two() {
                    tracing::info!(
                        "job workers: jobs of pool {id} waited too long with {} workers allowed; all {workers} were \
                         woken, {} times so far ({SWITCH})",
                        pool.most,
                        watch.gave_way
                    );
                }
            }
            again |= watch.waits();
        }
        again
    }
}

fn original() -> Wake {
    // SAFETY: the function as it was, stored before anything gets here.
    unsafe { std::mem::transmute::<usize, Wake>(ORIGINAL.load(Ordering::Acquire)) }
}

/// In place of the title's function that wakes the workers of `pool` until
/// `asked` are awake.
unsafe extern "system" fn wake(pool: *mut u8, asked: i32) {
    // SAFETY: the arguments are the title's.
    let given = CAP
        .get()
        .filter(|_| !STOP.load(Ordering::Acquire))
        .map_or(asked, |cap| unsafe { cap.given(pool as usize, asked) });
    // SAFETY: as the title called it, with no larger number.
    unsafe { original()(pool, given) };
}

/// The thread that lets the limit give way. It sleeps while no job waits.
fn watch() {
    // SAFETY: a pool a request came for, not told to end at this look, and the
    // number of its workers. The function may run on any thread.
    let all = |pool: usize, workers: i32| unsafe { original()(pool as *mut u8, workers) };
    let mut watches = [Watch::default(); 2];
    while !STOP.load(Ordering::Acquire) {
        // A request between the look and `park` ends that at once.
        if CAP
            .get()
            .is_some_and(|cap| cap.look(&mut watches, Instant::now(), all))
        {
            std::thread::sleep(LOOK);
        } else {
            std::thread::park();
        }
    }
}

/// The limits for a title with `processors` threads of the processor (0: not
/// known). None for more than 12.
fn few(processors: u32) -> [u32; 2] {
    match processors {
        1..=8 => [4, 2],
        9..=12 => [7, 2],
        _ => [0, 0],
    }
}

/// The limits a value of [`SWITCH`] asks for, `None` for none.
fn limits(value: Option<&OsStr>, processors: impl FnOnce() -> u32) -> Option<[u32; 2]> {
    let value = value?.to_str()?.trim();
    let text = value
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .unwrap_or(value)
        .trim();
    if text.eq_ignore_ascii_case("auto") || text == "1" || text.eq_ignore_ascii_case("on") {
        let limits = few(processors());
        return (limits != [0, 0]).then_some(limits);
    }
    let (left, right) = text.split_once('+')?;
    let pair = [
        left.trim().parse::<u32>().ok()?,
        right.trim().parse::<u32>().ok()?,
    ];
    (pair != [0, 0] && pair.iter().all(|&n| n <= WORKERS_MOST)).then_some(pair)
}

fn gated(value: Option<&OsStr>, processors: u32) -> Option<[u32; 2]> {
    if !(1..=12).contains(&processors) {
        return None;
    }
    limits(value, || processors)
}

static STOP: AtomicBool = AtomicBool::new(false);
pub(crate) struct Guard(Option<std::thread::JoinHandle<()>>);

impl Drop for Guard {
    fn drop(&mut self) {
        STOP.store(true, Ordering::Release);
        let Some(worker) = self.0.take() else { return };
        worker.thread().unpark();
        // Wait before releasing the mapped title, including early returns.
        let _ = worker.join();
    }
}

/// # Safety
/// Verified idle retail mapping, retained until the guard is dropped.
pub(crate) unsafe fn install(base: usize) -> Result<Option<Guard>, cinder_loader::DetourError> {
    let Some(value) = std::env::var_os(SWITCH) else {
        return Ok(None);
    };
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetActiveProcessorCount(group: u16) -> u32;
    }
    // SAFETY: ALL_PROCESSOR_GROUPS, independent of a narrowed affinity mask.
    let processors = unsafe { GetActiveProcessorCount(u16::MAX) };
    let Some(most) = gated(Some(&value), processors) else {
        return Ok(None);
    };
    let fields = FIELDS;
    let f = fields.wake;
    // SAFETY: the hook checks the complete entry before title threads run.
    unsafe {
        cinder_loader::detour(
            base + f.rva,
            f.entry,
            f.rip_relative,
            wake as *const () as usize,
            &ORIGINAL,
        )?
    };
    // Without a watcher the hook passes the original request unchanged.
    match std::thread::Builder::new()
        .name("cinder-job-cap".into())
        .spawn(watch)
    {
        Ok(thread) => {
            let _ = CAP.set(Cap {
                fields,
                pools: most.map(Pool::new),
                watcher: thread.thread().clone(),
            });
            tracing::info!(?most, processors, "job workers: awake limits");
            Ok(Some(Guard(Some(thread))))
        }
        Err(error) => {
            tracing::warn!(%error, "job workers: watcher unavailable, leaving wake requests unchanged");
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::collections::{HashMap, VecDeque};
    use std::sync::atomic::AtomicU32;

    use super::*;

    const MS: Duration = Duration::from_millis(1);

    fn fields() -> JobPools {
        FIELDS
    }

    fn cap(most: [u32; 2]) -> Cap {
        Cap {
            fields: fields(),
            pools: most.map(Pool::new),
            watcher: std::thread::current(),
        }
    }

    #[repr(C, align(8))]
    struct Words([AtomicU32; 16]);

    /// A pool of the title's: what is read of one.
    struct Title {
        pool: Box<Words>,
        rings: Box<[AtomicU32]>,
    }

    impl Title {
        /// All of its rings are empty.
        fn new(id: u32, workers: u32, rings: usize) -> Self {
            let f = fields();
            let words = (0..rings * f.ring / 4).map(|_| AtomicU32::new(0)).collect();
            let title = Self {
                pool: Box::new(Words(Default::default())),
                rings: words,
            };
            let top = (rings as u32).wrapping_sub(1);
            for (at, value) in [
                (f.id, id),
                (f.workers, workers),
                (f.top, top),
                (f.running, 1),
            ] {
                title.set(at, value);
            }
            title.set_address(f.rings, title.rings.as_ptr() as usize);
            title
        }

        fn set(&self, at: usize, value: u32) {
            self.pool.0[at / 4].store(value, Ordering::Relaxed);
        }

        fn set_address(&self, at: usize, value: usize) {
            self.set(at, value as u32);
            self.set(at + 4, (value >> 32) as u32);
        }

        fn helps(&self, other: &Title) {
            self.set_address(fields().helps, other.at());
        }

        fn index(&self, ring: usize, at: usize) -> &AtomicU32 {
            &self.rings[(ring * fields().ring + at) / 4]
        }

        /// A job is put into a ring.
        fn put(&self, ring: usize) {
            self.index(ring, fields().put)
                .fetch_add(1, Ordering::Relaxed);
        }

        /// One is taken from it.
        fn take(&self, ring: usize) {
            self.index(ring, fields().taken)
                .fetch_add(1, Ordering::Relaxed);
        }

        fn at(&self) -> usize {
            std::ptr::from_ref(&*self.pool) as usize
        }
    }

    /// What the title's function is asked for in place of `asked`.
    fn given(cap: &Cap, pool: &Title, asked: i32) -> i32 {
        // SAFETY: all that is read of a pool is in it.
        unsafe { cap.given(pool.at(), asked) }
    }

    /// The title's rule: sleeping workers are woken until `asked` are awake.
    fn wake_until(marks: &mut [bool], asked: i32) {
        let mut awake = marks.iter().filter(|&&awake| awake).count();
        for mark in marks {
            if !*mark && awake < asked as usize {
                *mark = true;
                awake += 1;
            }
        }
    }

    #[test]
    fn of_eight_asked_for_seven_wake_and_with_seven_awake_none() {
        let limit = cap(few(12));
        for (id, workers, most) in [(0, 8, 7), (1, 5, 2)] {
            let pool = Title::new(id, workers, 1);
            let mut marks = vec![false; workers as usize];
            let awake = |marks: &[bool]| marks.iter().filter(|&&awake| awake).count();
            wake_until(&mut marks, given(&limit, &pool, 1));
            assert_eq!(
                awake(&marks),
                1,
                "fewer than the limit are the title's own number"
            );
            for _ in 0..2 {
                wake_until(&mut marks, given(&limit, &pool, workers as i32));
                assert_eq!(awake(&marks), most, "pool {id}");
            }
        }
    }

    #[test]
    fn what_is_not_a_pool_as_expected_gets_the_titles_own_number() {
        let limit = cap([7, 2]);
        // Null, and nobody asked for.
        // SAFETY: null is looked at no further.
        assert_eq!(unsafe { limit.given(0, 8) }, 8);
        assert_eq!(
            [0, -1].map(|asked| given(&limit, &Title::new(0, 8, 1), asked)),
            [0, -1]
        );
        // Another number, no more workers than the limit, no count of workers.
        for (id, workers) in [
            (2, 8),
            (u32::MAX, 8),
            (0, 7),
            (1, 2),
            (0, 0),
            (0, WORKERS_MOST + 1),
        ] {
            assert_eq!(
                given(&limit, &Title::new(id, workers, 1), 8),
                8,
                "{id} {workers}"
            );
        }
        // Too many rings, none where they should be, and an address none has.
        let f = fields();
        let odd: [fn(&Title, JobPools); 4] = [
            |pool, f| pool.set(f.top, RINGS_MOST as u32),
            |pool, f| pool.set_address(f.rings, 0),
            |pool, f| pool.set_address(f.rings, pool.rings.as_ptr() as usize + 2),
            |pool, f| pool.set_address(f.helps, pool.at() + 4),
        ];
        for (i, odd) in odd.into_iter().enumerate() {
            let (pool, helped) = (Title::new(0, 8, 1), Title::new(1, 5, 1));
            odd(&pool, f);
            assert_eq!(given(&limit, &pool, 8), 8, "{i}");
            // The same in the pool it helps.
            let pool = Title::new(0, 8, 1);
            pool.helps(&helped);
            odd(&helped, f);
            if i < 3 {
                assert_eq!(given(&limit, &pool, 8), 8, "helped, {i}");
            }
        }
        assert!(
            limit
                .pools
                .iter()
                .all(|pool| !pool.asked.load(Ordering::Relaxed)),
            "nor is any of them watched"
        );
        // It is the first request that counts, and a pool may have no ring.
        let pool = Title::new(0, 8, 0);
        assert_eq!(given(&limit, &pool, 8), 7);
        pool.set(f.top, RINGS_MOST as u32);
        assert_eq!(given(&limit, &pool, 8), 7);
        // A second pool with the number of the first.
        assert_eq!(given(&limit, &Title::new(0, 8, 1), 8), 8);
        // One of the two without a limit.
        let second_only = cap([0, 3]);
        assert_eq!(given(&second_only, &Title::new(0, 8, 1), 8), 8);
        assert_eq!(given(&second_only, &Title::new(1, 5, 1), 5), 3);
    }

    /// Rings from (put, taken), the lowest priority first. The indices wrap soon.
    fn rings(parts: &[(u32, u32)]) -> Rings {
        const FIRST: u32 = u32::MAX - 20;
        let mut rings = [Ring {
            put: FIRST,
            taken: FIRST,
        }; RINGS_MOST];
        for (ring, &(put, taken)) in rings.iter_mut().zip(parts) {
            *ring = Ring {
                put: FIRST.wrapping_add(put),
                taken: FIRST.wrapping_add(taken),
            };
        }
        rings
    }

    /// The looks, a millisecond apart, at which the limit gives way.
    fn looks(count: u32, queues: impl Fn(u32) -> [Rings; 2]) -> Vec<u32> {
        let (mut watch, start) = (Watch::default(), Instant::now());
        (0..count)
            .filter(|&i| watch.gives_way(&queues(i), start + i * MS))
            .collect()
    }

    #[test]
    fn jobs_of_which_none_is_taken_have_all_workers_woken() {
        let none = rings(&[]);
        assert_eq!(looks(8, |_| [rings(&[(1, 0)]), none]), [3, 6]);
        assert_eq!(looks(5, |i| [rings(&[(1 + i, 0)]), none]), [3], "more come");
        assert_eq!(
            looks(5, |_| [none, rings(&[(1, 0)])]),
            [3],
            "in the pool they help"
        );
        assert_eq!(
            looks(5, |i| [rings(&[(1, 0)]), rings(&[(9 + i, i)])]),
            [3],
            "those taken there say nothing of its own"
        );
        // One comes at every fourth look and is taken before the next.
        assert!(
            looks(200, |i| [rings(&[(1 + i / 4, i.div_ceil(4))]), none]).is_empty(),
            "each is taken"
        );
    }

    /// Workers take the highest priority first.
    #[test]
    fn a_job_that_others_go_before_has_all_workers_woken() {
        let none = rings(&[]);
        // One is taken at each look, and nine always wait.
        let stream = |i: u32| (9 + i, i);
        assert!(
            looks(200, |i| [rings(&[stream(i)]), none]).is_empty(),
            "a queue that is worked off"
        );
        assert_eq!(
            looks(100, |i| [rings(&[(1, 0), stream(i)]), none]),
            [40, 80],
            "one of a lower priority"
        );
        assert_eq!(
            looks(100, |i| [rings(&[(u32::from(i >= 7), 0), stream(i)]), none]),
            [47, 87],
            "one that comes later"
        );
        // Behind a job that is taken just in time.
        let behind = |i: u32| (1 + u32::from(i >= 1), u32::from(i >= 39));
        assert_eq!(looks(100, |i| [rings(&[behind(i), stream(i)]), none]), [79]);
        assert_eq!(
            looks(100, |i| [rings(&[(100, i)]), none]),
            [40, 80],
            "more than are taken in that time"
        );
    }

    /// However jobs come and go: with one that waits, twice [`LONGEST`] never
    /// pass without all workers being woken.
    #[test]
    fn no_job_waits_longer_than_twice_the_time() {
        for seed in 1..=64u32 {
            let (mut watch, start) = (Watch::default(), Instant::now());
            // When each job that waits was put in, how many were taken, and
            // when all workers were last woken.
            let (mut low, mut taken, mut woken) = (VecDeque::new(), 0u32, 0);
            let mut dice = seed;
            for i in 0..2_000u32 {
                dice = dice.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                if (dice >> 16) & 7 == 0 {
                    low.push_back(i);
                }
                if (dice >> 20) & 15 == 0 && low.pop_front().is_some() {
                    taken += 1;
                }
                let queue = rings(&[(taken + low.len() as u32, taken), (9 + i, i)]);
                if watch.gives_way(&[queue, rings(&[])], start + i * MS) {
                    woken = i;
                }
                if let Some(&first) = low.front() {
                    assert!(i - woken.max(first) < 80, "{seed}: look {i}");
                }
            }
        }
    }

    /// The whole path: a pool whose allowed workers all wait inside a job for
    /// one that is not taken.
    #[test]
    fn the_thread_wakes_the_workers_that_the_limit_keeps_asleep() {
        let limit = cap([7, 2]);
        let pool = Title::new(0, 8, 1);
        let mut watches = [Watch::default(); 2];
        let start = Instant::now();
        let woken = Cell::new(None);
        let mut look = |ms: u32| {
            woken.set(None);
            let again = limit.look(&mut watches, start + ms * MS, |at, all| {
                woken.set(Some((at, all)))
            });
            (again, woken.get())
        };
        assert_eq!(look(0), (false, None), "nobody asked");
        pool.put(0);
        assert_eq!(given(&limit, &pool, 8), 7);
        assert_eq!([0, 1, 2].map(&mut look), [(true, None); 3]);
        assert_eq!(look(3), (true, Some((pool.at(), 8))));
        pool.take(0);
        assert_eq!(look(9), (false, None), "all are taken");
        // A job that comes with fewer asked for is looked at as well.
        pool.put(0);
        assert_eq!(given(&limit, &pool, 1), 1);
        assert_eq!(look(10), (true, None));
        assert_eq!(look(13), (true, Some((pool.at(), 8))));
        // Workers that are to end are left alone.
        pool.set(fields().running, 0);
        assert_eq!(look(20), (false, None));
        // Rings that cannot be looked at any more.
        pool.set(fields().running, 1);
        pool.set(fields().top, RINGS_MOST as u32);
        assert_eq!(given(&limit, &pool, 8), 7);
        assert_eq!(look(21), (false, Some((pool.at(), 8))));
    }

    /// The workers of one pool help the other: a job there counts for them.
    #[test]
    fn a_job_of_the_helped_pool_counts_for_the_workers_that_help() {
        let limit = cap([7, 2]);
        let (first, second) = (Title::new(0, 8, 3), Title::new(1, 5, 1));
        second.helps(&first);
        first.put(2);
        assert_eq!(given(&limit, &second, 5), 2);
        let mut watches = [Watch::default(); 2];
        let start = Instant::now();
        let woken = Cell::new(None);
        for ms in 0..=3u32 {
            assert!(limit.look(&mut watches, start + ms * MS, |at, all| {
                woken.set(Some((at, all)))
            }));
        }
        assert_eq!(woken.get(), Some((second.at(), 5)));
        first.take(2);
        assert!(!limit.look(&mut watches, start + 4 * MS, |_, _| panic!("no job waits")));
    }

    #[test]
    fn auto_goes_by_the_titles_processors() {
        let auto = |processors| limits(Some("auto".as_ref()), || processors);
        for (processors, most) in [
            (0, None),
            (1, Some([4, 2])),
            (8, Some([4, 2])),
            (9, Some([7, 2])),
            (12, Some([7, 2])),
            (13, None),
            (32, None),
        ] {
            assert_eq!(auto(processors), most, "{processors} processors");
        }
        for word in [" AUTO ", "\"auto\"", "1", "on"] {
            assert_eq!(limits(Some(word.as_ref()), || 12), Some([7, 2]), "{word:?}");
        }
    }

    #[test]
    fn the_numbers_asked_for_stand_and_other_values_do_nothing() {
        let asked = |value: &str| {
            limits(Some(value.as_ref()), || {
                panic!("{value:?} does not ask for the processors")
            })
        };
        for (value, most) in [
            ("7+2", [7, 2]),
            (" 4 + 1 ", [4, 1]),
            ("\"6+3\"", [6, 3]),
            ("0+3", [0, 3]),
            ("7+0", [7, 0]),
        ] {
            assert_eq!(asked(value), Some(most), "{value:?}");
        }
        for value in [
            "", " ", "\"\"", "0", "off", "0+0", "7", "7+", "+2", "-1+2", "7+2+1", "many",
        ] {
            assert_eq!(asked(value), None, "{value:?}");
        }
        assert_eq!(limits(None, || panic!("unset asks nothing")), None);
    }

    #[test]
    fn high_core_or_unknown_hosts_ignore_even_numeric_limits() {
        for n in [0, 13, 20, 64] {
            for text in ["auto", "1", "4+2"] {
                assert_eq!(gated(Some(text.as_ref()), n), None);
            }
        }
        assert_eq!(gated(None, 8), None);
        assert_eq!(gated(Some("65+2".as_ref()), 8), None);
        assert_eq!(gated(Some("auto".as_ref()), 8), Some([4, 2]));
    }

    #[test]
    #[ignore = "needs CINDER_RETAIL_IMAGE"]
    fn retail_wake_entry() {
        super::super::check_retail_sites(&[(FIELDS.wake.rva, FIELDS.wake.entry)]);
    }

    /// The accesses of a request (put the job, read `asked`, set it if it was
    /// clear) and of a look (clear `asked`, read the rings) in every order, with
    /// `asked` set by an earlier request: whether one leaves the job unseen.
    fn a_job_can_be_missed(look: [&str; 2]) -> bool {
        (0u32..1 << 5)
            .filter(|order| order.count_ones() == 2)
            .any(|order| {
                let (mut job, mut asked, mut watched) = (false, true, false);
                let (mut found, mut given, mut looked) = (true, 0, 0);
                for turn in 0..5 {
                    if order >> turn & 1 == 1 {
                        match look[looked] {
                            "clear" => asked = false,
                            _ => watched = job,
                        }
                        looked += 1;
                    } else {
                        match given {
                            0 => job = true,
                            1 => found = asked,
                            _ => asked |= !found,
                        }
                        given += 1;
                    }
                }
                job && !asked && !watched
            })
    }

    #[test]
    fn a_look_that_clears_first_misses_no_job() {
        assert!(!a_job_can_be_missed(["clear", "read"]));
        assert!(a_job_can_be_missed(["read", "clear"]));
    }

    // A model of one pool, for the claim that no job waits for good. Threads
    // take their steps in every order. The title asks for its sum of the weights,
    // here 1 for each job that has not ended; what the limit makes of that and
    // the looks of the thread are those of the code above.

    #[derive(Clone, Copy)]
    enum Op {
        /// Puts the job into the ring, adds its weight to the sum, and asks for
        /// as many workers as that made it: three steps.
        Put(u8),
        /// Goes on once the job is done.
        Wait(u8),
    }
    use Op::{Put, Wait};

    /// How far a [`Put`] is.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    enum Stage {
        Start,
        InRing,
        /// With the sum to ask for.
        Added(i8),
    }

    /// A program under way: the next op, and the stage of a [`Put`].
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    struct Run {
        program: u8,
        next: u8,
        stage: Stage,
    }

    impl Run {
        fn start(program: u8) -> Self {
            Self {
                program,
                next: 0,
                stage: Stage::Start,
            }
        }
    }

    /// Where a worker is in the title's loop.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    enum Doing {
        Look,
        /// Marked asleep, before its last look.
        LookAgain,
        Sleep,
        Job(Run),
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    struct Worker {
        doing: Doing,
        awake: bool,
        event: bool,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Hash)]
    struct State {
        /// In order of their states: which one is which changes nothing.
        workers: Vec<Worker>,
        /// A thread that is no worker. It runs the last program.
        giver: Option<Run>,
        /// The jobs in the ring.
        queue: Vec<u8>,
        done: Vec<bool>,
        /// The title's sum. Below 0 while a job has ended before it was added.
        weight: i8,
        asked: bool,
        held: bool,
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum By {
        Title,
        /// The limit without the thread that lets it give way.
        LimitAlone,
        Limit,
    }

    struct Model {
        /// What each job does, by its number, and at the end the giver.
        programs: &'static [&'static [Op]],
        workers: usize,
        by: By,
        cap: Cap,
        title: Title,
    }

    impl Model {
        fn new(programs: &'static [&'static [Op]], (workers, most): (usize, u32), by: By) -> Self {
            Self {
                programs,
                workers,
                by,
                cap: cap([most, 0]),
                title: Title::new(0, workers as u32, 1),
            }
        }

        fn load(&self, s: &State) {
            // As if the first job in the ring were the first of all: how many
            // were taken before would only multiply the states.
            self.title
                .index(0, fields().put)
                .store(s.queue.len() as u32, Ordering::Relaxed);
            self.cap.pools[0].asked.store(s.asked, Ordering::Relaxed);
        }

        fn store(&self, s: &mut State) {
            s.asked = self.by == By::Limit && self.cap.pools[0].asked.load(Ordering::Relaxed);
        }

        /// The title's function.
        fn wake(&self, s: &mut State, asked: i32) {
            let mut awake = s.workers.iter().filter(|w| w.awake).count() as i32;
            for worker in s.workers.iter_mut().filter(|w| !w.awake) {
                if awake >= asked {
                    break;
                }
                (worker.awake, worker.event) = (true, true);
                awake += 1;
            }
        }

        /// The next step of a program: `None` while it waits, `Some(None)` at its end.
        fn step(&self, s: &mut State, run: Run) -> Option<Option<Run>> {
            match self.programs[usize::from(run.program)]
                .get(usize::from(run.next))
                .copied()
            {
                None => {
                    s.done[usize::from(run.program)] = true;
                    // The last program is no job.
                    if usize::from(run.program) + 1 < self.programs.len() {
                        s.weight -= 1;
                    }
                    Some(None)
                }
                Some(Put(job)) => {
                    let stage = match run.stage {
                        Stage::Start => {
                            s.queue.push(job);
                            Stage::InRing
                        }
                        Stage::InRing => {
                            s.weight += 1;
                            Stage::Added(s.weight)
                        }
                        Stage::Added(sum) => {
                            let mut asked = i32::from(sum);
                            if self.by != By::Title {
                                self.load(s);
                                asked = given(&self.cap, &self.title, asked);
                                self.store(s);
                            }
                            self.wake(s, asked);
                            return Some(Some(Run {
                                next: run.next + 1,
                                ..Run::start(run.program)
                            }));
                        }
                    };
                    Some(Some(Run { stage, ..run }))
                }
                Some(Wait(job)) => s.done[usize::from(job)].then_some(Some(Run {
                    next: run.next + 1,
                    ..run
                })),
            }
        }

        /// The states one step further, the workers of each in order.
        fn next(&self, s: &State) -> Vec<State> {
            let mut all = Vec::new();
            if s.asked || s.held {
                // A look at once and one after long: any time can pass in between.
                for after in [Duration::ZERO, LONGEST] {
                    let (mut n, start) = (s.clone(), Instant::now());
                    self.load(s);
                    let mut watches = [Watch::default(); 2];
                    // SAFETY: all that is read of a pool is in it.
                    let queues = unsafe { self.cap.queues(self.title.at()) }.unwrap();
                    watches[0].held[0] = s.held.then(|| Held::new(&queues[0], start));
                    let woken = Cell::new(None);
                    self.cap.look(&mut watches, start + after, |_, workers| {
                        woken.set(Some(workers))
                    });
                    self.store(&mut n);
                    n.held = watches[0].waits();
                    if let Some(workers) = woken.get() {
                        self.wake(&mut n, workers);
                    }
                    all.push(n);
                }
            }
            if let Some(run) = s.giver {
                let mut n = s.clone();
                if let Some(after) = self.step(&mut n, run) {
                    n.giver = after;
                    all.push(n);
                }
            }
            for (i, worker) in s.workers.iter().enumerate() {
                let mut n = s.clone();
                let taken = |n: &mut State| -> Option<Doing> {
                    if n.queue.is_empty() {
                        return None;
                    }
                    n.workers[i].awake = true;
                    Some(Doing::Job(Run::start(n.queue.remove(0))))
                };
                let doing = match worker.doing {
                    Doing::Look => match taken(&mut n) {
                        Some(job) => job,
                        None => {
                            n.workers[i].awake = false;
                            Doing::LookAgain
                        }
                    },
                    Doing::LookAgain => taken(&mut n).unwrap_or(Doing::Sleep),
                    Doing::Sleep if worker.event => {
                        n.workers[i].event = false;
                        Doing::Look
                    }
                    Doing::Sleep => continue,
                    Doing::Job(run) => match self.step(&mut n, run) {
                        None => continue,
                        Some(after) => after.map_or(Doing::Look, Doing::Job),
                    },
                };
                n.workers[i].doing = doing;
                all.push(n);
            }
            for n in &mut all {
                n.workers.sort_unstable();
            }
            all
        }

        /// How many states can be reached from which no order of steps leads to
        /// the end of all jobs. With 0 all jobs end, as every thread that can
        /// take a step takes it sooner or later.
        fn dead_ends(&self) -> usize {
            let asleep = Worker {
                doing: Doing::Sleep,
                awake: false,
                event: false,
            };
            let first = State {
                workers: vec![asleep; self.workers],
                giver: Some(Run::start(self.programs.len() as u8 - 1)),
                queue: Vec::new(),
                done: vec![false; self.programs.len()],
                weight: 0,
                asked: false,
                held: false,
            };
            let mut known: HashMap<State, usize> = HashMap::from([(first.clone(), 0)]);
            let mut states = vec![first];
            let mut from: Vec<Vec<usize>> = vec![Vec::new()];
            let mut at = 0;
            while at < states.len() {
                for next in self.next(&states[at]) {
                    let to = match known.get(&next) {
                        Some(&to) => to,
                        None => {
                            states.push(next.clone());
                            from.push(Vec::new());
                            known.insert(next, states.len() - 1);
                            states.len() - 1
                        }
                    };
                    from[to].push(at);
                }
                at += 1;
            }
            // Back from the ends.
            let mut ends: Vec<bool> = states
                .iter()
                .map(|s| s.done.iter().all(|&done| done))
                .collect();
            let mut open: Vec<usize> = (0..states.len()).filter(|&i| ends[i]).collect();
            while let Some(to) = open.pop() {
                for &at in &from[to] {
                    if !std::mem::replace(&mut ends[at], true) {
                        open.push(at);
                    }
                }
            }
            ends.iter().filter(|&&ends| !ends).count()
        }
    }

    /// A job that waits for a second, which waits for a third.
    const CHAIN: &[&[Op]] = &[
        &[Put(1), Wait(1)],
        &[Put(2), Wait(2)],
        &[],
        &[Put(0), Wait(0)],
    ];
    /// Two jobs that wait for one each.
    const PAIRS: &[&[Op]] = &[
        &[Put(1), Wait(1)],
        &[],
        &[Put(3), Wait(3)],
        &[],
        &[Put(0), Put(2), Wait(0), Wait(2)],
    ];
    /// Both need three workers. The limits here keep one or two of them asleep.
    const CASES: [(&[&[Op]], (usize, u32)); 3] =
        [(CHAIN, (3, 1)), (CHAIN, (3, 2)), (PAIRS, (3, 2))];

    /// The fault the watching thread is there for. The title ends all jobs;
    /// with the limit alone the workers it allows can all wait inside a job for
    /// one that nobody takes.
    #[test]
    fn a_limit_that_never_gives_way_can_leave_a_job_for_good() {
        for (i, (programs, sizes)) in CASES.into_iter().enumerate() {
            assert_eq!(
                Model::new(programs, sizes, By::Title).dead_ends(),
                0,
                "case {i}"
            );
            assert_ne!(
                Model::new(programs, sizes, By::LimitAlone).dead_ends(),
                0,
                "case {i}"
            );
        }
    }

    #[test]
    fn with_the_limit_every_job_ends_that_the_pools_workers_can_end() {
        for (i, (programs, sizes)) in CASES.into_iter().enumerate() {
            assert_eq!(
                Model::new(programs, sizes, By::Limit).dead_ends(),
                0,
                "case {i}"
            );
        }
    }

    /// A pool with too few workers for the chain stands still without the
    /// limit too: the model finds that, and no limit can mend it.
    #[test]
    fn a_pool_whose_workers_all_wait_is_the_titles_own_end() {
        for by in [By::Title, By::Limit] {
            assert_ne!(Model::new(CHAIN, (2, 1), by).dead_ends(), 0);
        }
    }
}
