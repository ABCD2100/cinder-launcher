//! The card's memory as one budget for the whole layer: what the system
//! allows, what the layer aims to stay under, and what each pool may be
//! asked to give up for it.
//!
//! The system accounts a budget of the card's own memory to the process and
//! does not refuse what goes past it: it moves the excess to the PC's
//! memory, the card then reads it from there, and frames take seconds until
//! the device is removed (two release runs on a card with a budget of
//! 7.1 GB, as a Series S: 11.8 and 13.6 GB in use at the removal). Nothing
//! of the title's sizes itself by the host's card (its budgets are constants
//! by console), so the bound is the layer's to keep. `crate::hostmem` is
//! the account of what each pool holds; this module is what is done with it.
//!
//! **The figures.** The system's budget and use ([`figures`]) are asked once
//! a frame and held: every reader in a frame goes by the same figures, and
//! a copy made on a title thread costs no call into the system. The launch
//! may name a lower budget (`cinder run --card-budget`, [`ask`]): for a
//! card other programs share, and for a run on a large card that is to
//! behave as a small one.
//!
//! **The target** is the budget less a margin ([`Figures::target`]): the
//! system's budget moves by hundreds of MB while a title runs, and what no
//! pool names (the runtime's and the driver's own) grows with it. The layer
//! aims to keep the use at or under the target.
//!
//! **The classes.** A pool is of one class ([`Class`]), which says what is
//! done with it when the use nears the target, in this order:
//! - a cache is dropped (the kept mip textures, `crate::mips` `Store::trim`;
//!   free space of the layer's heaps);
//! - what can be placed in the PC's memory instead is placed there
//!   ([`reserve_place`], asked when a copy is made);
//! - the title's own demand is left to the title, which bounds it by its
//!   stream budget: that budget stepped down while the world ran had the
//!   title retry refused loads tens of thousands of times a frame and shed
//!   slowly, so nothing here moves it; the player can ask for coarser
//!   streamed textures (the texture detail, [`ask_texture_drop`]), which the
//!   title then streams by its own level choice;
//! - the rest is required and is never refused.
//!
//! What was given up is counted in every build and said with the account's
//! line ([`line`]).

use std::sync::Mutex;
use std::sync::atomic::{
    AtomicU64,
    Ordering::{AcqRel, Acquire, Relaxed},
};
use std::time::{Duration, Instant};

use crate::hostmem::Pool;

/// What may be done with a pool's memory when the use nears the target
/// (module comment), in the order it is done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub(crate) enum Class {
    /// Held to save work, made again from what the title or the layer still
    /// has: dropped first.
    Cache = 0,
    /// On the card for speed, with a variant in the PC's memory.
    Placeable,
    /// What the title streams, bounded by its own stream budget.
    TitleDemand,
    /// What the title's frame cannot do without.
    Required,
}

/// Every class, in [`Class`]'s order, with its name in the line.
pub(crate) const CLASSES: [(Class, &str); 4] = [
    (Class::Cache, "cache"),
    (Class::Placeable, "placeable"),
    (Class::TitleDemand, "the title's streaming"),
    (Class::Required, "required"),
];

/// The class of `pool`'s memory on the card. The streamed textures are two
/// classes in one pool: the kept ones are a cache, counted apart by the
/// caller (`crate::mips::kept_bytes`).
pub(crate) fn class(pool: Pool) -> Class {
    match pool {
        Pool::Streamed | Pool::Geometry => Class::TitleDemand,
        Pool::Copies | Pool::Bind => Class::Placeable,
        Pool::Textures
        | Pool::FedHeap
        | Pool::RayTracing
        | Pool::FrameGen
        | Pool::Sharpen
        | Pool::Upload
        | Pool::ReadBack
        | Pool::Diagnostics
        | Pool::AliasPool => Class::Required,
    }
}

/// The budget the launch asked for, in bytes; 0: the system's.
static ASKED: AtomicU64 = AtomicU64::new(0);

/// The launch names a budget of the card's memory (`cinder run
/// --card-budget`), in bytes: it takes the place of the system's where it
/// is lower. Call before the title runs.
pub fn ask(budget: Option<u64>) {
    ASKED.store(budget.unwrap_or(0), Relaxed);
    if let Some(b) = budget {
        tracing::info!("card memory: budget {} MB (--card-budget); the lower of it and the system's holds", b >> 20);
    }
}

/// The card's memory as the layer goes by it, in bytes.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Figures {
    /// The budget: the system's, or the launch's where that is lower.
    pub(crate) budget: u64,
    /// The system's own budget.
    pub(crate) system: u64,
    /// The card's own memory in use, by the system's count.
    pub(crate) used: u64,
    /// The adapter's dedicated video memory (physical size), or 0 if unknown.
    pub(crate) physical: u64,
}

impl Figures {
    /// What the layer aims to stay under: the budget less a sixteenth of
    /// it, at least [`MARGIN_LEAST`]. When `CINDER_VRAM_RESERVE` is active
    /// (`on`, or `auto` on `< 10 GiB` cards by physical VRAM), reserves an
    /// extra 256 MiB margin to avoid Windows paging to shared system RAM.
    pub(crate) fn target(&self) -> u64 {
        self.target_for_mode(vram_reserve_mode())
    }

    fn target_for_mode(&self, mode: VramReserveMode) -> u64 {
        let base_margin = (self.budget / 16).max(MARGIN_LEAST);
        let auto_small = if self.physical > 0 {
            self.physical < TEN_GIB
        } else {
            self.budget > 0 && self.budget < TEN_GIB
        };
        let wanted_extra = match mode {
            VramReserveMode::On => RESERVE_EXTRA,
            VramReserveMode::Off => 0,
            VramReserveMode::Auto if auto_small => RESERVE_EXTRA,
            VramReserveMode::Auto => 0,
        };
        let extra = if self.budget > base_margin.saturating_add(wanted_extra) {
            wanted_extra
        } else {
            0
        };
        let margin = if self.budget < (1 << 30) {
            base_margin.saturating_add(extra).min(self.budget / 2)
        } else {
            base_margin.saturating_add(extra)
        };
        self.budget.saturating_sub(margin)
    }

    /// The free space the streamed textures' heaps are held at while the
    /// use is near the target (`crate::mips` `Store::trim`): what the
    /// textures of the next frames take with no heap made. A sixteenth of
    /// the budget, between [`RESERVE_LEAST`] and [`RESERVE_MOST`].
    pub(crate) fn reserve(&self) -> u64 {
        (self.budget / 16).clamp(RESERVE_LEAST, RESERVE_MOST)
    }
}

/// The least margin between the budget and the target.
const MARGIN_LEAST: u64 = 256 << 20;
/// Extra safety headroom reserved when `CINDER_VRAM_RESERVE` is active.
const RESERVE_EXTRA: u64 = 256 << 20;
const TEN_GIB: u64 = 10 << 30;

/// Returns whether a GPU should be treated as a `<10 GiB` small-VRAM card,
/// preferring dedicated physical VRAM when known.
pub(crate) fn is_small_vram_for(physical: u64, budget: u64) -> bool {
    if physical > 0 {
        physical < TEN_GIB
    } else {
        budget > 0 && budget < TEN_GIB
    }
}

/// Gate for the `<10 GiB` small-VRAM optimization suite: strictly disabled on
/// RDNA 4 (RX 9000 series).
pub(crate) fn small_vram_suite_allowed_for(
    physical: u64,
    budget: u64,
    amd_gen: crate::host::AmdGeneration,
) -> bool {
    if amd_gen == crate::host::AmdGeneration::Rdna4 {
        return false;
    }
    is_small_vram_for(physical, budget)
}

/// Whether the active host GPU qualifies for the `<10 GiB` small-VRAM suite
/// (strictly false on RDNA 4).
pub(crate) fn is_small_vram_card() -> bool {
    let Some(host) = crate::host::host_if_initialized() else {
        return false;
    };
    let physical = host.adapter_memory();
    let budget = last_figures().map_or(0, |f| f.budget);
    small_vram_suite_allowed_for(physical, budget, host.amd_generation_kind())
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ResizeReclaimReport {
    pub(crate) retired_initial: usize,
    pub(crate) mips_dropped: usize,
    pub(crate) mips_bytes: u64,
    pub(crate) heap_spares: usize,
    pub(crate) heap_spare_bytes: u64,
    pub(crate) pager_reclaimed: usize,
    pub(crate) pool_heaps_reclaimed: usize,
    pub(crate) retired_final: usize,
}

fn run_resize_reclaim_cascade(
    mut drain_retired: impl FnMut() -> usize,
    mut trim_mips: impl FnMut() -> (usize, u64),
    mut release_spares: impl FnMut() -> (usize, u64),
    mut reclaim_pager: impl FnMut() -> usize,
    mut reclaim_pools: impl FnMut() -> usize,
) -> ResizeReclaimReport {
    // Strict cascade order:
    // 1. Drain completed deferred-release queues.
    // 2. Trim idle kept streaming mip textures (and drop resulting retirements).
    // 3. Release idle device heap spares.
    // 4. Trigger pager resting block/slot decommit reclaim.
    // 5. Reclaim replaced alias-pool heaps before creating new heaps/buffers,
    //    then sweep any newly emptied spares and settled retirements.
    let retired_initial = drain_retired();
    let (mips_dropped, mips_bytes) = trim_mips();
    let retired_after_mips = drain_retired();
    let (mut heap_spares, mut heap_spare_bytes) = release_spares();
    let pager_reclaimed = reclaim_pager();
    let pool_heaps_reclaimed = reclaim_pools();
    let retired_after_pools = drain_retired();
    let (more_spares, more_bytes) = release_spares();
    heap_spares += more_spares;
    heap_spare_bytes = heap_spare_bytes.saturating_add(more_bytes);
    ResizeReclaimReport {
        retired_initial,
        mips_dropped,
        mips_bytes,
        heap_spares,
        heap_spare_bytes,
        pager_reclaimed,
        pool_heaps_reclaimed,
        retired_final: retired_after_mips + retired_after_pools,
    }
}

/// Unified live-resize / upscaler-switch VRAM reclaim cascade.
/// Call without the presenter or submission lock held.
pub(crate) fn reclaim_for_live_resize(reason: &str) -> ResizeReclaimReport {
    crate::sparse::request_reclaim();
    let report = run_resize_reclaim_cascade(
        crate::host::drain_retired_for_resize,
        crate::mips::trim_all_kept,
        crate::heaps::release_spares,
        crate::pager::reclaim_resting,
        crate::host::reclaim_replaced_pools_now,
    );
    tracing::info!(
        reason,
        retired_initial = report.retired_initial,
        mips_dropped = report.mips_dropped,
        mips_mb = report.mips_bytes >> 20,
        heap_spares = report.heap_spares,
        heap_spare_mb = report.heap_spare_bytes >> 20,
        pager_reclaimed = report.pager_reclaimed,
        pool_heaps_reclaimed = report.pool_heaps_reclaimed,
        retired_final = report.retired_final,
        "card memory: live resize VRAM reclaim cascade completed"
    );
    report
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VramReserveMode {
    Auto,
    On,
    Off,
}

fn vram_reserve_mode() -> VramReserveMode {
    static MODE: std::sync::OnceLock<VramReserveMode> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| {
        match cinder_core::switch::word(
            "CINDER_VRAM_RESERVE",
            &["auto", "1", "on", "true", "yes", "0", "off", "false", "no"],
        ) {
            Some("1" | "on" | "true" | "yes") => VramReserveMode::On,
            Some("0" | "off" | "false" | "no") => VramReserveMode::Off,
            Some("auto") | None => VramReserveMode::Auto,
            Some(_) => VramReserveMode::Auto,
        }
    })
}
/// The bounds of [`Figures::reserve`].
const RESERVE_LEAST: u64 = 256 << 20;
const RESERVE_MOST: u64 = 1 << 30;

/// How long figures are held when no frame begins (a load).
const HELD: Duration = Duration::from_millis(50);

// Count only real DXGI LOCAL overages, on distinct consecutive frames.
// A launch cap, the target margin and a pager refusal are not evidence.
static OVER_BUDGET: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn over_budget() -> bool {
    OVER_BUDGET.load(Relaxed)
}

fn over_frames(old: u32, previous: u64, frame: u64, figures: Option<Figures>) -> u32 {
    if !figures.is_some_and(|f| f.system != 0 && f.used > f.system) {
        0
    } else if frame == previous {
        old.max(1)
    } else if frame == previous.saturating_add(1) {
        old.saturating_add(1).min(RAISE_FRAMES)
    } else {
        1
    }
}

#[test]
fn pressure_reclaim_requires_real_consecutive_local_overages() {
    let f = |used| Some(Figures { system: 20, budget: 8, physical: 20, used });
    let mut count = 0;
    for i in 1..=u64::from(RAISE_FRAMES) {
        count = over_frames(count, i - 1, i, f(21));
        assert_eq!(over_frames(count, i, i, f(21)), count);
        assert_eq!(count, i as u32);
    }
    assert_eq!(over_frames(count, 9, 10, f(20)), 0);
    assert_eq!(over_frames(count, 9, 10, None), 0);
    assert_eq!(over_frames(count, 9, 12, f(21)), 1);
}

/// The last look at the system: the frame and the time of it, what it
/// gave, and the bytes of the streamed textures' heaps then.
struct Look {
    over_frames: u32,
    frame: u64,
    at: Option<Instant>,
    figures: Option<Figures>,
    heaps: u64,
    placed_look: u64,
    pending: u64,
}

static LOOK: Mutex<Look> = Mutex::new(Look {
    over_frames: 0,
    frame: 0,
    at: None,
    figures: None,
    heaps: 0,
    placed_look: 0,
    pending: 0,
});

/// The figures of this frame and the streamed textures' heaps' bytes at the
/// look that gave them; the system is asked at the first call of a frame
/// (and after [`HELD`] where none begins). `None`: the system reports none,
/// or no host is made yet (the frame line's telemetry asks too, and must
/// not make one).
fn look() -> (Option<Figures>, u64) {
    let l = look_state();
    (l.figures, l.heaps)
}

fn look_state() -> std::sync::MutexGuard<'static, Look> {
    let host = crate::host::host_if_initialized();
    let frame = crate::frame::current();
    let mut l = LOOK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(host) = host else { return l };
    if l.at.is_some_and(|at| l.frame == frame && at.elapsed() < HELD) {
        return l;
    }
    let asked = ASKED.load(Relaxed);
    let physical = host.adapter_memory();
    l.figures = host.video_memory().map(|[system, used, ..]| Figures {
        budget: if asked == 0 { system } else { system.min(asked) },
        system,
        used,
        physical,
    });
    if l.over_frames != 0 || l.figures.is_some_and(|f| f.used > f.system) {
        let count = over_frames(l.over_frames, l.frame, frame, l.figures);
        if (count == RAISE_FRAMES) != (l.over_frames == RAISE_FRAMES) {
            OVER_BUDGET.store(count == RAISE_FRAMES, Relaxed);
        }
        l.over_frames = count;
    }
    l.heaps = crate::texheap::bytes().map_or(0, |[heaps, _]| heaps);
    l.placed_look = roll_placed_word(&PLACED_SINCE, l.pending);
    (l.frame, l.at) = (frame, Some(Instant::now()));
    add(LOOKS, 1);
    if l.figures.is_some_and(|f| f.used > f.target()) {
        add(LOOKS_OVER, 1);
    }
    l
}

/// The card's memory as the layer goes by it this frame; `None`: the
/// system reports no figures.
pub(crate) fn figures() -> Option<Figures> {
    look().0
}

/// Last available sample for logging. Calling look here could refresh the
/// budget and reset the allocation counters just to produce a report.
pub(crate) fn last_figures() -> Option<Figures> {
    LOOK.try_lock().ok()?.figures
}

/// The texture detail the player asked for (`cinder_game` `settings.rs`
/// `Target::TextureDetail`): how many levels below the title's choice every
/// streamed texture is asked for, 0 to 2. The title's own band choice is
/// replaced whole by one that takes this many bands off its answer
/// (`apps/cinder` `hooks.rs` `stream_band`); the title then drops the
/// levels through its own jobs and sets its own views. Textures loaded
/// whole with their resource have no bands and keep every level.
static TEXTURE_DROP: AtomicU64 = AtomicU64::new(0);

/// Whether the title's band choice is the layer's (`stream_band` placed).
static TEXTURE_DROP_PLACED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Streaming pressure state machine adapted from LarpCity `112379c2` (#708,
/// GPL-3.0-or-later): raises on stream refusals or card-over-target (capped
/// at [`CARD_OVER_MOST`] for VRAM-only pressure), steps down after sustained
/// calm with bounce backoff, and clears residual backoff after a full quiet
/// interval at level 0 so an unrelated later spike never pays an old penalty.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Pressure {
    pub(crate) level: u32,
    hot: u32,
    calm: u32,
    bounces: u32,
    since_lower: u32,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Sample {
    pub(crate) refused: u64,
    pub(crate) card_over: bool,
}

pub(crate) const MOST_PRESSURE: u32 = 4;
pub(crate) const CARD_OVER_MOST: u32 = 2;
const RAISE_FRAMES: u32 = 8;
const LOWER_FRAMES: u32 = 450;
const BOUNCE_FRAMES: u32 = 300;
const MOST_BOUNCES: u32 = 3;

impl Default for Pressure {
    fn default() -> Self {
        Self::NEW
    }
}

impl Pressure {
    const NEW: Pressure = Pressure {
        level: 0,
        hot: 0,
        calm: 0,
        bounces: 0,
        since_lower: u32::MAX,
    };

    pub(crate) fn step(&mut self, s: Sample) -> Option<u32> {
        self.since_lower = self.since_lower.saturating_add(1);
        let card_pressed = s.card_over && self.level < CARD_OVER_MOST;
        let pressed = s.refused > 0 || card_pressed;
        if pressed {
            self.calm = 0;
            self.hot += 1;
            if self.hot >= RAISE_FRAMES && self.level < MOST_PRESSURE {
                self.hot = 0;
                if self.since_lower <= BOUNCE_FRAMES {
                    self.bounces = (self.bounces + 1).min(MOST_BOUNCES);
                }
                self.level += 1;
                return Some(self.level);
            }
            return None;
        }
        self.hot = 0;
        if s.card_over && self.level <= CARD_OVER_MOST {
            self.calm = 0;
            return None;
        }
        if self.level == 0 {
            if self.bounces != 0 {
                self.calm += 1;
                if self.calm >= LOWER_FRAMES {
                    self.bounces = 0;
                    self.calm = 0;
                }
            }
            return None;
        }
        self.calm += 1;
        if self.calm >= LOWER_FRAMES << self.bounces {
            self.calm = 0;
            self.level -= 1;
            self.since_lower = 0;
            if self.level == 0 {
                self.bounces = self.bounces.saturating_sub(1);
            }
            return Some(self.level);
        }
        None
    }
}

#[allow(dead_code)]
pub(crate) fn adaptive_drop(level: u32, band: u32) -> u32 {
    if level == 0 {
        return 0;
    }
    match band {
        0 => level.saturating_sub(2).min(MOST_TEXTURE_DROP),
        1 => level.saturating_sub(1).min(MOST_TEXTURE_DROP),
        _ => level.min(MOST_TEXTURE_DROP),
    }
}

static PRESSURE_LEVEL: AtomicU64 = AtomicU64::new(0);
static PRESSURE_FRAME: AtomicU64 = AtomicU64::new(u64::MAX);
static PRESSURE: Mutex<(Pressure, u64, Detail)> = Mutex::new((Pressure::NEW, 0, Detail::NEW));

/// Advances streaming pressure once per title frame (`crate::frame`).
pub(crate) fn pressure_tick(frame: u64) {
    let last = PRESSURE_FRAME.load(Relaxed);
    if last == frame || PRESSURE_FRAME.compare_exchange(last, frame, Relaxed, Relaxed).is_err() {
        return;
    }
    let sample = crate::pager::pressure_sample();
    let Ok(mut g) = PRESSURE.try_lock() else { return };
    let (p, seen, detail) = &mut *g;
    let card_over = last_figures().is_some_and(|f| f.used > f.target());
    if let Some((refused_total, used, budget)) = sample {
        let refused = refused_total.saturating_sub(*seen);
        *seen = refused_total;
        if let Some(level) = p.step(Sample { refused, card_over }) {
            PRESSURE_LEVEL.store(u64::from(level), Relaxed);
            tracing::info!(
                level,
                pool_mb = used >> 20,
                budget_mb = budget >> 20,
                refused,
                card_over,
                "streaming pressure: level {level} of {MOST_PRESSURE}"
            );
        }
    }
    stream_distance_tick(detail, p.level, card_over);
}

/// Current adaptive streaming pressure level (`0..=MOST_PRESSURE`).
#[allow(dead_code)]
pub fn pressure_level() -> u32 {
    PRESSURE_LEVEL.load(Relaxed) as u32
}

/// The player's texture detail: `levels` below the title's choice.
pub fn ask_texture_drop(levels: u32) {
    let levels = levels.min(MOST_TEXTURE_DROP);
    if TEXTURE_DROP.swap(u64::from(levels), Relaxed) != u64::from(levels) {
        tracing::info!("card memory: streamed textures {levels} levels below the title's choice");
    }
}

/// The most levels [`ask_texture_drop`] takes: the bands are four, and the
/// coarsest stays.
const MOST_TEXTURE_DROP: u32 = 2;

/// The levels below the title's choice; read at every band the title
/// chooses.
pub fn texture_drop() -> u32 {
    let manual = TEXTURE_DROP.load(Relaxed) as u32;
    let auto = adaptive_drop(pressure_level(), 2);
    manual.max(auto)
}

/// Opt-in only. Band 3 is closest. Start with distant requests and
/// relax protection one band at a time on sustained refusals. Pressure::step
/// owns both recovery hysteresis and bounce backoff.
pub fn protected_drop(band: u32) -> u32 {
    protected_levels(band, TEXTURE_DROP.load(Relaxed) as u32, pressure_level())
}

fn protected_levels(band: u32, manual: u32, pressure: u32) -> u32 {
    if manual != 0 {
        return manual;
    }
    let threshold = band.clamp(1, 3);
    pressure.saturating_sub(threshold - 1).min(MOST_TEXTURE_DROP)
}

#[test]
fn protected_requests_degrade_far_first_and_recover_after_cooldown() {
    let drops = |level| [1, 2, 3].map(|b| protected_levels(b, 0, level).min(b));
    assert_eq!(drops(0), [0, 0, 0]);
    assert_eq!(drops(1), [1, 0, 0]);
    assert_eq!(drops(2), [1, 1, 0]);
    assert_eq!(drops(3), [1, 2, 1]);
    assert_eq!(drops(4), [1, 2, 2]);
    for level in 0..=MOST_PRESSURE {
        assert_eq!(protected_levels(3, 1, level), 1);
        assert_eq!(protected_levels(3, 2, level), 2);
        assert_eq!(adaptive_drop(level, 2), level.min(2)); // default hook
    }
    let mut pressure = Pressure::default();
    for _ in 0..RAISE_FRAMES {
        pressure.step(Sample { refused: 0, card_over: true });
    }
    let calm = Sample { refused: 0, card_over: false };
    for _ in 1..LOWER_FRAMES {
        assert_eq!(pressure.step(calm), None);
    }
    assert_eq!(drops(pressure.level), [1, 0, 0]);
    assert_eq!(pressure.step(calm), Some(0));
    assert_eq!(drops(pressure.level), [0; 3]);
}

/// The title's band choice is the layer's: [`ask_texture_drop`] reaches it.
pub fn texture_drop_placed() {
    TEXTURE_DROP_PLACED.store(true, Relaxed);
}

/// The texture detail's line for the menu: empty when it takes effect.
pub fn texture_drop_status() -> String {
    if TEXTURE_DROP_PLACED.load(Relaxed) {
        String::new()
    } else {
        cinder_core::i18n::text("status.texture_drop_inactive").to_owned()
    }
}

/// Whether the streamed textures' heaps may grow by `bytes`: the use, with
/// what those heaps grew by since the frame's look, stays at or under the
/// target. With no figures, they may.
pub(crate) fn may_grow(bytes: u64) -> bool {
    let (Some(f), at_look) = look() else { return true };
    let grown = crate::texheap::bytes().map_or(0, |[heaps, _]| heaps.saturating_sub(at_look));
    f.used + grown + bytes <= f.target()
}

// Serialize only the reservation and settlement with the DXGI snapshot. A driver
// allocation never holds LOOK. A successful charge stays until the next snapshot.
// If DXGI already saw an unfinished allocation, one sample can be conservative.
impl Look {
    fn reserve(&mut self, placed: &AtomicU64, bytes: u64) -> Option<PlaceReservation> {
        let res = reserve_place_with(placed, || (self.figures, self.placed_look), bytes)?;
        self.pending += res.units;
        Some(res)
    }

    fn settle(&mut self, placed: &AtomicU64, res: PlaceReservation, success: bool) {
        self.pending -= res.units;
        if !success {
            // Every rollover has carried precisely the still outstanding charges.
            release_place_word(placed, PlaceReservation { look: self.placed_look, units: res.units });
        }
    }
}

#[must_use]
pub(crate) struct Placement(Option<PlaceReservation>);

pub(crate) fn reserve_place(bytes: u64) -> Option<Placement> {
    look_state().reserve(&PLACED_SINCE, bytes).map(|r| Placement(Some(r)))
}

impl Placement {
    pub(crate) fn finish(mut self, success: bool) {
        if let Some(res) = self.0.take() {
            LOOK.lock().unwrap_or_else(|e| e.into_inner()).settle(&PLACED_SINCE, res, success);
        }
    }
}

impl Drop for Placement {
    fn drop(&mut self) {
        if let Some(res) = self.0.take() {
            LOOK.lock().unwrap_or_else(|e| e.into_inner()).settle(&PLACED_SINCE, res, false);
        }
    }
}

enum ReserveAttempt {
    Reserved(PlaceReservation),
    OverBudget,
    StaleLook,
}

fn try_reserve_for_look(
    placed: &impl PlacedWord,
    expected_look: u64,
    figures: Option<Figures>,
    bytes: u64,
) -> ReserveAttempt {
    let expected_look = expected_look & PLACED_LOOK_MASK;
    let Some(f) = figures else {
        let live_look = (placed.load_acquire() >> PLACED_UNITS_BITS) & PLACED_LOOK_MASK;
        return if live_look == expected_look {
            ReserveAttempt::Reserved(PlaceReservation {
                look: expected_look,
                units: 0,
            })
        } else {
            ReserveAttempt::StaleLook
        };
    };
    let units = bytes.div_ceil(PLACED_UNIT);
    if units > PLACED_UNITS_MASK {
        return ReserveAttempt::OverBudget;
    }
    let cap = f.budget / 10 * 8;
    let mut saw_stale = false;
    let updated = placed.update(|cur| {
        let look = (cur >> PLACED_UNITS_BITS) & PLACED_LOOK_MASK;
        if look != expected_look {
            saw_stale = true;
            return None;
        }
        saw_stale = false;
        let cur_units = cur & PLACED_UNITS_MASK;
        let Some(new_units) = cur_units
            .checked_add(units)
            .filter(|&u| u <= PLACED_UNITS_MASK)
        else {
            return None;
        };
        let total = f.used.saturating_add(new_units.saturating_mul(PLACED_UNIT));
        (total <= cap).then_some((look << PLACED_UNITS_BITS) | new_units)
    });
    match updated {
        Ok(_) => ReserveAttempt::Reserved(PlaceReservation {
            look: expected_look,
            units,
        }),
        Err(_) if saw_stale => ReserveAttempt::StaleLook,
        Err(_) => ReserveAttempt::OverBudget,
    }
}

fn reserve_place_with<W: PlacedWord>(
    placed: &W,
    mut snapshot: impl FnMut() -> (Option<Figures>, u64),
    bytes: u64,
) -> Option<PlaceReservation> {
    for _ in 0..8 {
        let (figures, expected_look) = snapshot();
        match try_reserve_for_look(placed, expected_look, figures, bytes) {
            ReserveAttempt::Reserved(res) => return Some(res),
            ReserveAttempt::OverBudget => return None,
            ReserveAttempt::StaleLook => {}
        }
    }
    None
}

fn release_place_word(placed: &impl PlacedWord, res: PlaceReservation) {
    if res.units == 0 {
        return;
    }
    let _ = placed.update(|cur| {
        let look = (cur >> PLACED_UNITS_BITS) & PLACED_LOOK_MASK;
        if look != res.look {
            return None;
        }
        let cur_units = cur & PLACED_UNITS_MASK;
        let new_units = cur_units.saturating_sub(res.units);
        Some((look << PLACED_UNITS_BITS) | new_units)
    });
}

/// Whether the host copies of the title's alias pool share memory as the
/// title's resources share pages (`crate::poolheap`): on a card whose
/// budget is under [`SHARE_UNDER`]. Sharing saves memory and nothing else,
/// so a card with room keeps a host copy of its own for each resource.
/// `CINDER_ALIAS_SHARE=1` or `0` says it for the run, whatever the card.
pub(crate) fn share_pool() -> bool {
    static ASKED: std::sync::LazyLock<Option<bool>> =
        std::sync::LazyLock::new(|| match std::env::var("CINDER_ALIAS_SHARE").as_deref() {
            Ok("1") => Some(true),
            Ok("0") => Some(false),
            _ => None,
        });
    // By the first figures there are, and then for the run: the budget
    // moves while the title runs, and a pool laid out is not taken apart.
    static BY_BUDGET: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    ASKED.unwrap_or_else(|| match BY_BUDGET.get() {
        Some(&share) => share,
        None => figures().is_some_and(|f| *BY_BUDGET.get_or_init(|| f.budget < SHARE_UNDER)),
    })
}

/// Whether the small host copies are packed into heaps they share
/// (`crate::copyheaps`): on an AMD card whose budget is under
/// [`SHARE_UNDER`], on Windows ([`packs_on`]), where a committed buffer of
/// 64 KiB takes 256 KiB. Packing saves memory and nothing else, so other
/// cards make each copy committed. `CINDER_PACK_COPIES=1` or `0` says it for
/// the run, whatever the card.
pub(crate) fn pack_copies() -> bool {
    static ASKED: std::sync::LazyLock<Option<bool>> =
        std::sync::LazyLock::new(|| match std::env::var("CINDER_PACK_COPIES").as_deref() {
            Ok("1") => Some(true),
            Ok("0") => Some(false),
            _ => None,
        });
    // By the first figures there are, and then for the run, as
    // [`share_pool`].
    static BY_CARD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    ASKED.unwrap_or_else(|| match BY_CARD.get() {
        Some(&pack) => pack,
        None => figures().is_some_and(|f| {
            *BY_CARD.get_or_init(|| {
                packs_on(crate::host::host().is_some_and(|h| h.is_amd()), crate::host::on_wine(), f.budget)
            })
        }),
    })
}

/// [`pack_copies`]' rule by the card: an AMD card's, with a budget under
/// [`SHARE_UNDER`], on Windows' own driver. Under Wine the calls go to
/// vkd3d-proton, whose small committed buffers were not measured, so there
/// each copy stays committed (`CINDER_PACK_COPIES=1` still packs them).
fn packs_on(amd: bool, wine: bool, budget: u64) -> bool {
    amd && !wine && budget < SHARE_UNDER
}

/// The budget under which the alias pool's host copies share memory
/// ([`share_pool`]): as a Series S, with a host copy each, the layer held
/// 9.4 to 9.7 GB on the card. (The system's budget is under the card's
/// size: a card of 10 GB has about 9.)
const SHARE_UNDER: u64 = 10 << 30;

const PLACED_UNIT: u64 = 4096;
const PLACED_UNITS_BITS: u32 = 40;
const PLACED_UNITS_MASK: u64 = (1 << PLACED_UNITS_BITS) - 1;
const PLACED_LOOK_BITS: u32 = 64 - PLACED_UNITS_BITS;
const PLACED_LOOK_MASK: u64 = (1 << PLACED_LOOK_BITS) - 1;

trait PlacedWord {
    fn load_acquire(&self) -> u64;
    fn update(&self, f: impl FnMut(u64) -> Option<u64>) -> Result<u64, u64>;
}

impl PlacedWord for AtomicU64 {
    fn load_acquire(&self) -> u64 {
        self.load(Acquire)
    }

    fn update(&self, f: impl FnMut(u64) -> Option<u64>) -> Result<u64, u64> {
        self.fetch_update(AcqRel, Acquire, f)
    }
}

/// An active budget reservation from [`reserve_place`], tied to the look
/// active when it was issued so stale releases after a fresh look are no-ops.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PlaceReservation {
    look: u64,
    units: u64,
}

/// The current look generation (upper 24 bits) and [`PLACED_UNIT`]s reserved
/// since the last look at the system (lower 40 bits).
static PLACED_SINCE: AtomicU64 = AtomicU64::new(0);

#[cfg(test)]
fn reset_placed_word(placed: &impl PlacedWord) -> u64 {
    roll_placed_word(placed, 0)
}

fn roll_placed_word(placed: &impl PlacedWord, pending: u64) -> u64 {
    debug_assert!(pending <= PLACED_UNITS_MASK);
    let mut next_look = 0;
    let _ = placed.update(|cur| {
        next_look = ((cur >> PLACED_UNITS_BITS).wrapping_add(1)) & PLACED_LOOK_MASK;
        Some((next_look << PLACED_UNITS_BITS) | pending)
    });
    next_look
}

// What was given up and what went past the target, since the last line.
const LOOKS: usize = 0;
const LOOKS_OVER: usize = 1;
/// Kept textures dropped for the target, and their bytes.
pub(crate) const KEPT_DROPPED: usize = 2;
pub(crate) const KEPT_DROPPED_BYTES: usize = 3;
/// Textures placed in a heap made past the target (no room in the heaps
/// there were), and textures larger than a heap, given one of their own.
pub(crate) const PAST_TARGET: usize = 4;
pub(crate) const OWN_HEAP: usize = 5;
/// Streamed textures placed; those of them placed on 4 KiB, and the bytes
/// that took less than the default alignment would have
/// (`crate::texheap`).
pub(crate) const PLACED: usize = 6;
pub(crate) const PLACED_SMALL: usize = 7;
pub(crate) const PLACED_SMALL_SAVED: usize = 8;
const COUNTS: usize = 9;

static COUNT: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];

/// Counts `n` of `what` (one of the constants above).
pub(crate) fn add(what: usize, n: u64) {
    COUNT[what].fetch_add(n, Relaxed);
}

fn format_staging_placements(
    [card_mapped, upload_fallback, upload_over_budget]: [u64; 3],
) -> String {
    format!(
        "; staging placed: {card_mapped} card-mapped, {upload_fallback} upload fallback, {upload_over_budget} upload \
         over-budget"
    )
}

fn format_no_figures_line(staging: [u64; 3]) -> String {
    format!(
        "; the card's budget: the system reports no figures, so nothing is bounded{}",
        format_staging_placements(staging)
    )
}

/// The budget's part of the account's line (`crate::hostmem` `line`), with
/// `kept` bytes of kept textures and the account `a`; the counts are since
/// the last call.
pub(crate) fn line(a: &crate::hostmem::Account, kept: u64) -> String {
    let c: [u64; COUNTS] = std::array::from_fn(|i| COUNT[i].swap(0, Relaxed));
    let staging = crate::staging::take_placement_counts();
    let mb = |b: u64| b >> 20;
    let Some(f) = figures() else {
        return format_no_figures_line(staging);
    };
    let mut by = [0u64; CLASSES.len()];
    for (pool, bytes) in a.largest(crate::hostmem::Place::Card) {
        by[class(pool) as usize] += bytes;
    }
    // The kept textures are the streamed pool's cache; the heaps' free
    // space is nobody's.
    let kept = kept.min(by[Class::TitleDemand as usize]);
    by[Class::TitleDemand as usize] -= kept;
    by[Class::Cache as usize] += kept + a.free[crate::hostmem::Place::Card as usize];
    let named: u64 = by.iter().sum();
    by[Class::Required as usize] += f.used.saturating_sub(named);
    let classes = CLASSES.iter().map(|&(class, name)| format!("{name} {}", mb(by[class as usize]))).collect::<Vec<_>>().join(", ");
    let heaps = crate::texheap::blocks().map_or(String::new(), |[blocks, pooled, all]| {
        format!(
            "; the streamed textures' heaps: {blocks} of {} MB, {} MB in heaps of one texture",
            mb(crate::texheap::BLOCK),
            mb(all.saturating_sub(pooled))
        )
    });
    let staging_text = format_staging_placements(staging);
    let [held, held_bytes, held_peak, _, held_total] = crate::host::held_for_lists();
    let held_text = if held_total > 0 {
        format!(
            "; held for live lists: {held} ({} MB, peak {} MB, total {} MB)",
            mb(held_bytes),
            mb(held_peak),
            mb(held_total)
        )
    } else {
        String::new()
    };
    format!(
        "; the card's budget: target {} of a budget of {}{}, the use {} it by {}; by class: {classes} (what no pool names \
         is with the required){heaps}; since the last line: {} of {} looks over the target, {} kept textures dropped for \
         it ({} MB), {} textures placed in a heap made past it, {} given a heap of their own; of {} streamed textures \
         placed {} on 4 KiB, {} MB less than at 64 KiB{staging_text}{held_text}",
        mb(f.target()),
        mb(f.budget),
        if f.budget < f.system { " (--card-budget)" } else { "" },
        if f.used > f.target() { "over" } else { "under" },
        mb(f.used.abs_diff(f.target())),
        c[LOOKS_OVER],
        c[LOOKS],
        c[KEPT_DROPPED],
        mb(c[KEPT_DROPPED_BYTES]),
        c[PAST_TARGET],
        c[OWN_HEAP],
        c[PLACED],
        c[PLACED_SMALL],
        mb(c[PLACED_SMALL_SAVED]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_placements_survive_rollover_and_settle_once() {
        let budget = 8u64 << 30;
        let placed = AtomicU64::new(PLACED_LOOK_MASK << PLACED_UNITS_BITS);
        let mut l = Look {
            over_frames: 0, frame: 0, at: None, heaps: 0, placed_look: PLACED_LOOK_MASK, pending: 0,
            figures: Some(Figures { system: budget, budget, used: budget / 10 * 8 - (40 << 20), physical: budget }),
        };
        let a = l.reserve(&placed, 32 << 20).unwrap();
        for _ in 0..2 {
            l.placed_look = roll_placed_word(&placed, l.pending);
            assert!(l.reserve(&placed, 16 << 20).is_none());
        }
        let b = l.reserve(&placed, 8 << 20).unwrap();
        l.settle(&placed, a, false);
        assert_eq!(placed.load_acquire() & PLACED_UNITS_MASK, b.units);
        l.settle(&placed, b, true);
        assert_eq!(l.pending, 0);
        assert_eq!(placed.load_acquire() & PLACED_UNITS_MASK, b.units);
        l.placed_look = roll_placed_word(&placed, l.pending);
        assert_eq!(placed.load_acquire() & PLACED_UNITS_MASK, 0);
        assert!(l.reserve(&placed, u64::MAX).is_none());
    }

    #[test]
    fn failed_place_reservation_refunds_budget_within_same_look() {
        let placed = AtomicU64::new(0);
        let budget = 8u64 << 30;
        let cap = budget / 10 * 8;
        let figures = Some(Figures {
            system: budget,
            budget,
            used: cap - (40 << 20),
            physical: budget,
        });

        let res_32 = reserve_place_with(&placed, || (figures, 0), 32 << 20)
            .expect("32 MiB fits under 40 MiB headroom");
        assert!(
            reserve_place_with(&placed, || (figures, 0), 16 << 20).is_none(),
            "held 32 MiB reservation must block another 16 MiB within 40 MiB headroom"
        );

        release_place_word(&placed, res_32);

        let res_16a = reserve_place_with(&placed, || (figures, 0), 16 << 20)
            .expect("releasing failed 32 MiB reservation must unblock 16 MiB");
        let res_16b = reserve_place_with(&placed, || (figures, 0), 16 << 20)
            .expect("second 16 MiB fits under 40 MiB headroom");
        assert!(reserve_place_with(&placed, || (figures, 0), 16 << 20).is_none());
        release_place_word(&placed, res_16a);
        release_place_word(&placed, res_16b);
        assert_eq!(placed.load(Relaxed) & PLACED_UNITS_MASK, 0);
    }

    #[test]
    fn stale_place_reservation_after_reset_does_not_refund_new_look() {
        let placed = AtomicU64::new(0);
        let budget = 8u64 << 30;
        let cap = budget / 10 * 8;
        let figures = Some(Figures {
            system: budget,
            budget,
            used: cap - (40 << 20),
            physical: budget,
        });

        let stale =
            reserve_place_with(&placed, || (figures, 0), 32 << 20).expect("32 MiB fits in look 0");
        let look1 = reset_placed_word(&placed);
        assert_eq!(look1, 1);

        let current = reserve_place_with(&placed, || (figures, look1), 16 << 20)
            .expect("16 MiB fits in look 1");
        release_place_word(&placed, stale);

        assert_eq!(
            placed.load(Relaxed) & PLACED_UNITS_MASK,
            (16 << 20) / PLACED_UNIT,
            "stale release from look 0 must not refund or underflow look 1"
        );
        assert!(
            reserve_place_with(&placed, || (figures, look1), 32 << 20).is_none(),
            "look 1 must retain its 16 MiB reservation after stale release"
        );

        release_place_word(&placed, current);
        assert_eq!(placed.load(Relaxed) & PLACED_UNITS_MASK, 0);
    }

    #[test]
    fn reserve_place_without_figures_allows_placement_and_ignores_release() {
        let placed = AtomicU64::new(0);
        let res = reserve_place_with(&placed, || (None, 0), 32 << 20)
            .expect("no-figures path permits placement");
        assert_eq!(res, PlaceReservation { look: 0, units: 0 });
        assert_eq!(placed.load(Relaxed), 0);
        release_place_word(&placed, res);
        assert_eq!(placed.load(Relaxed), 0);
    }

    #[test]
    fn no_figures_line_reports_staging_placements() {
        let line = format_no_figures_line([3, 1, 2]);
        assert!(
            line.contains(
                "; staging placed: 3 card-mapped, 1 upload fallback, 2 upload over-budget"
            ),
            "{line}"
        );
    }

    #[test]
    fn concurrent_stale_figures_cannot_reserve_against_tighter_new_look() {
        use std::sync::{Arc, Barrier};

        let budget = 8u64 << 30;
        let cap = budget / 10 * 8;
        let loose = Figures { system: budget, budget, used: cap - (40 << 20), physical: budget };
        let tight = Figures { system: budget, budget, used: cap - (8 << 20), physical: budget };

        for _ in 0..64 {
            let placed = Arc::new(AtomicU64::new(0));
            let state = Arc::new(Mutex::new((Some(loose), 0u64)));
            let gate = Arc::new(Barrier::new(2));

            let p1 = Arc::clone(&placed);
            let s1 = Arc::clone(&state);
            let g1 = Arc::clone(&gate);
            let refresher = std::thread::spawn(move || {
                g1.wait();
                let mut guard = s1.lock().unwrap();
                let new_look = reset_placed_word(&*p1);
                *guard = (Some(tight), new_look);
            });

            let p2 = Arc::clone(&placed);
            let s2 = Arc::clone(&state);
            let g2 = Arc::clone(&gate);
            let reserver = std::thread::spawn(move || {
                g2.wait();
                reserve_place_with(&*p2, || *s2.lock().unwrap(), 32 << 20)
            });

            refresher.join().expect("refresher");
            if let Some(res) = reserver.join().expect("reserver") {
                assert_eq!(
                    res.look, 0,
                    "stale 40 MiB snapshot must never reserve 32 MiB against tighter look 1"
                );
            }
        }
    }

    #[test]
    fn concurrent_stale_release_does_not_corrupt_new_look_reservation() {
        use std::sync::{Arc, Barrier};

        let budget = 8u64 << 30;
        let cap = budget / 10 * 8;
        let loose = Figures { system: budget, budget, used: cap - (40 << 20), physical: budget };

        for _ in 0..64 {
            let placed = Arc::new(AtomicU64::new(0));
            let state = Arc::new(Mutex::new((Some(loose), 0u64)));
            let look0_res = reserve_place_with(&*placed, || (Some(loose), 0), 32 << 20)
                .expect("look 0 reservation fits");
            let gate = Arc::new(Barrier::new(2));

            let p1 = Arc::clone(&placed);
            let g1 = Arc::clone(&gate);
            let releaser = std::thread::spawn(move || {
                g1.wait();
                release_place_word(&*p1, look0_res);
            });

            let p2 = Arc::clone(&placed);
            let s2 = Arc::clone(&state);
            let g2 = Arc::clone(&gate);
            let refresher = std::thread::spawn(move || {
                g2.wait();
                let new_look = {
                    let mut guard = s2.lock().unwrap();
                    let next = reset_placed_word(&*p2);
                    *guard = (Some(loose), next);
                    next
                };
                reserve_place_with(&*p2, || (Some(loose), new_look), 16 << 20)
                    .expect("16 MiB fits in look 1")
            });

            releaser.join().expect("releaser");
            let look1_res = refresher.join().expect("refresher");
            assert_eq!(look1_res.look, 1);
            assert_eq!(
                placed.load_acquire() & PLACED_UNITS_MASK,
                (16 << 20) / PLACED_UNIT,
                "stale look 0 release must never reduce look 1 reserved units"
            );
        }
    }

    #[test]
    fn copies_are_packed_only_on_an_amd_card_short_of_memory() {
        let gb = |n: u64| n << 30;
        // An 8 GB AMD card (a budget of about 6.5 to 7.4 GB): packed.
        assert!(packs_on(true, false, gb(6) + (512 << 20)));
        assert!(packs_on(true, false, gb(10) - 1));
        // A larger AMD card, and any other vendor's: as before.
        assert!(!packs_on(true, false, gb(10)));
        assert!(!packs_on(true, false, gb(15)));
        assert!(!packs_on(false, false, gb(6)));
        assert!(!packs_on(false, false, gb(23)));
    }

    #[test]
    fn copies_are_not_packed_by_default_under_wine() {
        let gb = |n: u64| n << 30;
        // The same 8 GB AMD card under vkd3d-proton: not measured there, so
        // as before.
        assert!(!packs_on(true, true, gb(6) + (512 << 20)));
        assert!(!packs_on(true, true, gb(10) - 1));
        assert!(!packs_on(false, true, gb(6)));
    }

    #[test]
    fn old_bounces_expire_only_after_a_full_quiet_interval_at_zero() {
        const CALM: Sample = Sample { refused: 0, card_over: false };
        const PRESSED: Sample = Sample { refused: 1, card_over: false };
        let run = |p: &mut Pressure, s: Sample, n: u32| -> Vec<u32> {
            (0..n).filter_map(|_| p.step(s)).collect()
        };
        let mut p = Pressure { level: 1, bounces: MOST_BOUNCES, ..Pressure::NEW };
        assert_eq!(run(&mut p, CALM, LOWER_FRAMES << MOST_BOUNCES), [0]);
        assert_eq!(p.bounces, MOST_BOUNCES - 1);
        assert!(run(&mut p, CALM, LOWER_FRAMES - 1).is_empty());
        assert!(p.bounces > 0);
        assert_eq!(p.step(PRESSED), None);
        assert!(run(&mut p, CALM, LOWER_FRAMES - 1).is_empty());
        assert!(p.bounces > 0);
        assert_eq!(p.step(CALM), None);
        assert_eq!(p.bounces, 0);
        assert_eq!(run(&mut p, PRESSED, RAISE_FRAMES), [1]);
        assert_eq!(run(&mut p, CALM, LOWER_FRAMES), [0]);
    }

    #[test]
    fn vram_reserve_classifies_by_physical_vram_and_guards_low_budgets() {
        let gib = |n: u64| n << 30;
        let mib = |n: u64| n << 20;
        let fig = |physical: u64, budget: u64| Figures { system: budget, budget, used: 0, physical };
        let base_only = |budget: u64| budget - (budget / 16).max(MARGIN_LEAST);

        // < 10 GiB physical VRAM gets RESERVE_EXTRA in Auto mode.
        for phys_gib in [4, 6, 8] {
            let b = gib(phys_gib) - mib(512);
            let f = fig(gib(phys_gib), b);
            assert_eq!(f.target_for_mode(VramReserveMode::Auto), base_only(b) - RESERVE_EXTRA, "{phys_gib} GiB");
            assert_eq!(f.target_for_mode(VramReserveMode::Off), base_only(b), "{phys_gib} GiB off");
        }
        // >= 10 GiB physical VRAM does NOT get RESERVE_EXTRA in Auto even when DXGI budget dips < 10 GiB.
        for (phys_gib, budget) in [
            (10, gib(9)),
            (12, gib(9) + mib(512)),
            (16, gib(15)),
            (24, gib(22)),
        ] {
            let f = fig(gib(phys_gib), budget);
            assert_eq!(f.target_for_mode(VramReserveMode::Auto), base_only(budget), "{phys_gib} GiB dipped");
            assert_eq!(f.target_for_mode(VramReserveMode::On), base_only(budget) - RESERVE_EXTRA, "{phys_gib} GiB on");
        }
        // When physical is unknown (0), Auto falls back to budget < 10 GiB.
        assert_eq!(fig(0, gib(8)).target_for_mode(VramReserveMode::Auto), base_only(gib(8)) - RESERVE_EXTRA);
        assert_eq!(fig(0, gib(12)).target_for_mode(VramReserveMode::Auto), base_only(gib(12)));

        // Low budgets never collapse to zero and skip RESERVE_EXTRA when budget is too small.
        assert_eq!(fig(gib(4), mib(256)).target_for_mode(VramReserveMode::Auto), mib(128));
        assert_eq!(fig(gib(4), mib(256)).target_for_mode(VramReserveMode::On), mib(128));
        assert_eq!(fig(gib(4), mib(512)).target_for_mode(VramReserveMode::Auto), mib(256));
        assert_eq!(fig(gib(4), mib(512)).target_for_mode(VramReserveMode::On), mib(256));
        assert_eq!(fig(gib(4), gib(1)).target_for_mode(VramReserveMode::Auto), mib(512));
        assert_eq!(fig(gib(16), gib(1)).target_for_mode(VramReserveMode::Auto), mib(768));
    }

    #[test]
    fn small_vram_suite_disables_rdna4_and_classifies_under_10_gib() {
        use crate::host::AmdGeneration;
        let gib = |n: u64| n << 30;
        assert!(is_small_vram_for(gib(8), gib(16)));
        assert!(!is_small_vram_for(gib(10), gib(8)));
        assert!(!is_small_vram_for(gib(20), gib(8)));
        assert!(is_small_vram_for(0, gib(8)));
        assert!(!is_small_vram_for(0, gib(12)));

        assert!(small_vram_suite_allowed_for(gib(8), gib(7), AmdGeneration::Rdna3));
        assert!(small_vram_suite_allowed_for(gib(8), gib(7), AmdGeneration::Rdna2));
        assert!(small_vram_suite_allowed_for(gib(8), gib(7), AmdGeneration::Other));
        assert!(!small_vram_suite_allowed_for(gib(8), gib(7), AmdGeneration::Rdna4));
        assert!(!small_vram_suite_allowed_for(gib(16), gib(15), AmdGeneration::Rdna3));
    }

    #[test]
    fn live_resize_reclaim_cascade_runs_in_strict_order() {
        let order = std::cell::RefCell::new(Vec::new());
        let report = run_resize_reclaim_cascade(
            || {
                order.borrow_mut().push("retired");
                2
            },
            || {
                order.borrow_mut().push("mips");
                (3, 64 << 20)
            },
            || {
                order.borrow_mut().push("heap_spares");
                (1, 32 << 20)
            },
            || {
                order.borrow_mut().push("pager");
                4
            },
            || {
                order.borrow_mut().push("pool_heaps");
                5
            },
        );
        assert_eq!(
            order.into_inner(),
            vec!["retired", "mips", "retired", "heap_spares", "pager", "pool_heaps", "retired", "heap_spares"]
        );
        assert_eq!(report.retired_initial, 2);
        assert_eq!(report.mips_dropped, 3);
        assert_eq!(report.mips_bytes, 64 << 20);
        assert_eq!(report.heap_spares, 2);
        assert_eq!(report.heap_spare_bytes, 64 << 20);
        assert_eq!(report.pager_reclaimed, 4);
        assert_eq!(report.pool_heaps_reclaimed, 5);
        assert_eq!(report.retired_final, 4);
    }
}

/// Runtime-only multiplier on the title's squared distance. Use the
/// active, grid-rounded scale, never an uncommitted settings choice.
static STREAM_DISTANCE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1.0f32.to_bits());

pub fn stream_distance() -> f32 {
    f32::from_bits(STREAM_DISTANCE.load(Relaxed))
}

fn stream_distance_for(asked: Option<bool>, dedicated: u64, scale: f32) -> f32 {
    if asked.unwrap_or(dedicated >= 11 << 30) && scale > 0.0 && scale < 1.0 {
        scale.max(1.0 / 3.0).powi(2)
    } else { 1.0 }
}

struct Detail {
    target: u32,
    strength: u32,
    candidate: u32,
    calm: u32,
}

impl Detail {
    // Strength in 60ths. Shed compensation over 30 frames, restore it over 60.
    const NEW: Self = Self { target: 60, strength: 60, candidate: 60, calm: 0 };

    fn step(&mut self, level: u32, over: bool) -> f32 {
        let wanted = if over || level >= 2 { 0 } else if level == 1 { 30 } else { 60 };
        if wanted != self.candidate {
            self.candidate = wanted;
            self.calm = 0;
        }
        if wanted <= self.target {
            self.target = wanted;
            self.calm = 0;
        } else {
            self.calm += 1;
            if self.calm >= 120 {
                self.target = wanted;
                self.calm = 0;
            }
        }
        if self.strength > self.target {
            self.strength = self.strength.saturating_sub(2).max(self.target);
        } else if self.strength < self.target {
            self.strength += 1;
        }
        self.strength as f32 / 60.0
    }
}

fn stream_distance_tick(detail: &mut Detail, level: u32, card_over: bool) {
    static ASK: std::sync::LazyLock<Option<bool>> = std::sync::LazyLock::new(|| {
        match std::env::var("CINDER_STREAM_OUTPUT_DETAIL").ok().as_deref().map(str::trim) {
            Some("1") => Some(true),
            Some("0") => Some(false),
            _ => None, // auto
        }
    });
    static DEDICATED: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    let Some(host) = crate::host::host_if_initialized() else { return };
    let dedicated = *DEDICATED.get_or_init(|| host.adapter_memory());
    let scale = crate::mip_bias::render_ratio().unwrap_or(1.0);
    let base = stream_distance_for(*ASK, dedicated, scale);
    let factor = if ASK.is_none() && dedicated >= 11 << 30 {
        let before = detail.target;
        let strength = detail.step(level, card_over);
        if detail.target != before {
            tracing::info!(level, card_over, compensation_pct = detail.target * 100 / 60,
                "streaming: output detail target changed");
        }
        base + (1.0 - base) * (1.0 - strength)
    } else { base };
    if factor.to_bits() != STREAM_DISTANCE.load(Relaxed) {
        STREAM_DISTANCE.store(factor.to_bits(), Relaxed);
    }
}

#[test]
fn output_detail_only_adjusts_active_downscaling() {
    let threshold = 11 << 30;
    assert_eq!(stream_distance_for(None, threshold - 1, 0.5), 1.0);
    assert_eq!(stream_distance_for(None, threshold, 0.5), 0.25);
    assert_eq!(stream_distance_for(Some(false), 20 << 30, 0.5), 1.0);
    assert_eq!(stream_distance_for(Some(true), 0, 0.1), (1.0f32 / 3.0).powi(2));
    for s in [1.0, 2.0, f32::NAN, 0.0, -1.0] { assert_eq!(stream_distance_for(Some(true), 0, s), 1.0); }
}

#[test]
fn automatic_output_detail_fades_and_requires_sustained_relief() {
    let mut d = Detail::NEW;
    let base = stream_distance_for(None, 20 << 30, 2560.0 / 3840.0);
    assert!((base - 4.0/9.0f32).abs() < 1e-6);
    assert_eq!(d.step(0, false), 1.0);
    assert!(d.step(1, false) < 1.0);
    for _ in 0..30 { d.step(1, false); }
    assert_eq!(d.step(1, false), 0.5);
    for _ in 0..30 { d.step(2, false); }
    assert_eq!(d.step(2, false), 0.0);
    for _ in 0..119 { assert_eq!(d.step(1, false), 0.0); }
    for _ in 0..119 { assert_eq!(d.step(0, false), 0.0); }
    assert_eq!(d.step(0, true), 0.0);
    for _ in 0..119 { assert_eq!(d.step(0, false), 0.0); }
    for _ in 0..60 { d.step(0, false); }
    assert_eq!(d.step(0, false), 1.0);
    for _ in 0..30 { d.step(0, true); }
    assert_eq!(d.strength, 0);
}
