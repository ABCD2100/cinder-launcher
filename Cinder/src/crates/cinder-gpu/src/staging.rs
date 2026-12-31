//! Upload memory for bytes the CPU sends to buffers in the card's memory.
//! A user cuts a piece of `n` bytes, writes the bytes into it, and queues a
//! copy out of it; the submission that takes the copy marks the piece taken
//! by its number. Pieces are cut from arenas of [`ARENA`] bytes, and an arena
//! is cut from again once nothing waits in it and the highest submission
//! that took a piece of it has finished. A piece of more than
//! [`ARENA_PIECE_MOST`] bytes is an upload buffer of its own, which the
//! caller retires once its copy is on a queue.
//!
//! Each user keeps its own [`Staging`] behind its own lock (the buffer
//! objects' uploads, `crate::shadow`; the fed heap, `crate::heapfeed`): the
//! arenas are written only under it.
//!
//! The lock protects the arenas; the host's call that makes upload memory is
//! made with no lock held, since the submitting thread waits for the users'
//! locks. So [`Staging::cut`] never makes memory: where no arena has room
//! and none is free, or the piece is a buffer of its own, it says what is
//! wanted ([`Want`]). The user lets its lock go, has it made
//! ([`Want::make`]), takes the lock again and cuts the piece from what was
//! made ([`Staging::cut_with`]). An arena made by a thread that another
//! thread's arena overtook meanwhile is a spare. Idle spares go back
//! after the load ([`Staging::trim`]).
//!
//! What the users keep for it: a piece's bytes are read and its copy queued
//! in one section of the user's lock, the cut included, so that a later
//! copy holds later bytes whichever threads make them.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

use crate::host::host;

/// Default-OFF switch (`CINDER_STAGING_GPU_UPLOAD`) enabling `#6738`:
/// 32 MiB upload arenas (16 MiB piece threshold) and budget-gated
/// `GPU_UPLOAD` (`card_mapped_buffer`) placement on native Windows.
/// By default (`0` / unset), native Windows uses 16 MiB host `UPLOAD` arenas
/// (4 MiB piece threshold), matching `#139` (keeping upload staging out of
/// VRAM so title-thread writes do not cross PCIe and arenas do not take VRAM
/// from the title), while Wine retains card-mapped placement.
fn staging_gpu_upload_for(asked: Option<bool>) -> bool {
    asked.unwrap_or(false)
}

fn staging_gpu_upload_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        staging_gpu_upload_for(cinder_core::switch::asked("CINDER_STAGING_GPU_UPLOAD"))
    })
}

/// Bytes of an upload arena (`#6738` 32 MiB vs `#139` 16 MiB).
const ARENA_GPU_UPLOAD: u64 = 32 << 20;
const ARENA_HOST: u64 = 16 << 20;
/// An upload of more than this gets a buffer of its own.
const ARENA_PIECE_MOST_GPU_UPLOAD: u64 = 16 << 20;
const ARENA_PIECE_MOST_HOST: u64 = 4 << 20;
const IDLE_MS: u64 = 5_000;
static SPARE_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(IDLE_MS);

fn spare_ms(total: u64, commit_room: u64) -> u64 {
    if commit_room < 128 << 20 {
        0
    } else if (total != 0 && total < 24 << 30) || commit_room < 512 << 20 {
        2_000
    } else {
        IDLE_MS
    }
}

/// Updated by existing system memory samples, never poll from a staging lock.
pub(super) fn note_memory(total: u64, commit_room: u64) {
    SPARE_MS.store(spare_ms(total, commit_room), std::sync::atomic::Ordering::Relaxed);
}

#[test]
fn only_completed_spares_expire_faster_under_pressure() {
    for total in [0, 24 << 30, 32 << 30, 64 << 30] {
        assert_eq!(spare_ms(total, 512 << 20), 5000);
    }
    assert_eq!(spare_ms(16 << 30, 8 << 30), 2000);
    assert_eq!(spare_ms(32 << 30, 511 << 20), 2000);
    assert_eq!(spare_ms(32 << 30, 127 << 20), 0);
    let mut usage = Usage { waiting: 1, sent_in: 4, idle_since: None };
    assert!(!usage.expired_after(4, 5000, 0));
    usage.waiting = 0;
    assert!(!usage.expired_after(3, 5000, 0));
    assert!(!usage.expired_after(4, 5000, 2000));
    assert!(!usage.expired_after(4, 6999, 2000));
    assert!(usage.expired_after(4, 7000, 2000));
}

fn arena_limits(gpu_upload: bool) -> (u64, u64) {
    if gpu_upload {
        (ARENA_GPU_UPLOAD, ARENA_PIECE_MOST_GPU_UPLOAD)
    } else {
        (ARENA_HOST, ARENA_PIECE_MOST_HOST)
    }
}

fn active_arena_limits() -> (u64, u64) {
    static LIMITS: OnceLock<(u64, u64)> = OnceLock::new();
    *LIMITS.get_or_init(|| {
        let base = arena_limits(staging_gpu_upload_enabled());
        let arena_bytes = staging_mb_override(std::env::var("CINDER_STAGING_POOL_MB").ok().as_deref(), &[16, 32])
            .unwrap_or(base.0);
        let piece_most = staging_mb_override(std::env::var("CINDER_STAGING_THRESHOLD_MB").ok().as_deref(), &[4, 16])
            .unwrap_or(base.1)
            .min(arena_bytes);
        tracing::info!(
            pool_mb = arena_bytes >> 20,
            threshold_mb = piece_most >> 20,
            default_pool_mb = base.0 >> 20,
            default_threshold_mb = base.1 >> 20,
            "staging: upload experiment parameters"
        );
        (arena_bytes, piece_most)
    })
}

/// Optional experiment-only overrides for arena capacity and the threshold
/// above which an upload gets its own buffer. They never change the placement
/// switch or the card-memory budget gate.
fn staging_mb_override(value: Option<&str>, choices: &[u64]) -> Option<u64> {
    let mb = value?.trim().parse::<u64>().ok()?;
    choices.contains(&mb).then(|| mb << 20)
}

/// Upload memory cut for one upload: the CPU writes the piece, and the
/// copy of the submission that takes it reads it.
pub(crate) struct Piece {
    pub(crate) buffer: ID3D12Resource,
    /// Where the piece begins in `buffer`.
    pub(crate) offset: u64,
    /// Where the CPU writes it (`buffer`'s mapping at `offset`).
    pub(crate) data: *mut u8,
    /// The arena it was cut from; none for a buffer of its own.
    pub(crate) arena: Option<usize>,
}

/// One arena of upload memory.
struct Arena {
    buffer: ID3D12Resource,
    data: *mut u8,
    /// Bytes cut since it was last (re)started.
    used: u64,
    usage: Usage,
}

#[derive(Default)]
struct Usage {
    /// Pieces cut and not yet taken by a submission.
    waiting: u32,
    /// The highest submission that took a piece of it: it is used again
    /// once that one has finished and nothing waits in it.
    sent_in: u64,
    idle_since: Option<u64>,
}

impl Usage {
    fn reusable(&self, finished: u64) -> bool {
        self.waiting == 0 && self.sent_in <= finished
    }

    #[cfg(test)]
    fn expired(&mut self, finished: u64, now: u64) -> bool {
        self.expired_after(finished, now, IDLE_MS)
    }

    fn expired_after(&mut self, finished: u64, now: u64, grace: u64) -> bool {
        self.reusable(finished) && now.saturating_sub(*self.idle_since.get_or_insert(now)) >= grace
    }
}

/// A user's arenas.
pub(crate) struct Staging {
    // Keep indices stable while queued pieces still refer to them.
    arenas: Vec<Option<Arena>>,
    /// The arena pieces are cut from now.
    current: Option<usize>,
    /// The name its arenas are given on the host.
    name: &'static str,
    /// Told of every upload buffer made: whether an arena, and its bytes.
    made: fn(bool, u64),
}

// SAFETY: the arenas' mappings are written only by the holder of the
// `Staging` (each user keeps it behind its own lock); D3D12 objects are
// free-threaded.
unsafe impl Send for Staging {}

impl Staging {
    /// No arenas yet. `name`: what its arenas are called on the host;
    /// `made`: told of each upload buffer made (whether an arena, bytes).
    pub(crate) const fn new(name: &'static str, made: fn(bool, u64)) -> Staging {
        Staging { arenas: Vec::new(), current: None, name, made }
    }

    /// Upload memory for `len` bytes: from an arena, or a buffer of its own
    /// over `piece_most`. Makes nothing: where that takes upload memory not yet
    /// made, what is wanted, which the caller makes with its lock let go and
    /// cuts from with [`Staging::cut_with`].
    pub(crate) fn cut(&mut self, len: u64) -> Result<Piece, Want> {
        let (arena_bytes, piece_most) = active_arena_limits();
        self.cut_with_limits(len, arena_bytes, piece_most)
    }

    fn cut_with_limits(&mut self, len: u64, arena_bytes: u64, piece_most: u64) -> Result<Piece, Want> {
        let (name, made) = (self.name, self.made);
        let want = |own| Want { len, own, arena_bytes, name, made };
        if len > piece_most {
            return Err(want(true));
        }
        let piece = len.max(1).next_multiple_of(16);
        if !self.has_room(piece, arena_bytes) {
            let finished = crate::host::finished();
            let free = self
                .arenas
                .iter()
                .position(|a| a.as_ref().is_some_and(|a| a.usage.reusable(finished)));
            let Some(i) = free else {
                return Err(want(false));
            };
            self.arenas[i].as_mut().unwrap().used = 0;
            self.current = Some(i);
        }
        Ok(self.cut_current(piece))
    }

    /// Upload memory for `len` bytes from `made` (a [`Want`]'s, made with
    /// no lock held): a buffer of its own is the piece; an arena is added
    /// to the arenas, becomes the current one if that has no room for the
    /// piece, and the piece is cut from the current one. `Err(made)`, with
    /// nothing changed, where `made` cannot hold the piece (an arena for a
    /// piece over `piece_most`, a buffer of its own shorter than
    /// `len`): never for the `len` of the [`Want`] it was made for. The
    /// caller drops it with its lock let go.
    pub(crate) fn cut_with(&mut self, len: u64, made: Made) -> Result<Piece, Made> {
        let (arena_bytes, piece_most) = active_arena_limits();
        if made.own {
            if made.len < len {
                return Err(made);
            }
            return Ok(Piece { buffer: made.buffer, offset: 0, data: made.data, arena: None });
        }
        if len > piece_most {
            return Err(made);
        }
        let arena = Some(Arena { buffer: made.buffer, data: made.data, used: 0, usage: Usage::default() });
        let i = self.arenas.iter().position(Option::is_none).unwrap_or(self.arenas.len());
        if i == self.arenas.len() {
            self.arenas.push(arena);
        } else {
            self.arenas[i] = arena;
        }
        let piece = len.max(1).next_multiple_of(16);
        if !self.has_room(piece, arena_bytes) {
            self.current = Some(i);
        }
        Ok(self.cut_current(piece))
    }

    /// [`Staging::cut_with`] of `made` where there is some and it holds the
    /// piece, else [`Staging::cut`]. What of `made` is not used stays in it,
    /// for the caller to drop with its lock let go.
    pub(crate) fn cut_from(&mut self, len: u64, made: &mut Option<Made>) -> Result<Piece, Want> {
        match made.take().map(|m| self.cut_with(len, m)) {
            Some(Ok(piece)) => Ok(piece),
            Some(Err(m)) => {
                *made = Some(m);
                self.cut(len)
            }
            None => self.cut(len),
        }
    }

    fn has_room(&self, piece: u64, arena_bytes: u64) -> bool {
        self.current.is_some_and(|i| self.arenas[i].as_ref().unwrap().used + piece <= arena_bytes)
    }

    /// A piece of `piece` bytes (on 16) from the current arena, which has
    /// room for it.
    fn cut_current(&mut self, piece: u64) -> Piece {
        let i = self.current.expect("an arena with room is current");
        let a = self.arenas[i].as_mut().unwrap();
        let at = a.used;
        a.used += piece;
        a.usage.waiting += 1;
        a.usage.idle_since = None;
        // SAFETY: inside the arena's mapping (`ARENA` bytes).
        Piece { buffer: a.buffer.clone(), offset: at, data: unsafe { a.data.add(at as usize) }, arena: Some(i) }
    }

    /// A piece cut from arena `arena` (a [`Piece`]'s) is taken by
    /// submission `number`: the arena is used again once that one has
    /// finished. Nothing for a buffer of its own.
    pub(crate) fn taken(&mut self, arena: Option<usize>, number: u64) {
        if let Some(i) = arena {
            let usage = &mut self.arenas[i].as_mut().unwrap().usage;
            usage.waiting = usage.waiting.saturating_sub(1);
            usage.sent_in = usage.sent_in.max(number);
        }
    }

    /// Takes spare arenas no upload has used for a while. Keep the current
    /// arena ready for the next cut. The caller drops the returned buffers
    /// outside its lock.
    pub(crate) fn trim(&mut self, finished: u64, now: u64) -> Vec<ID3D12Resource> {
        let mut released = Vec::new();
        let grace = SPARE_MS.load(std::sync::atomic::Ordering::Relaxed);
        for (i, slot) in self.arenas.iter_mut().enumerate() {
            if Some(i) != self.current && slot.as_mut().is_some_and(|a| a.usage.expired_after(finished, now, grace)) {
                released.push(slot.take().unwrap().buffer);
            }
        }
        if !released.is_empty() {
            tracing::debug!(
                arenas = released.len(),
                name = self.name,
                "staging: trimmed idle upload arenas"
            );
        }
        released
    }
}

/// Upload memory a [`Staging::cut`] wants made: an arena, or a buffer of
/// its own of `len` bytes.
pub(crate) struct Want {
    len: u64,
    own: bool,
    arena_bytes: u64,
    name: &'static str,
    made: fn(bool, u64),
}

impl Want {
    /// Bytes of the allocation this request will make.
    fn bytes(&self) -> u64 {
        if self.own { self.len } else { self.arena_bytes }
    }
}

/// Where a [`Want::make`] upload allocation was placed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
enum Placement {
    CardMapped = 0,
    UploadFallback = 1,
    UploadOverBudget = 2,
}

#[repr(align(64))]
struct PaddedCounter(AtomicU64);

static PLACEMENTS: [PaddedCounter; 3] = [const { PaddedCounter(AtomicU64::new(0)) }; 3];
static PLACEMENT_LOGGED: [AtomicBool; 3] = [const { AtomicBool::new(false) }; 3];

/// Records `placement` in `counts`.
fn record_placement(counts: &[PaddedCounter; 3], placement: Placement) {
    counts[placement as usize].0.fetch_add(1, Relaxed);
}

/// Returns `true` only the first time `placement` is observed in `flags`.
fn should_log_once(flags: &[AtomicBool; 3], placement: Placement) -> bool {
    let flag = &flags[placement as usize];
    !flag.load(Relaxed) && !flag.swap(true, Relaxed)
}

fn drain_placements(counts: &[PaddedCounter; 3]) -> [u64; 3] {
    [
        counts[Placement::CardMapped as usize].0.swap(0, Relaxed),
        counts[Placement::UploadFallback as usize].0.swap(0, Relaxed),
        counts[Placement::UploadOverBudget as usize].0.swap(0, Relaxed),
    ]
}

/// Drains per-placement staging allocation counters since the last report:
/// `[card_mapped, upload_fallback, upload_over_budget]`.
pub(crate) fn take_placement_counts() -> [u64; 3] {
    drain_placements(&PLACEMENTS)
}

/// Allocates CPU-written (write-combined), GPU-read staging memory across
/// native Windows and Wine/Proton.
///
/// When `gpu_upload` (opt-in via `CINDER_STAGING_GPU_UPLOAD=1`) or `on_wine`
/// is enabled and local card memory stays within the placeable budget
/// (`reserve_budget()` returns `Some(token)`, i.e. `cardmem::reserve_place`,
/// `<= 80%` of the active local VRAM budget), prefers a card-mapped buffer
/// (`D3D12_HEAP_TYPE_GPU_UPLOAD` / ReBAR or NVAPI CVV). If card-mapped
/// allocation returns `None`, `finish_budget(token, false)` refunds the unused
/// reservation before falling back to a standard `UPLOAD` buffer.
/// When `gpu_upload == false` on native Windows (default, matching `#139`),
/// allocates directly on host `UPLOAD` memory (`Placement::UploadFallback`).
fn allocate_staging<T, R>(
    gpu_upload: bool,
    on_wine: bool,
    reserve_budget: impl FnOnce() -> Option<R>,
    finish_budget: impl FnOnce(R, bool),
    try_card: impl FnOnce() -> Option<T>,
    try_upload: impl FnOnce() -> Option<T>,
) -> Option<(T, Placement)> {
    if !gpu_upload && !on_wine {
        return try_upload().map(|buf| (buf, Placement::UploadFallback));
    }
    if let Some(reservation) = reserve_budget() {
        let card = try_card();
        finish_budget(reservation, card.is_some());
        if let Some(buf) = card {
            Some((buf, Placement::CardMapped))
        } else {
            try_upload().map(|buf| (buf, Placement::UploadFallback))
        }
    } else {
        try_upload().map(|buf| (buf, Placement::UploadOverBudget))
    }
}

impl Want {
    /// Makes it on the host, with no lock of the user's held (the host's
    /// call may wait). `None` if the host made no upload buffer.
    pub(crate) fn make(self) -> Option<Made> {
        let Some(host) = host() else {
            tracing::warn!(
                bytes = self.bytes(),
                arena = !self.own,
                pool_bytes = self.arena_bytes,
                "staging: no host available for upload allocation"
            );
            return None;
        };
        let bytes = self.bytes();
        let Some(((buffer, data), placement)) = allocate_staging(
            staging_gpu_upload_enabled(),
            crate::host::on_wine(),
            || crate::cardmem::reserve_place(bytes),
            crate::cardmem::Placement::finish,
            || host.card_mapped_buffer(crate::hostmem::Pool::Upload, bytes),
            || host.upload_buffer(crate::hostmem::Pool::Upload, bytes),
        ) else {
            tracing::warn!(
                bytes,
                arena = !self.own,
                pool_bytes = self.arena_bytes,
                "staging: upload allocation failed"
            );
            return None;
        };
        record_placement(&PLACEMENTS, placement);
        let reason = match placement {
            Placement::CardMapped => "card-mapped allocation",
            Placement::UploadFallback if !staging_gpu_upload_enabled() && !crate::host::on_wine() => {
                "card-mapped placement disabled"
            }
            Placement::UploadFallback => "card-mapped allocation failed after budget reservation",
            Placement::UploadOverBudget => "card-memory budget gate refused reservation",
        };
        tracing::debug!(
            bytes,
            arena = !self.own,
            placement = ?placement,
            reason,
            pool_bytes = self.arena_bytes,
            "staging: upload allocation result"
        );
        if should_log_once(&PLACEMENT_LOGGED, placement) {
            match placement {
                Placement::CardMapped => {
                    tracing::info!(
                        bytes,
                        "staging: upload arenas placed in card-mapped memory (said once)"
                    );
                }
                Placement::UploadFallback => {
                    tracing::info!(
                        bytes,
                        "staging: card-mapped upload allocation unavailable or disabled; using host UPLOAD memory (said once)"
                    );
                }
                Placement::UploadOverBudget => {
                    tracing::info!(
                        bytes,
                        "staging: local card memory near budget; routing upload allocation to host UPLOAD memory (said once)"
                    );
                }
            }
        }
        if !self.own {
            let name = self.name;
            crate::host::name(&buffer, || name.into());
        }
        (self.made)(!self.own, bytes);
        Some(Made { buffer, data, own: self.own, len: bytes })
    }
}

/// Upload memory made for a [`Want`], for [`Staging::cut_with`].
pub(crate) struct Made {
    buffer: ID3D12Resource,
    data: *mut u8,
    own: bool,
    len: u64,
}

/// Heap announcements can be retried after a conflicting small write
/// arrived while the feed lock was released. Flushing it must never take
/// the dedicated upload that the original range is waiting for.
pub(crate) struct Reservations<T = Made> {
    pub(crate) arena: Option<T>,
    dedicated: Option<T>,
}

impl<T> Reservations<T> {
    pub(crate) fn new() -> Self {
        Self { arena: None, dedicated: None }
    }

    pub(crate) fn range(&mut self, len: u64) -> &mut Option<T> {
        // A retry can shrink when the card takes ownership of some bytes.
        // cut_with still verifies the actual allocation's capacity.
        if self.dedicated.is_some() && (self.arena.is_none() || len > active_arena_limits().1) {
            &mut self.dedicated
        } else {
            &mut self.arena
        }
    }

    fn replace(&mut self, own: bool, allocate: impl FnOnce() -> Option<T>) -> bool {
        let slot = if own { &mut self.dedicated } else { &mut self.arena };
        drop(slot.take());
        *slot = allocate();
        slot.is_some()
    }
}

impl Reservations {
    /// Called outside the feed lock, including destruction of a superseded buffer.
    pub(crate) fn prepare(&mut self, want: Want) -> bool {
        self.replace(want.own, || want.make())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conflicting_flush_cannot_spend_a_dedicated_retry() {
        let limit = active_arena_limits().1;
        let mut pending = Reservations::new();
        assert!(pending.replace(true, || Some(1)));
        assert_eq!(pending.arena.take(), None);
        assert!(pending.replace(false, || Some(2)));
        assert_eq!(*pending.range(limit), Some(2));
        assert_eq!(*pending.range(limit + 1), Some(1));
        assert_eq!(pending.arena.take(), Some(2));
        assert_eq!(pending.range(limit - 1).take(), Some(1));
        assert!(pending.range(limit + 1).is_none());
    }

    #[test]
    fn replacing_a_failed_reservation_only_releases_its_own_kind() {
        use std::sync::Arc;
        for own in [false, true] {
            let mut pending = Reservations::new();
            let old = Arc::new(1);
            assert!(pending.replace(own, || Some(old.clone())));
            assert!(pending.replace(!own, || Some(Arc::new(2))));
            assert!(!pending.replace(own, || {
                assert_eq!(Arc::strong_count(&old), 1);
                None
            }));
            assert_eq!(pending.dedicated.or(pending.arena).as_deref(), Some(&2));
        }
    }

    #[test]
    fn a_spare_waits_for_every_piece_and_its_last_submission() {
        let mut usage = Usage { waiting: 1, sent_in: 12, idle_since: None };
        assert!(!usage.expired(12, 0));
        assert!(!usage.expired(12, IDLE_MS));
        usage.waiting = 0;
        usage.sent_in = 14;
        assert!(!usage.expired(13, 2 * IDLE_MS));
        let idle_since = 3 * IDLE_MS;
        assert!(!usage.expired(14, idle_since));
        assert!(!usage.expired(14, idle_since + IDLE_MS - 1));
        assert!(usage.expired(14, idle_since + IDLE_MS));
    }

    #[test]
    fn allocate_staging_prefers_card_mapped_when_enabled_and_supports_host_escape_switch() {
        let mut fallback_called = false;
        let mut released = None;
        let got = allocate_staging(
            true,
            false,
            || Some(42u32),
            |token, success| released = Some((token, success)),
            || Some("card_mapped"),
            || {
                fallback_called = true;
                Some("upload")
            },
        );
        assert_eq!(got, Some(("card_mapped", Placement::CardMapped)));
        assert!(!fallback_called, "fallback must not run when card-mapped allocation succeeds");
        assert_eq!(released, Some((42, true)), "successful card-mapped allocation must keep its budget reservation");

        let mut released = None;
        let got = allocate_staging(
            true,
            false,
            || Some(7u32),
            |token, success| released = Some((token, success)),
            || None,
            || Some("upload"),
        );
        assert_eq!(got, Some(("upload", Placement::UploadFallback)));
        assert_eq!(released, Some((7, false)), "card-mapped fallback must release its budget reservation");

        let mut released = None;
        let got: Option<(&str, Placement)> = allocate_staging(
            true,
            false,
            || Some(9u32),
            |token, success| released = Some((token, success)),
            || None,
            || None,
        );
        assert_eq!(got, None);
        assert_eq!(released, Some((9, false)), "oom after card-mapped failure must still release its reservation");

        // Over local VRAM budget: must skip card-mapped and stay on host UPLOAD.
        let mut card_called = false;
        let mut released_over = false;
        let got = allocate_staging(
            true,
            false,
            || None::<u32>,
            |_, _| released_over = true,
            || {
                card_called = true;
                Some("card_mapped")
            },
            || Some("upload"),
        );
        assert_eq!(got, Some(("upload", Placement::UploadOverBudget)));
        assert!(!card_called, "over-budget path must not try card-mapped allocation");
        assert!(!released_over, "skipped card-mapped path holds no reservation to release");

        // Escape switch off on native Windows: skip card-mapped and budget check, use UPLOAD directly.
        let mut budget_called = false;
        let mut card_called = false;
        let got = allocate_staging(
            false,
            false,
            || {
                budget_called = true;
                Some(1u32)
            },
            |_, _| {},
            || {
                card_called = true;
                Some("card_mapped")
            },
            || Some("upload"),
        );
        assert_eq!(got, Some(("upload", Placement::UploadFallback)));
        assert!(!budget_called, "host fallback mode on Windows must skip budget check");
        assert!(!card_called, "host fallback mode on Windows must skip card-mapped");

        // Escape switch off under Wine: Wine retains card-mapped placement.
        let got = allocate_staging(
            false,
            true,
            || Some(3u32),
            |_, _| {},
            || Some("card_mapped"),
            || Some("upload"),
        );
        assert_eq!(got, Some(("card_mapped", Placement::CardMapped)));
    }

    #[test]
    fn experiment_sizes_are_independent_and_reject_outliers() {
        assert_eq!(staging_mb_override(Some("16"), &[16, 32]), Some(16 << 20));
        assert_eq!(staging_mb_override(Some("4"), &[4, 16]), Some(4 << 20));
        for raw in [None, Some("auto"), Some("0"), Some("512"), Some("32")] {
            assert_eq!(staging_mb_override(raw, &[4, 16]), None);
        }
    }

    #[test]
    fn staging_gpu_upload_defaults_off_and_honors_explicit_switch() {
        assert!(!staging_gpu_upload_for(None));
        assert!(!staging_gpu_upload_for(Some(false)));
        assert!(staging_gpu_upload_for(Some(true)));
    }

    #[test]
    fn staging_cut_requests_16mib_arenas_by_default_and_32mib_when_enabled() {
        let mut staging = Staging::new("test upload", |_, _| {});

        let (arena_on, piece_on) = arena_limits(true);
        assert_eq!(arena_on, 32 << 20);
        assert_eq!(piece_on, 16 << 20);
        let Err(arena_edge) = staging.cut_with_limits(piece_on, arena_on, piece_on) else {
            panic!("empty staging must request an arena at piece_on");
        };
        assert!(!arena_edge.own, "16 MiB must fit inside a 32 MiB arena");
        assert_eq!(arena_edge.bytes(), arena_on);
        let Err(own_edge) = staging.cut_with_limits(piece_on + 1, arena_on, piece_on) else {
            panic!("staging must request its own buffer above piece_on");
        };
        assert!(own_edge.own, "16 MiB + 1 must allocate its own buffer");
        assert_eq!(own_edge.bytes(), piece_on + 1);

        let (arena_off, piece_off) = arena_limits(false);
        assert_eq!(arena_off, 16 << 20);
        assert_eq!(piece_off, 4 << 20);
        let Err(arena_edge) = staging.cut_with_limits(piece_off, arena_off, piece_off) else {
            panic!("empty staging must request an arena at piece_off");
        };
        assert!(!arena_edge.own, "4 MiB must fit inside a 16 MiB arena");
        assert_eq!(arena_edge.bytes(), arena_off);
        let Err(own_edge) = staging.cut_with_limits(piece_off + 1, arena_off, piece_off) else {
            panic!("staging must request its own buffer above piece_off");
        };
        assert!(own_edge.own, "4 MiB + 1 must allocate its own buffer");
        assert_eq!(own_edge.bytes(), piece_off + 1);
    }

    #[test]
    fn record_placement_counts_and_drains_each_variant() {
        assert!(std::mem::align_of::<PaddedCounter>() >= 64);
        assert!(std::mem::size_of::<PaddedCounter>() >= 64);
        let counts: [PaddedCounter; 3] = [const { PaddedCounter(AtomicU64::new(0)) }; 3];
        record_placement(&counts, Placement::CardMapped);
        record_placement(&counts, Placement::CardMapped);
        record_placement(&counts, Placement::UploadFallback);
        record_placement(&counts, Placement::UploadOverBudget);
        assert_eq!(counts[Placement::CardMapped as usize].0.load(Relaxed), 2);
        assert_eq!(counts[Placement::UploadFallback as usize].0.load(Relaxed), 1);
        assert_eq!(counts[Placement::UploadOverBudget as usize].0.load(Relaxed), 1);
        assert_eq!(drain_placements(&counts), [2, 1, 1]);
        assert_eq!(drain_placements(&counts), [0, 0, 0]);
    }

    #[test]
    fn should_log_once_stays_latched_after_drain() {
        let counts: [PaddedCounter; 3] = [const { PaddedCounter(AtomicU64::new(0)) }; 3];
        let logged: [AtomicBool; 3] = [const { AtomicBool::new(false) }; 3];

        record_placement(&counts, Placement::CardMapped);
        assert!(should_log_once(&logged, Placement::CardMapped));
        assert!(!should_log_once(&logged, Placement::CardMapped));
        assert_eq!(drain_placements(&counts), [1, 0, 0]);

        record_placement(&counts, Placement::CardMapped);
        assert!(!should_log_once(&logged, Placement::CardMapped));
        assert!(should_log_once(&logged, Placement::UploadFallback));
        assert!(!should_log_once(&logged, Placement::UploadFallback));
        assert!(should_log_once(&logged, Placement::UploadOverBudget));
    }

    #[test]
    #[ignore = "requires D3D12 upload buffers"]
    fn an_intervening_flush_uses_an_arena_and_keeps_the_original_buffer() {
        let mut pending = Reservations::new();
        let mut staging = Staging::new("test upload", |_, _| {});
        let big = active_arena_limits().1 + 1;
        assert!(pending.prepare(staging.cut(big).err().unwrap()));
        let original = pending.dedicated.as_ref().unwrap().buffer.clone();
        let small = 256 << 10;
        let more = staging.cut_from(small, &mut pending.arena).err().unwrap();
        assert!(pending.prepare(more));
        let flush = staging.cut_from(small, &mut pending.arena).ok().unwrap();
        assert!(flush.arena.is_some());
        assert_ne!(flush.buffer, original);
        let retry = staging.cut_from(big, pending.range(big)).ok().unwrap();
        assert!(retry.arena.is_none());
        assert_eq!(retry.buffer, original);
        staging.taken(flush.arena, 1);
        staging.taken(retry.arena, 1);
    }

    #[test]
    #[ignore = "requires D3D12 upload buffers"]
    fn trimming_a_spare_preserves_the_indices_of_queued_uploads() {
        let (arena_bytes, piece_most) = active_arena_limits();
        let mut staging = Staging::new("test upload", |_, _| {});
        let make = || Want { len: piece_most, own: false, arena_bytes, name: "test upload", made: |_, _| {} }.make().unwrap();
        let first = staging.cut_with(piece_most, make()).ok().unwrap();
        for _ in 1..arena_bytes / piece_most {
            let piece = staging.cut(piece_most).ok().unwrap();
            staging.taken(piece.arena, 7);
        }
        let active = staging.cut_with(piece_most, make()).ok().unwrap();
        assert_eq!(first.arena, Some(0));
        assert_eq!(active.arena, Some(1));

        assert!(staging.trim(7, IDLE_MS).is_empty());
        staging.taken(first.arena, 8);
        assert!(staging.trim(7, IDLE_MS * 2).is_empty());
        assert!(staging.trim(8, IDLE_MS * 3).is_empty());
        let released = staging.trim(8, IDLE_MS * 4);
        assert_eq!(released.as_slice(), &[first.buffer]);
        assert!(staging.arenas[0].is_none());
        staging.taken(active.arena, 9);
        let _ = staging.cut_with(piece_most, make()).ok().unwrap();
        assert_eq!(staging.arenas.len(), 2);
        assert_eq!(staging.arenas[1].as_ref().unwrap().usage.sent_in, 9);
    }
}
