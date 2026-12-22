//! The title's view slots go back to its pool only when no list in flight
//! can name them, and their host slots keep what they showed until then.
//!
//! The title gives a view slot back with `desc_view_pool_free`, a lock-free
//! push onto a list that is last in, first out, with no frame count and no
//! fence: the slot freed last is the next one handed out.
//! Two of its paths free a slot
//! while frames in flight still pick it by the index in their data (a
//! material's parameter change, the mip record's release): lists recorded
//! before the free, and for the mip record's release lists of the frame
//! being recorded at the free, recorded after it, carry the index (the same
//! section). On the console that shows nothing: at most one frame is in
//! flight, and a slot handed out again names nothing until its texture's
//! reads are complete, then complete memory. Here the slot's next view is of
//! a host texture whose bytes are copied in at the next submission, and a
//! list sent before reads the texture's piece of the heap as it was left.
//!
//! So the push waits, in two phases: [`defer`] (from the detour of
//! `desc_view_pool_free`, on the title's thread) queues the slot; once
//! [`frames_for`] frames have begun since, [`send`] stamps it with the
//! next submission, and it is pushed ([`send`], and at each later free)
//! when that submission has finished. The frames counted are the title's
//! submit thread's (`crate::frame::current`: the frame-begin items it has
//! processed), not its render thread's, and a frame's lists are all
//! submitted once the submit thread begins the next frame. While the
//! render thread records frame M, the last frame whose lists can name the
//! slot is M, and the count is M-2 at least: the render thread waits for
//! the present before the last, no more. Once it has recorded M, that last
//! frame is M+1, which the update thread builds then and whose draw data
//! may name the slot, and the count is M-1 at least. How far the render
//! thread runs ahead follows the presents' queue: the swap chain's buffers,
//! and one frame more while frame generation holds a picture back
//! ([`swap_buffers`]). So the wait is one frame past that depth, four at
//! least.
//!
//! Only [`send`], on the ordered submission path just before the host
//! counts its next submission, stamps: a free can run on any title thread
//! while detached lists still wait to be submitted, and those may name the
//! slot. The stamp is that next submission (started + 1), waited for even
//! if the card has finished everything started so far. Until the push no
//! view can be written in the slot: the pool does not have it. The
//! layer's own state is as before: the detour tells it at the title's call
//! that the slot is freed (`crate::descriptor` `view_slot_freeing`,
//! `view_slot_freed`), and its record reads as no view from then
//! ([`defer`] clears the word the push will overwrite with the list's link;
//! no title code reads a freed slot's record).
//!
//! The same wait keeps the host slot: a slot freed while it showed a texture
//! of `crate::texevents`' registry keeps showing it while the slot waits here
//! (`crate::texevents::freed_held`), for the lists above, which may run up to
//! the push. Both holds end before the push (`crate::texevents::slot_returning`,
//! `crate::descriptor::view_slot_returning`): after the push the pool may
//! give the slot to a view on any thread at once, and that view's making must
//! find the hold over. So no record is ever written in a slot whose hold
//! stands, and one clock, this module's, ends both.
//!
//! The pool has no count of its own and its callers assume a list that is
//! not empty. More than [`LIMIT`] slots waiting is warned of (once) and
//! counted, but pressure never lets a slot past either phase: pushed early,
//! a slot's next view overwrote what lists still in flight read (stale or
//! wrong textures).
//!
//! What the push calls is the title's function as it was, which is a
//! compare-and-exchange loop on the pool's globals and may run on any
//! thread.

use std::collections::{HashSet, VecDeque};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::{Acquire, Relaxed, Release}};

/// How deep the presents' queue is: follows the active swap chain's buffer
/// depth (Streamline or native `CINDER_SWAPCHAIN_BUFFERS`, default 3), treating
/// `CINDER_SWAP_BUFFERS` (compat `LARP_SWAP_BUFFERS`) as an optional minimum
/// retirement depth on the plain path, plus one while frame generation holds a
/// title picture back. Adapted from VODKA v0.9.0-rc.3 (5808e5b, GPL-3.0-or-later).
pub(crate) fn swap_buffers() -> u64 {
    let chain = u64::from(crate::host::swap_chain_buffers());
    let base = if !crate::xefg::active() && crate::slfg::ready() {
        chain
    } else {
        static OVERRIDE: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
        let explicit = *OVERRIDE.get_or_init(|| {
            let raw = std::env::var("CINDER_SWAP_BUFFERS")
                .or_else(|_| std::env::var("LARP_SWAP_BUFFERS"))
                .ok();
            parse_swap_buffers_override(raw.as_deref())
        });
        plain_swap_buffers(chain, explicit)
    };
    let generating = crate::fsrfg::proxy_stats().0 > 0;
    base + u64::from(generating)
}

fn parse_swap_buffers_override(raw: Option<&str>) -> Option<u64> {
    raw.and_then(|v| v.trim().parse::<i64>().ok()).map(|n| n.clamp(2, 4) as u64)
}

fn plain_swap_buffers(chain: u64, explicit: Option<u64>) -> u64 {
    chain.max(explicit.unwrap_or(0))
}

/// Frames the submit thread must have begun since a free before its stamp
/// is taken: one past the presents' queue, four at least (module comment).
pub(crate) fn frames_for(buffers: u64) -> u64 {
    buffers.max(3) + 1
}

/// Slots waiting before a warning. The pool holds 327,680; a driven run
/// frees up to some 2,800 a frame.
const LIMIT: usize = 65_536;

struct Waiting {
    slot: u64,
    /// The frame of the free.
    frame: u64,
    /// The submission to wait for after the frames' wait; 0 until stamped.
    stamp: u64,
}

struct Queue {
    entries: VecDeque<Waiting>,
    /// Length of the stamped prefix `entries[0..stamped]` whose entries all
    /// have `stamp != 0`; every entry at `stamped..` still has `stamp == 0`.
    /// Advancing this cursor avoids rescanning thousands of already-stamped
    /// entries on every `defer` / `send`.
    stamped: usize,
}

impl Queue {
    const fn new() -> Self {
        Self {
            entries: VecDeque::new(),
            stamped: 0,
        }
    }

    fn push(&mut self, slot: u64, frame: u64) {
        self.entries.push_back(Waiting { slot, frame, stamp: 0 });
    }

    /// Stamps the entries, from `self.stamped`, whose `wait` frames are
    /// over with the next submission. Only the ordered submission path can
    /// (`can_stamp`); oldest first, so frames and stamps rise along the
    /// queue.
    fn stamp(&mut self, frame: u64, started: u64, can_stamp: bool, wait: u64) {
        if !can_stamp {
            return;
        }
        while let Some(w) = self.entries.get_mut(self.stamped) {
            if frame < w.frame.saturating_add(wait) {
                break;
            }
            w.stamp = started.saturating_add(1);
            self.stamped += 1;
        }
    }

    /// Drains the stamped entries whose submission has finished: the slots
    /// and the frames they waited in all.
    fn take_ready(&mut self, frame: u64, finished: u64) -> (Vec<u64>, u64) {
        let mut ready = Vec::new();
        let mut waited_frames = 0;
        while self.stamped > 0 && self.entries[0].stamp <= finished {
            let w = self.entries.pop_front().unwrap();
            waited_frames += frame.saturating_sub(w.frame);
            ready.push(w.slot);
            self.stamped -= 1;
        }
        (ready, waited_frames)
    }
}

static QUEUE: Mutex<Queue> = Mutex::new(Queue::new());
/// Lock-free mirror of `!QUEUE.entries.is_empty()` so [`send`] skips locking
/// `QUEUE` when idle.
static HAS_WAITING: AtomicBool = AtomicBool::new(false);

/// `desc_view_pool_free` as it was (`apps/cinder` `hooks`), as an address;
/// 0 until the detour is placed.
static PUSH: AtomicUsize = AtomicUsize::new(0);

const DEFERRED: usize = 0;
const PUSHED: usize = 1;
const OVER_LIMIT: usize = 2;
const WAITED_FRAMES: usize = 3;
/// Host slots made null while their slot waits here: of texture and other
/// views (must be 0: `crate::texevents::freed_held` keeps a registry
/// texture's), of buffer views (also expected 0: the host heap holds
/// the slot until the return).
#[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
const NULLED_WAITING: usize = 4;
const COUNTS: usize = 6;
static FRAME: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];
static MOST: AtomicU64 = AtomicU64::new(0);
static LIMIT_SAID: AtomicBool = AtomicBool::new(false);
/// The slots in [`QUEUE`], by their record's address, so host descriptor
/// mirroring keeps showing a freed slot's view until [`send`] finishes
/// waiting for in-flight GPU submissions.
static WAITING: Mutex<Option<HashSet<u64>>> = Mutex::new(None);
/// Fast-path count of entries in [`WAITING`] to avoid locking when empty.
static WAITING_COUNT: AtomicUsize = AtomicUsize::new(0);

/// Whether the slot at `slot` (its record's address) waits here for its push.
#[cfg(feature = "diagnostics")]
pub(crate) fn waits(slot: u64) -> bool {
    if WAITING_COUNT.load(Acquire) == 0 {
        return false;
    }
    WAITING.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|w| w.contains(&slot))
}

/// The detour is placed: `push` is `desc_view_pool_free` as it was.
pub fn placed(push: usize) {
    PUSH.store(push, Relaxed);
}

/// Only the installed detour pairs a free with a return through `finish_send`.
pub(crate) fn active() -> bool {
    PUSH.load(Relaxed) != 0
}

/// Invalidate the record, leaving its host slot alone until return.
pub(crate) fn clear_tag(slot: u64) {
    let _writing = crate::descriptor::writing(slot);
    // SAFETY: the title gave this record up. Nothing writes it until the
    // pool push stores its link in this word.
    unsafe { (slot as *mut u32).write_unaligned(0) };
}

/// The title freed the view slot at `slot` (its record's address), and the
/// layer has been told: the record reads as no view from here on, and the
/// slot goes back to the title's pool when no list in flight can name it
/// (module comment). The slots that can go back now do.
pub fn defer(slot: u64) {
    // Register in WAITING before clearing the record's tag word so a concurrent
    // reader that sees tag == 0 always observes waits(slot) == true.
    if WAITING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(Default::default)
        .insert(slot)
    {
        WAITING_COUNT.fetch_add(1, Release);
    }
    clear_tag(slot);
    FRAME[DEFERRED].fetch_add(1, Relaxed);
    let push = PUSH.load(Relaxed);
    let ((ready, waited_frames), over_limit) = {
        let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        let frame = crate::frame::current();
        q.push(slot, frame);
        MOST.fetch_max(q.entries.len() as u64, Relaxed);
        // A free only drains what is over; it never stamps.
        let out = if push != 0 {
            q.take_ready(frame, crate::host::finished())
        } else {
            (Vec::new(), 0)
        };
        HAS_WAITING.store(!q.entries.is_empty(), Release);
        (out, q.entries.len() > LIMIT)
    };
    if over_limit {
        FRAME[OVER_LIMIT].fetch_add(1, Relaxed);
        if !LIMIT_SAID.swap(true, Relaxed) {
            tracing::warn!(
                "freed view slots: more than {LIMIT} wait to go back to the title's pool; none goes back before its \
                 lists have finished (said once; counted in the periodic line)"
            );
        }
    }
    if push != 0 {
        finish_send(push, ready, waited_frames);
    }
}

/// Pushes the slots whose wait is over (module comment), each after the
/// layer's hold on its host slot is ended; from [`defer`] and once a
/// submission (`Host::submit`, just before `started` advances). The holds are
/// ended outside the queue's lock: ending one takes the registry's lock and
/// makes the host slot.
pub(crate) fn send() {
    let push = PUSH.load(Relaxed);
    if push == 0 || !HAS_WAITING.load(Acquire) {
        return;
    }
    let (ready, waited_frames) = {
        let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        if q.entries.is_empty() {
            HAS_WAITING.store(false, Release);
            return;
        }
        let frame = crate::frame::current();
        let out = q.take_ready(frame, crate::host::finished());
        // Host::submit is the ordered submission path and calls send() right
        // before advancing `started`, so stamping with `started + 1` waits for
        // that next submission even if everything started earlier finished.
        q.stamp(frame, crate::host::started(), true, frames_for(swap_buffers()));
        if q.entries.is_empty() {
            HAS_WAITING.store(false, Release);
        }
        out
    };
    finish_send(push, ready, waited_frames);
}

fn finish_send(push: usize, ready: Vec<u64>, waited_frames: u64) {
    if waited_frames > 0 {
        FRAME[WAITED_FRAMES].fetch_add(waited_frames, Relaxed);
    }
    if ready.is_empty() {
        return;
    }
    FRAME[PUSHED].fetch_add(ready.len() as u64, Relaxed);
    if let Some(w) = WAITING.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        let mut removed = 0usize;
        for &slot in &ready {
            if w.remove(&slot) {
                removed += 1;
            }
        }
        if removed > 0 {
            WAITING_COUNT.fetch_sub(removed, Release);
        }
    }
    // SAFETY: `desc_view_pool_free(slot)` as it was, for a slot the title
    // freed and nothing has taken since; a compare-and-exchange loop on the
    // pool's list, on any thread.
    let push: extern "system" fn(u64) -> u64 = unsafe { std::mem::transmute(push) };
    for slot in ready {
        // Before the push: once the pool has the slot, a view written there
        // on another thread is made at once and must find no hold.
        crate::texevents::slot_returning(slot);
        crate::descriptor::view_slot_returning(slot);
        push(slot);
    }
}

/// Diagnostics: the host slot of the title slot at `handle` was made null;
/// `buffer`: it held a buffer view. Counted if the slot waits here; of
/// texture and other views, counted by `what` it showed (the texture's
/// description) for the periodic line, and the first [`SAID`] since the
/// start or the title's last frame reset ([`frame_reset`]) said with `how`
/// (who made it null). What it showed, if it was so counted.
#[cfg_attr(not(feature = "diagnostics"), allow(unused_variables))]
pub(crate) fn nulled(handle: u64, buffer: bool, what: impl FnOnce() -> String, how: impl FnOnce() -> String) -> Option<String> {
    #[cfg(feature = "diagnostics")]
    if PUSH.load(Relaxed) != 0
        && WAITING_COUNT.load(Acquire) != 0
        && WAITING.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|w| w.contains(&handle))
    {
        FRAME[NULLED_WAITING + usize::from(buffer)].fetch_add(1, Relaxed);
        if !buffer {
            let what = what();
            if NULLED_SAID.fetch_add(1, Relaxed) < SAID {
                tracing::trace!(
                    "freed view slots: the host slot of {handle:#x} made null while the slot is held back: it showed \
                     {what}; {} (frame {})",
                    how(),
                    crate::frame::current()
                );
            }
            *NULLED_BY.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default).entry(what.clone()).or_insert(0) += 1;
            return Some(what);
        }
    }
    None
}

/// The title's frame reset begins (`crate::dlss::resetting`): diagnostics
/// builds say the next [`SAID`] nulls of [`nulled`] again, those of what the
/// reset releases.
pub(crate) fn frame_reset() {
    #[cfg(feature = "diagnostics")]
    {
        NULLED_SAID.store(0, Relaxed);
        tracing::debug!("freed view slots: the title's frame reset begins (frame {})", crate::frame::current());
    }
}

/// The nulls [`nulled`] says at most, from the start and from each frame
/// reset.
#[cfg(feature = "diagnostics")]
const SAID: u64 = 200;
#[cfg(feature = "diagnostics")]
static NULLED_SAID: AtomicU64 = AtomicU64::new(0);
/// Since the last line: the nulls [`nulled`] counted of texture and other
/// views, by what the slot showed.
#[cfg(feature = "diagnostics")]
static NULLED_BY: Mutex<Option<std::collections::HashMap<String, u64>>> = Mutex::new(None);

/// The periodic line (diagnostics builds): per frame, the frees held back
/// and the slots pushed, how long they waited, frees past the limit
/// (expected 0), and the host slots made null while they waited
/// ([`nulled`]), then those of texture and other views by what they showed.
pub(crate) fn line(frames: f64) {
    #[cfg(feature = "diagnostics")]
    {
        let c: [f64; COUNTS] = std::array::from_fn(|i| FRAME[i].swap(0, Relaxed) as f64);
        let waiting = QUEUE.lock().unwrap_or_else(|e| e.into_inner()).entries.len();
        if c[DEFERRED] > 0.0 || waiting > 0 {
            tracing::debug!(
                "freed view slots per frame: {:.1} held back from the title's pool, {:.1} given back (after {:.1} frames \
                 on average), {:.2} frees past the limit of {LIMIT} waiting (expected 0); host slots made \
                 null while their slot was held back: of texture and other views {:.2} (expected 0), of buffer views \
                 {:.2} (expected 0); now {waiting} wait, the most since the start {}",
                c[DEFERRED] / frames,
                c[PUSHED] / frames,
                if c[PUSHED] > 0.0 { c[WAITED_FRAMES] / c[PUSHED] } else { 0.0 },
                c[OVER_LIMIT] / frames,
                c[NULLED_WAITING] / frames,
                c[NULLED_WAITING + 1] / frames,
                MOST.load(Relaxed),
            );
        }
        let by = NULLED_BY.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_default();
        if !by.is_empty() {
            let mut by: Vec<(String, u64)> = by.into_iter().collect();
            by.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            let kinds = by.len();
            let most: Vec<String> = by.iter().take(16).map(|(what, n)| format!("{n} of {what}")).collect();
            tracing::debug!(
                "freed view slots: host slots of texture and other views made null while held back since the last \
                 line, by what they showed ({kinds} kinds, the 16 most): {}",
                most.join("; ")
            );
        }
    }
    #[cfg(not(feature = "diagnostics"))]
    let _ = frames;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ref_take_ready(
        q: &mut VecDeque<Waiting>,
        frame: u64,
        started: u64,
        finished: u64,
        can_stamp: bool,
        wait: u64,
    ) -> (Vec<u64>, u64) {
        if can_stamp {
            for w in q.iter_mut() {
                if w.stamp != 0 {
                    continue;
                }
                if frame < w.frame.saturating_add(wait) {
                    break;
                }
                w.stamp = started.saturating_add(1);
            }
        }
        let mut ready = Vec::new();
        let mut waited_frames = 0u64;
        while let Some(w) = q.front() {
            if w.stamp == 0 || finished < w.stamp {
                break;
            }
            waited_frames += frame.saturating_sub(w.frame);
            ready.push(w.slot);
            q.pop_front();
        }
        (ready, waited_frames)
    }

    #[test]
    fn frames_wait_follows_presents_queue_with_four_frame_floor() {
        assert_eq!(frames_for(0), 4);
        assert_eq!(frames_for(2), 4);
        assert_eq!(frames_for(3), 4);
        assert_eq!(frames_for(4), 5);
        assert_eq!(frames_for(5), 6);
    }

    #[test]
    fn two_phase_waits_for_ordered_stamp_and_next_submission() {
        let mut q = Queue::new();
        let wait = frames_for(3);
        q.push(0x1000, 10);
        // Too early: neither stamping nor draining releases it.
        q.stamp(10 + wait - 1, 7, true, wait);
        assert!(q.take_ready(10 + wait - 1, 100).0.is_empty());
        // Cannot stamp outside the ordered submission path.
        q.stamp(10 + wait, 7, false, wait);
        assert!(q.take_ready(10 + wait, 100).0.is_empty());
        // Ordered submission stamps with started + 1 (8), not started (7).
        q.stamp(10 + wait, 7, true, wait);
        assert!(q.take_ready(10 + wait, 7).0.is_empty());
        assert_eq!(q.take_ready(10 + wait, 8), (vec![0x1000], wait));
        assert!(q.entries.is_empty());
        assert_eq!(q.stamped, 0);
    }

    #[test]
    fn pressure_past_limit_never_evicts_unstamped_or_unfinished_slots() {
        let mut q = Queue::new();
        for i in 0..=LIMIT + 16 {
            q.push(0x1000 + (i as u64) * 32, 1);
        }
        assert!(q.take_ready(1, 100).0.is_empty());
        assert_eq!(q.entries.len(), LIMIT + 17);
        q.stamp(5, 10, true, frames_for(3));
        assert!(q.take_ready(5, 10).0.is_empty());
        assert_eq!(q.entries.len(), LIMIT + 17);
        let (ready, _) = q.take_ready(5, 11);
        assert_eq!(ready.len(), LIMIT + 17);
        assert!(q.entries.is_empty());
        assert_eq!(q.stamped, 0);
    }

    #[test]
    fn a_reused_slot_waits_for_its_own_frame_and_submission_each_time() {
        let mut q = Queue::new();
        let wait = frames_for(3);
        for round in 0..1024 {
            let frame = 10 + round * (wait + 2);
            let started = 7 + round;
            q.push(0x1000, frame);
            q.stamp(frame + wait - 1, started, true, wait);
            assert!(q.take_ready(frame + wait - 1, started + 1).0.is_empty());
            q.stamp(frame + wait, started, true, wait);
            assert!(q.take_ready(frame + wait, started).0.is_empty());
            assert_eq!(q.take_ready(frame + wait + 1, started + 1), (vec![0x1000], wait + 1));
            assert!(q.entries.is_empty());
            assert_eq!(q.stamped, 0);
        }
    }

    #[test]
    fn queue_stamp_cursor_matches_full_scan() {
        let mut fast = Queue::new();
        let mut reference: VecDeque<Waiting> = VecDeque::new();
        let mut slot = 0x1000u64;
        let mut frame = 1u64;
        let mut started = 1u64;
        let mut finished = 0u64;
        let wait = frames_for(3);

        let check_invariant = |q: &Queue, r: &VecDeque<Waiting>| {
            assert_eq!(q.entries.len(), r.len());
            assert!(q.stamped <= q.entries.len());
            for (i, (a, b)) in q.entries.iter().zip(r.iter()).enumerate() {
                assert_eq!((a.slot, a.frame, a.stamp), (b.slot, b.frame, b.stamp));
                if i < q.stamped {
                    assert_ne!(a.stamp, 0, "prefix index {i} must be stamped");
                } else {
                    assert_eq!(a.stamp, 0, "suffix index {i} must be unstamped");
                }
            }
        };

        // Steady-state frames with staggered submissions & finishes.
        for step in 0..400u64 {
            if step % 20 == 0 {
                frame += 1;
            }
            if step % 7 == 0 {
                started += 1;
            }
            if step % 11 == 0 && finished < started {
                finished += 1;
            }
            for _ in 0..5 {
                slot += 0x20;
                fast.push(slot, frame);
                reference.push_back(Waiting { slot, frame, stamp: 0 });
                let can_stamp = step % 3 == 0;
                fast.stamp(frame, started, can_stamp, wait);
                let got = fast.take_ready(frame, finished);
                let exp = ref_take_ready(&mut reference, frame, started, finished, can_stamp, wait);
                assert_eq!(got, exp);
                check_invariant(&fast, &reference);
            }
        }

        frame += wait;
        fast.stamp(frame, started, true, wait);
        for done in [started, started + 1] {
            assert_eq!(
                fast.take_ready(frame, done),
                ref_take_ready(&mut reference, frame, started, done, true, wait)
            );
            check_invariant(&fast, &reference);
        }
        assert!(fast.entries.is_empty());
    }

    #[test]
    #[ignore = "benchmark"]
    fn benchmark_slotfree_cursor_vs_full_scan() {
        use std::time::Instant;

        let wait = frames_for(3);
        let mut fast = Queue::new();
        let mut old: VecDeque<Waiting> = VecDeque::new();
        for f in 1..=4u64 {
            for i in 0..2_800u64 {
                let s = (f << 20) + i * 32;
                fast.push(s, f);
                old.push_back(Waiting { slot: s, frame: f, stamp: 0 });
            }
        }
        // Frame 5 stamps frame 1 with submission 11, still in flight.
        fast.stamp(5, 10, true, wait);
        let _ = ref_take_ready(&mut old, 5, 10, 9, true, wait);

        let defers = 2_800u64;
        let t0 = Instant::now();
        for i in 0..defers {
            let s = (5u64 << 20) + i * 32;
            old.push_back(Waiting { slot: s, frame: 5, stamp: 0 });
            let (ready, _) = ref_take_ready(&mut old, 5, 10, 9, true, wait);
            std::hint::black_box(ready);
        }
        let old_dt = t0.elapsed();

        let t1 = Instant::now();
        for i in 0..defers {
            let s = (5u64 << 20) + i * 32;
            fast.push(s, 5);
            let (ready, _) = fast.take_ready(5, 9);
            std::hint::black_box(ready);
        }
        let new_dt = t1.elapsed();

        eprintln!(
            "{defers} defers in one frame (2,800 stamped + 8,400 queued): old(O(N^2) rescan)={:.3} ms -> new(O(1) cursor)={:.3} ms, speedup={:.1}x",
            old_dt.as_secs_f64() * 1e3,
            new_dt.as_secs_f64() * 1e3,
            old_dt.as_secs_f64() / new_dt.as_secs_f64(),
        );
    }
}
