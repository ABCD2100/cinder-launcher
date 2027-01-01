//! Host pipelines are made by workers, from the start on: every pipeline
//! the list of an earlier run names ([`listed`], `super::created`) and
//! every one the title creates is queued at once, and the title is kept at
//! its menu until the queue is empty ([`holding_input`]), with the count
//! across the top of the picture ([`progress`]). Translating a shader and
//! the host driver's compile take from milliseconds to seconds each, and
//! the title draws with any of its 84,000 pipelines with no word before:
//! made at the first draw, each held the title's thread for its making
//! (one run: 1,050 first uses in 19 minutes of driving, 809 made by
//! title threads).
//!
//! A draw or dispatch whose pipeline is still not made (a first run has no
//! list, and the title creates its second batch 23 s before its world)
//! asks for it ahead of the queue and waits ([`ready`]).
//!
//! By default, a graphics pipeline made before any draw asked for it is released as
//! soon as it is made ([`Pending::make`]): what its making leaves is its
//! cached blob on disk (`super::blobs`), compiled if the host had none or
//! refused the one it had, and the first draw with it makes it again from
//! that blob, in milliseconds, on the thread that asks ([`claim`]). Kept
//! alive, each of the 95,000 held its own cache of the driver's code and
//! its SPIR-V in the host's memory for the whole run (11.7 GB resident in
//! one run, the size of the blobs on disk), for the few thousand a
//! session draws with. Set `keep_graphics_pipelines = on` or
//! `CINDER_KEEP_GRAPHICS_PIPELINES=1` to retain those pipelines through first use.
//!
//! A compute pipeline is kept from its making on, as the title holds its
//! own: it creates each of its few thousand before its world. They are the
//! slowest to make again from a blob, a thread that dispatches with one not
//! made makes it itself, and a dispatch dropped meanwhile loses what later
//! passes and frames read ([`Pending::lasting`]). With `CINDER_DEFER_CACHED_COMPUTE=1`
//! and a supported title watchdog, an existing cached compute pipeline is
//! loaded on first dispatch. Newly compiled compute pipelines stay resident.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::Shader;

pub(super) mod neighbours;
pub(super) mod observe;
#[path = "precompile_guard.rs"]
pub(super) mod precompile_guard;
pub(crate) mod trace;
use super::host::{GraphicsState, HostPipeline};

/// What a host pipeline is made from, and the host pipeline once made.
pub(crate) struct Pending {
    shaders: Vec<Arc<Shader>>,
    pub(crate) graphics: Option<Arc<GraphicsState>>,
    trace: trace::Timeline,
    queue_state: AtomicU8,
    /// The worker making it now, as its index plus one; 0 while no worker
    /// is ([`Queue::pop`] sets it, the worker clears it when done): whose
    /// priority a thread that waits for it raises ([`boost_maker`]).
    maker: AtomicU32,
    made: OnceLock<Option<HostPipeline>>,
    /// What identifies it across runs (shader containers and state).
    key: String,
    /// The frame a draw or dispatch first asked for it in ([`first_ask`]).
    asked: AtomicU64,
    /// It was made with nothing asking for it and released
    /// ([`Pending::make`]): the title's creation of it queues it no more
    /// ([`queue`]), the first draw or dispatch with it does.
    warmed: AtomicBool,
    /// Created by the title during its world's load (after the menu's hold,
    /// before the render phases): made and kept, since the world draws it
    /// within seconds ([`created`]).
    world: AtomicBool,
    /// Draws and dispatches dropped while it was being made: how many, the
    /// first and the last frame ([`note_dropped`]).
    #[cfg(feature = "diagnostics")]
    dropped: Mutex<Option<(u64, u64, u64)>>,
    /// A budgeted wait already dropped a draw or dispatch with this
    /// pipeline: never budget-drop it again (`ready` waits in full), so a
    /// one-time draw unknown to [`Pending::lasting`] can only be lost once
    /// per pipeline, not forever (#335).
    dropped_once: AtomicBool,
    /// Set before publishing None for an intentional shader exclusion only.
    left_out: AtomicBool,
    /// The quad mask variant of this one's pipeline ([`Pending::quad_of`]),
    /// made with its graphics state.
    base: Option<Arc<Pending>>,
    /// One of its shaders draws the title's shadows, by its name
    /// ([`Pending::draws_shadows`]); found at the first look.
    shadow: OnceLock<bool>,
    /// Its pixel program is one of the title's culling passes, by its name
    /// ([`Pending::draws_cull_chain`]); found at the first look.
    cull: OnceLock<bool>,
}

// SAFETY: D3D12 objects are free-threaded; the graphics state (whose input
// elements point into its own names) is only read after creation.
unsafe impl Send for Pending {}
// SAFETY: as above.
unsafe impl Sync for Pending {}

impl Pending {
    pub(crate) fn new(shaders: Vec<Arc<Shader>>, graphics: Option<Arc<GraphicsState>>) -> Pending {
        let described = graphics.as_deref().map(GraphicsState::describe);
        Self::new_described(shaders, graphics, described.as_deref().unwrap_or(""))
    }

    pub(crate) fn new_described(
        shaders: Vec<Arc<Shader>>,
        graphics: Option<Arc<GraphicsState>>,
        described: &str,
    ) -> Pending {
        let key = key_of_described(shaders.iter().map(|s| (s.stage, s.hash.as_str())), described);
        Pending {
            shaders,
            graphics,
            trace: trace::Timeline::default(),
            queue_state: AtomicU8::new(NOT_QUEUED),
            maker: AtomicU32::new(0),
            made: OnceLock::new(),
            key,
            asked: AtomicU64::new(u64::MAX),
            warmed: AtomicBool::new(false),
            world: AtomicBool::new(false),
            #[cfg(feature = "diagnostics")]
            dropped: Mutex::new(None),
            dropped_once: AtomicBool::new(false),
            left_out: AtomicBool::new(false),
            base: None,
            shadow: OnceLock::new(),
            cull: OnceLock::new(),
        }
    }

    /// What the quad mask variant of `base`'s host pipeline is made from
    /// (`super::quad_pipeline`): the same shaders and graphics state, and a key
    /// of its own.
    pub(crate) fn quad_of(base: &Arc<Pending>) -> Pending {
        Pending {
            shaders: base.shaders.clone(),
            graphics: None,
            trace: trace::Timeline::default(),
            queue_state: AtomicU8::new(NOT_QUEUED),
            maker: AtomicU32::new(0),
            made: OnceLock::new(),
            key: quad_key(&base.key),
            asked: AtomicU64::new(u64::MAX),
            warmed: AtomicBool::new(false),
            world: AtomicBool::new(false),
            #[cfg(feature = "diagnostics")]
            dropped: Mutex::new(None),
            dropped_once: AtomicBool::new(false),
            left_out: AtomicBool::new(false),
            base: Some(base.clone()),
            shadow: OnceLock::new(),
            cull: OnceLock::new(),
        }
    }

    /// What identifies it across runs ([`key_of`]).
    pub(crate) fn key(&self) -> &str {
        &self.key
    }

    #[inline]
    fn first_ask(&self, frame: u64) -> bool {
        self.asked.load(Ordering::Relaxed) == u64::MAX
            && self.asked.compare_exchange(u64::MAX, frame, Ordering::Relaxed, Ordering::Relaxed).is_ok()
    }

    /// Latch failure before entering the queue or the compiler.
    fn refuse_if_lost(&self) -> bool {
        self.refuse_when(crate::host::device_lost())
    }

    fn refuse_when(&self, lost: bool) -> bool {
        if !lost { return false; }
        let _ = self.made.set(None);
        // Pair with the wait predicate. Neither QUEUE nor a driver lock
        // is held on this path. Already queued jobs still retire normally.
        let (lock, done) = &DONE;
        let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
        done.notify_all();
        true
    }

    /// Makes the host pipeline, and keeps it if it is a compute pipeline,
    /// if a draw has asked for it or if it cannot be made (which is kept
    /// as the answer); a graphics pipeline nothing has asked for is
    /// released, its blob on disk, and stands as not queued again. That
    /// choice is made under the queue's lock, where a first ask queues it
    /// ([`start`]): an ask before the choice is seen by it, and one after
    /// finds the pipeline not queued.
    fn make(&self, worker: u32) {
        if self.refuse_if_lost() { return; }
        let visit = observe::Build::begin(self, worker);
        if self.made.get().is_some() {
            visit.finish(self, "already");
            return;
        }
        // The driver's compiler crashed on this pipeline before: never made,
        // without waking a worker. Ported from RedHex, from eikkapine/jaxe
        // amd 09023980 (cinder #208: amdxc64.dll+0x861b9f).
        if is_bad_key(&self.key) {
            SKIPPED_BAD.fetch_add(1, Ordering::Relaxed);
            tracing::warn!(pipeline = %self.key, shaders = ?self.shaders, "pipeline: not made, the driver's compiler crashed on it before (CINDER_WARM_BAD=0: the list is unread)");
            let published = self.made.set(None).is_ok();
            visit.finish(self, if published { "bad" } else { "conflict" });
            let (lock, done) = &DONE;
            let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
            done.notify_all();
            return;
        }
        if let Some(why) = left_out(&self.shaders) {
            self.left_out.store(true, Ordering::Relaxed);
            tracing::info!(pipeline = %self.key, reason = why, "pipeline: left out");
            let published = self.made.set(None).is_ok();
            visit.finish(self, if published { "left_out" } else { "conflict" });
            let (lock, done) = &DONE;
            let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
            done.notify_all();
            return;
        }
        let began = trace::begin();
        let build = || visit.host(|| match &self.base {
            None => HostPipeline::new(&self.key, &self.shaders, self.graphics.as_deref(), false),
            Some(base) => {
                let made = HostPipeline::new(&self.key, &self.shaders, base.graphics.as_deref(), true);
                if let Some(p) = &made {
                    tracing::debug!(shaders = ?self.shaders, pixel_stage_added = p.quad_stage, "quad mask variant: made");
                    #[cfg(feature = "diagnostics")]
                    crate::draw::quad_variant_made(p.quad_stage);
                }
                made
            }
        });
        // The historical in_play_counts cover title-thread creations only.
        // Correlate a slow worker with the actual requested key and thread.
        let host = || {
            if self.refuse_if_lost() { return None; }
            if !in_world() {
                return build();
            }
            let started = Instant::now();
            let worker = self.maker.load(Ordering::Acquire);
            let made = build();
            let elapsed = started.elapsed();
            if elapsed >= SLOW_BUILD {
                if let Some(start_ms) = began {
                    self.trace.slow(self, start_ms);
                }
                tracing::info!(
                    pso = %self.key, tid = crate::host::thread_id(), worker,
                    build_ms = elapsed.as_millis() as u64, ready = made.is_some(),
                    "pipeline: slow host build in play"
                );
            }
            made
        };
        // A graphics pipeline nothing has asked for is made only for its
        // blob (released below), so not at all when its blob is there
        // already (`super::blobs::unless_on_disk`): at a start after the
        // first, the listed ones were all read and created from their blobs
        // and released again, 102,687 in 43 to 47 s of the menu's hold
        // (two runs: 17 GB of blobs read). A draw asking for it
        // since makes it now; one asking later finds it released.
        // Only defer a cached compute pipeline when dispatch is guaranteed to wait.
        // The heartbeat may not yet be installed when the first warm-up workers start.
        static DEFER_COMPUTE: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
            std::env::var("CINDER_DEFER_CACHED_COMPUTE").as_deref() == Ok("1")
        });
        // In resident mode an existing blob must still become a live D3D12
        // object during warmup, including for a quad-mask variant. Graphics
        // pipelines that draws asked for in earlier runs (`drawn-pipelines.txt`)
        // are also kept resident unless opted out or Windows commit headroom is low.
        let compute = self.computes();
        let defer_compute = compute && *DEFER_COMPUTE && HEARTBEAT.load(Ordering::Relaxed) != 0 && waits_for_all();
        let keep_drawn = !compute && keep_drawn_pipeline(&self.key);
        // Loading draw history for the first time can publish a commit pause.
        let commit_low = DRAWN_COMMIT_LOW.load(Ordering::Relaxed);
        // A quad mask variant is kept once made, under the same commit
        // guard as the drawn ones: the runs list a few hundred
        // (`super::created::note_quad`) and make them while the title is
        // held; released there, each was made again at its first draw, and
        // drawn whole with its base pipeline until then ([`ready`]), which
        // shows (dithered clouds flickering).
        let keep_quad = !compute && keeps_quad_variant(self.base.is_some(), commit_low);
        // One the title created during its world's load (`CINDER_KEEP_WORLD_LOAD`)
        // is made and kept too, as if a draw had asked for it, under the same
        // commit guard as the drawn ones and the quad mask variants.
        let world = !compute && kept_under_commit_guard(self.world.load(Ordering::Relaxed), commit_low);
        let always_keep = (compute && !defer_compute) || keep_graphics_pipelines();
        let neighbour = if !compute && !keep_drawn && !keep_quad && !world && !always_keep
            && self.base.is_none() && self.asked.load(Ordering::Relaxed) == u64::MAX
        {
            neighbours::admit(&self.key, commit_low)
        } else {
            None
        };
        let guarded = keep_drawn || keep_quad || world || neighbour.is_some();
        let keep_resident = always_keep || kept_under_commit_guard(guarded, commit_low);
        // On 16 GB+ VRAM & 24 GB+ RAM AMD PCs, warm deferred compute pipelines
        // into AMD's `DxcCache` at startup and immediately drop them so first
        // mid-game dispatch (e.g. `CS_RaytracingResolve`) does not freeze 2-5 s.
        let warm_compute = compute && defer_compute && warm_compute_enabled();
        let warming = self.needs_blob_only(keep_resident) && !warm_compute;
        // A pipeline made only for its blob, whose blob the warm manifest
        // names and is on disk, is passed over without being described
        // (`super::manifest`): no translation, no root signature.
        let expected = if warming { super::manifest::expected(&self.key) } else { None };
        let decision = super::manifest::warm_decision(
            super::manifest::mode(),
            warming,
            expected.is_some(),
            expected.as_deref().is_some_and(super::blobs::on_disk),
        );
        let skip = decision == super::manifest::Warm::Skip;
        visit.policy(commit_low, keep_drawn, keep_resident, warming, expected.is_some(), skip);
        // A task left active by an abnormal previous run is deferred out of
        // speculative warmup. `release_if_unasked` keeps it queueable, and a
        // real draw or dispatch will put it back ahead of the warm queue.
        let speculative = warming || (warm_compute && !keep_resident);
        let deferred = self.asked.load(Ordering::Relaxed) == u64::MAX
            && precompile_guard::defer_suspect(&self.key)
            && self.release_if_unasked(false);
        let warmed = if deferred {
            tracing::warn!(pipeline = %self.key, "pipeline: precompile guard deferred a task from the previous abnormal run");
            None
        } else {
            warm_or_make(
                skip,
                || {
                    forget_described();
                    let (made, passed) = super::blobs::unless_on_disk(warming, || {
                        let _precompile = if speculative && self.asked.load(Ordering::Relaxed) == u64::MAX {
                            precompile_guard::Task::begin(&self.key).and_then(track_journal)
                        } else {
                            None
                        };
                        host()
                    });
                    if passed {
                        visit.disk();
                    }
                    let name = super::blobs::take_last_name();
                    let checked = match (decision, expected.as_deref()) {
                        (super::manifest::Warm::Verify, Some(expected)) => {
                            super::manifest::verified(&self.key, expected, name.as_deref())
                        }
                        _ => true,
                    };
                    if made.is_some() || passed {
                        super::manifest::note(&self.key, name, super::samplers::take_run_own());
                    } else if !checked {
                        super::manifest::forget(&self.key);
                    }
                    (made, passed)
                },
                || self.release_if_unasked(keep_resident),
                || {
                    forget_described();
                    let made = host();
                    if made.is_some() {
                        let name = super::blobs::take_last_name();
                        super::manifest::note(&self.key, name, super::samplers::take_run_own());
                    }
                    made
                },
            )
        };
        if self.refuse_if_lost() {
            visit.finish(self, "removed");
            return;
        }
        // Passed over and released: only now is it not made.
        let (passed_over, skipped) = passed_over_counted(skip, warmed.is_none() && !deferred);
        if passed_over {
            super::blobs::PASSED_OVER.fetch_add(1, Ordering::Relaxed);
        }
        if skipped {
            super::manifest::SKIPPED.fetch_add(1, Ordering::Relaxed);
        }
        let Some(made) = warmed else {
            visit.finish(self, "release");
            let (lock, done) = &DONE;
            let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
            done.notify_all();
            return;
        };
        if made.is_some() && self.asked.load(Ordering::Relaxed) != u64::MAX {
            precompile_guard::resolved(&self.key);
        }
        // A worker or the progress thread can pause retention while the driver builds.
        // A draw that asked meanwhile still wins under the queue lock in release_if_unasked.
        let keep_finished = always_keep
            || (made.is_some()
                && retain_built_graphics(guarded, &GUARDED_BUILDS, &DRAWN_COMMIT_LOW, refresh_drawn_commit_guard));
        // A speculative miss must not publish a permanent failure for a
        // pipeline no draw needed. The queue lock still arbitrates a racing ask.
        let retry = neighbour.is_some() && made.is_none() && self.release_if_unasked(false);
        if !retry && (made.is_none() || !self.release_if_unasked(keep_finished)) {
            if let Some(candidate) = neighbour
                && keep_finished && made.is_some()
            {
                candidate.retained();
            }
            if world && keep_finished && made.is_some() {
                WORLD_LOAD_KEPT.fetch_add(1, Ordering::Relaxed);
            }
            let kept = if compute { &KEPT_COMPUTE } else { &KEPT_FOR_DRAWS };
            kept.fetch_add(u64::from(made.is_some()), Ordering::Relaxed);
            let outcome = if made.is_some() { "publish" } else { "failed" };
            let published = self.made.set(made).is_ok();
            visit.finish(self, if published { outcome } else { "conflict" });
        } else {
            visit.finish(self, if retry { "retry" } else { "release" });
            RELEASED.fetch_add(1, Ordering::Relaxed);
            drop(made);
        }
        {
            let (lock, done) = &DONE;
            let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
            done.notify_all();
        }
        #[cfg(feature = "diagnostics")]
        if let Some((count, first, last)) = self.dropped.lock().unwrap_or_else(|e| e.into_inner()).take() {
            tracing::debug!(
                count,
                first,
                last,
                shaders = %self.named(),
                "pipeline: made after draws or dispatches with it were dropped while it was being made"
            );
        }
    }

    /// Leaves a disk-warmed pipeline available to be queued by its first
    /// draw. An ask racing the warmup observes this change under QUEUE.
    pub(super) fn release_if_unasked(&self, keep_resident: bool) -> bool {
        if keep_resident {
            return false;
        }
        let _queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        if self.asked.load(Ordering::Relaxed) != u64::MAX {
            return false;
        }
        self.warmed.store(true, Ordering::Relaxed);
        self.queue_state.store(NOT_QUEUED, Ordering::Relaxed);
        true
    }

    pub(super) fn needs_blob_only(&self, keep_resident: bool) -> bool {
        !keep_resident && self.asked.load(Ordering::Relaxed) == u64::MAX
    }

    /// Whether it is a compute pipeline.
    fn computes(&self) -> bool {
        matches!(self.shaders.as_slice(), [only] if only.stage == "compute")
    }

    /// What the host driver compiles for it, one key per shader ([`Queue::pop`]):
    /// the shared container (never freed), and the low bit for a quad mask
    /// variant's pixel stage, which is a program of its own.
    fn stage_keys(&self) -> impl Iterator<Item = usize> + '_ {
        let quad = self.base.is_some();
        self.shaders
            .iter()
            .map(move |s| Arc::as_ptr(s) as usize | usize::from(quad && s.stage == "pixel"))
    }


    /// Whether what a draw or dispatch with it would have written can be
    /// lost for good when it is dropped ([`wait_lasting`]): a dispatch's
    /// results are read by later passes and frames, the title's decoration
    /// bake draws its characters' skin once, far shadow cascades are cached
    /// across frames ([`shadow_wait`]), and culling pixel passes build the
    /// HiZ depth pyramid read later in the frame ([`cull_first`]).
    fn lasting(&self) -> bool {
        self.computes()
            || self.shaders.iter().any(|s| crate::draw::BAKE_PIXEL_SHADERS.contains(&s.hash.as_str()))
            || (self.base.is_none() && shadow_wait() && self.draws_shadows())
            || (self.base.is_none() && cull_first() && self.draws_cull_chain())
    }

    /// Whether one of its shaders draws the title's shadows: its name
    /// ([`entry_name`]) has `Shadow` in it. Found once, at the first look.
    fn draws_shadows(&self) -> bool {
        *self.shadow.get_or_init(|| self.shaders.iter().any(|s| shadow_named(&s.container)))
    }

    /// Whether its pixel program is one of the title's culling passes
    /// ([`cull_chain_named`]). Found once, at the first look.
    fn draws_cull_chain(&self) -> bool {
        *self
            .cull
            .get_or_init(|| self.shaders.iter().any(|s| s.stage == "pixel" && cull_chain_named(&s.container)))
    }

    /// Its shaders with the title's names for them, from their containers
    /// (diagnostics).
    #[cfg(feature = "diagnostics")]
    fn named(&self) -> String {
        let named: Vec<String> = self
            .shaders
            .iter()
            .map(|s| format!("{} {} {}", s.stage, s.hash, entry_name(&s.container).unwrap_or("?")))
            .collect();
        named.join(", ")
    }
}

/// What identifies a title pipeline across runs: its shaders, by stage and
/// container hash, and a preformatted `GraphicsState::describe()` string.
pub(crate) fn key_of_described<'a>(
    shaders: impl Iterator<Item = (&'a str, &'a str)>,
    described: &str,
) -> String {
    let mut key = blake3::Hasher::new();
    for (stage, hash) in shaders {
        key.update(stage.as_bytes());
        key.update(hash.as_bytes());
    }
    key.update(described.as_bytes());
    key.finalize().to_hex()[..32].to_owned()
}

/// What identifies a title pipeline across runs: its shaders, by stage and
/// container hash, and all its graphics state holds.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn key_of<'a>(shaders: impl Iterator<Item = (&'a str, &'a str)>, graphics: Option<&GraphicsState>) -> String {
    let described = graphics.map(GraphicsState::describe);
    key_of_described(shaders, described.as_deref().unwrap_or(""))
}

/// The title's name of a shader (`PS_<name>_<hash>_Wrapped`), as its
/// container holds it.
fn entry_name(container: &[u8]) -> Option<&str> {
    const END: &[u8] = b"_Wrapped";
    let end = container.windows(END.len()).position(|w| w == END)? + END.len();
    let start = container[..end]
        .iter()
        .rposition(|b| !(b.is_ascii_alphanumeric() || *b == b'_'))
        .map_or(0, |i| i + 1);
    std::str::from_utf8(&container[start..end]).ok()
}

/// Whether the title's name of the shader in `container` ([`entry_name`])
/// says it draws shadows: cascaded, cached, local and tiled.
fn shadow_named(container: &[u8]) -> bool {
    entry_name(container).is_some_and(|n| n.contains("Shadow"))
}

/// `CINDER_SHADOW_WAIT` (on; `0` or `off` turns it off): shadow draws wait for
/// their pipeline instead of being skipped while compiling.
fn shadow_wait() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = shadow_wait_for(std::env::var("CINDER_SHADOW_WAIT").ok().as_deref());
        tracing::info!(on, "pipelines: shadow draws wait for their pipeline, never skipped while it is made (CINDER_SHADOW_WAIT)");
        on
    })
}

fn shadow_wait_for(asked: Option<&str>) -> bool {
    !matches!(asked.map(str::trim), Some(v) if v == "0" || v.eq_ignore_ascii_case("off") || v.eq_ignore_ascii_case("false") || v.eq_ignore_ascii_case("no"))
}

/// Whether the title's name of the shader in `container` says it is part of
/// its GPU culling / HiZ depth pyramid passes.
fn cull_chain_named(container: &[u8]) -> bool {
    entry_name(container).is_some_and(|n| cull_chain_bare(bare_name(n)))
}

fn bare_name(name: &str) -> &str {
    let name = name.strip_suffix("_Wrapped").unwrap_or(name);
    match name.rsplit_once('_') {
        Some((head, tail)) if tail.len() == 8 && tail.bytes().all(|b| b.is_ascii_hexdigit()) => head,
        _ => name,
    }
}

fn cull_chain_bare(n: &str) -> bool {
    const PARTS: [&str; 10] = [
        "DepthPyramid",
        "DownsampleMinDepth",
        "HiZ",
        "Hiz",
        "BatchCull",
        "CullMeshlets",
        "CulledMeshlet",
        "BatchCSCull",
        "BatchNoCull",
        "CullMaskPass",
    ];
    PARTS.iter().any(|p| n.contains(p)) || n == "CS_Visibility"
}

/// `CINDER_CULL_FIRST` (on; `0`/`off`/`false`/`no` turns it off): culling / HiZ
/// depth pyramid pixel passes wait for their pipeline instead of being skipped.
fn cull_first() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = cull_first_for(std::env::var_os("CINDER_CULL_FIRST").as_deref());
        tracing::info!(on, "pipelines: the culling's pixel passes wait for their pipeline, never skipped while it is made (CINDER_CULL_FIRST)");
        on
    })
}

fn cull_first_for(value: Option<&std::ffi::OsStr>) -> bool {
    const WORDS: [&str; 8] = ["0", "off", "false", "no", "1", "on", "true", "yes"];
    !matches!(
        cinder_core::switch::word_in("CINDER_CULL_FIRST", value, &WORDS),
        Some(w) if WORDS[..4].contains(&w)
    )
}

/// Default VRAM/RAM floors for `CINDER_WARM_COMPUTE` (15 GiB catches 16 GB+ cards,
/// 23 GiB catches 24 GB+ RAM PCs after firmware reservations).
const WARM_COMPUTE_MIN_VRAM_BYTES: u64 = 15 * 1024 * 1024 * 1024;
const WARM_COMPUTE_MIN_RAM_GIB: u64 = 23;

fn warm_compute_enabled_for(
    raw: Option<&str>,
    is_amd: bool,
    on_wine: bool,
    vram_bytes: u64,
    ram_gib: Option<u64>,
) -> bool {
    match raw.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("1" | "on" | "true" | "yes") => true,
        Some("0" | "off" | "false" | "no") => false,
        _ => {
            is_amd
                && !on_wine
                && vram_bytes >= WARM_COMPUTE_MIN_VRAM_BYTES
                && ram_gib.is_some_and(|gb| gb >= WARM_COMPUTE_MIN_RAM_GIB)
        }
    }
}

fn warm_compute_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let host = crate::host::host();
        let is_amd = host.is_some_and(|h| h.is_amd());
        let vram_bytes = host.map_or(0, |h| h.adapter_memory());
        let ram_gib = total_ram_gib();
        let on = warm_compute_enabled_for(
            std::env::var("CINDER_WARM_COMPUTE").ok().as_deref(),
            is_amd,
            crate::host::on_wine(),
            vram_bytes,
            ram_gib,
        );
        if on {
            tracing::info!(
                vram_mib = vram_bytes >> 20,
                ram_gib = ?ram_gib,
                "pipelines: deferred compute pipelines warmed into AMD driver cache at startup and released (CINDER_WARM_COMPUTE)"
            );
        }
        on
    })
}

/// A draw or dispatch with `p` was dropped while it was being made
/// (diagnostics): its first such drop is said at once, with the shaders'
/// names; how many there were, and in which frames, when it is made. (The
/// frame lines' counts of drops by reason cover one second in five.)
#[cfg(feature = "diagnostics")]
pub(crate) fn note_dropped(p: &Pending) {
    let frame = crate::frame::current();
    let mut dropped = p.dropped.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((count, _, last)) = dropped.as_mut() {
        *count += 1;
        *last = frame;
        return;
    }
    *dropped = Some((1, frame, frame));
    drop(dropped);
    tracing::debug!(
        frame,
        lasting = p.lasting(),
        shaders = %p.named(),
        "pipeline: a draw or dispatch dropped while it is being made (the first with this pipeline)"
    );
}

/// Only called after ready returned None. A concurrent completion does
/// not retroactively turn that missed request into a successful one.
pub(super) fn unavailable(p: &Pending) -> &'static str {
    match p.made.get() {
        None => "pipeline_pending",
        Some(Some(_)) => "pipeline_ready_after_miss",
        Some(None) if p.left_out.load(Ordering::Relaxed) => "pipeline_left_out",
        Some(None) => "pipeline_unavailable",
    }
}

/// Why a pipeline has no host pipeline (diagnostics): its shaders that do
/// not translate, else "refused" or "being made"; `None` if it has one.
#[cfg(feature = "diagnostics")]
pub(crate) fn missing(p: &Pending) -> Option<String> {
    match p.made.get() {
        Some(Some(_)) => None,
        None => Some("being made".into()),
        Some(None) => {
            let failed: Vec<String> = p
                .shaders
                .iter()
                .filter(|s| matches!(s.translated.get(), Some(None)))
                .map(|s| format!("{} {}", s.stage, s.hash))
                .collect();
            Some(if failed.is_empty() {
                format!("refused {:?}", p.shaders)
            } else {
                failed.join(" + ")
            })
        }
    }
}

static KEEP_GRAPHICS_PIPELINES: OnceLock<bool> = OnceLock::new();

// The resident gameplay run reached about 65 GiB of process private commit.
// Warn about comparable workloads at startup without imposing a hard limit.
const STARTUP_COMMIT_HEADROOM_BYTES: u64 = 64 << 30;
const LOW_COMMIT_HEADROOM_BYTES: u64 = 8 << 30;
/// Stop retaining additional previously-drawn graphics pipelines once Windows
/// commit headroom drops below 4 GiB so 16-32 GiB PCs cannot OOM.
const DRAWN_LOW_COMMIT_HEADROOM_BYTES: u64 = 4 << 30;
/// Resume that retention once the headroom is back to 6 GiB or more: 2 GiB
/// above the floor, so a reading near it does not switch the pause on and
/// off every sample (#2446).
const DRAWN_RESUME_COMMIT_HEADROOM_BYTES: u64 = 6 << 30;
const DRAWN_COMMIT_CHECK_STRIDE: u64 = 64;
const COMMIT_SAMPLE_INTERVAL: Duration = Duration::from_secs(30);

static GUARDED_BUILDS: AtomicU64 = AtomicU64::new(0);
static DRAWN_COMMIT_LOW: AtomicBool = AtomicBool::new(false);
static DRAWN_COMMIT_WARNED: AtomicBool = AtomicBool::new(false);

fn parse_keep_drawn_pipelines(value: Option<&str>) -> bool {
    !value.is_some_and(|v| {
        matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no")
    })
}

fn keep_drawn_pipelines_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        // The same reading as the preload run's own check (`preload_asked`),
        // so `CINDER_PRELOAD=0 ` (cmd keeps the space) is a normal run here too.
        let preload = preload_asked(std::env::var("CINDER_PRELOAD").ok().as_deref());
        !preload && parse_keep_drawn_pipelines(std::env::var("CINDER_KEEP_DRAWN_PIPELINES").ok().as_deref())
    })
}

fn drawn_commit_headroom_low(headroom_bytes: u64) -> bool {
    headroom_bytes < DRAWN_LOW_COMMIT_HEADROOM_BYTES
}

/// Count only candidates subject to the commit guard. An ordinary draw on every
/// stride boundary of the overall graphics counter used to suppress every sample.
fn retain_built_graphics(
    guarded: bool,
    builds: &AtomicU64,
    low: &AtomicBool,
    refresh: impl FnOnce(),
) -> bool {
    if !guarded || low.load(Ordering::Relaxed) {
        return false;
    }
    let previous = builds.fetch_add(1, Ordering::Relaxed);
    if previous % DRAWN_COMMIT_CHECK_STRIDE == DRAWN_COMMIT_CHECK_STRIDE - 1 {
        refresh();
    }
    !low.load(Ordering::Relaxed)
}

/// Whether the progress thread samples the system commit: for the
/// warnings of full graphics retention, for drawn-pipeline retention's
/// guard, and while the guard is paused whatever the settings (a quad mask
/// variant's worker pauses it with both off, and only a sample resumes it).
fn commit_sample_wanted(keep_graphics: bool, keep_drawn: bool, paused: bool) -> bool {
    keep_graphics || keep_drawn || paused
}

/// Whether the drawn-pipeline retention is paused after a reading of
/// `headroom_bytes`, given whether it was (`paused`): it pauses below the
/// floor, and resumes only from [`DRAWN_RESUME_COMMIT_HEADROOM_BYTES`] up.
/// A pause used to last the rest of the run, so one low reading (a browser
/// opening, or a page file Windows had not grown yet) stopped retention for
/// the whole session (#2446).
fn drawn_commit_paused(paused: bool, headroom_bytes: u64) -> bool {
    match paused {
        true => headroom_bytes < DRAWN_RESUME_COMMIT_HEADROOM_BYTES,
        false => drawn_commit_headroom_low(headroom_bytes),
    }
}

/// Reads the system commit and pauses or resumes the drawn-pipeline and
/// quad mask variant retention ([`drawn_commit_paused`]).
fn refresh_drawn_commit_guard() {
    // One refresh at a time, the sample taken under the lock: two callers
    // (workers, the progress thread) could otherwise store readings of
    // different moments out of order, and an older one clear a newer pause.
    let _one = GUARD_REFRESH.lock().unwrap_or_else(|e| e.into_inner());
    let Some(commit) = SystemCommit::sample() else {
        return;
    };
    apply_drawn_commit_guard(&commit);
}

/// Serializes [`refresh_drawn_commit_guard`].
static GUARD_REFRESH: Mutex<()> = Mutex::new(());

/// The pause or resume [`drawn_commit_paused`] gives for `commit`, said in
/// the log when it changes. Called with [`GUARD_REFRESH`] held.
fn apply_drawn_commit_guard(commit: &SystemCommit) {
    let was = DRAWN_COMMIT_LOW.load(Ordering::Relaxed);
    let paused = drawn_commit_paused(was, commit.headroom());
    if paused == was {
        return;
    }
    DRAWN_COMMIT_LOW.store(paused, Ordering::Relaxed);
    if paused && !DRAWN_COMMIT_WARNED.swap(true, Ordering::Relaxed) {
        tracing::warn!(
            used_mib = commit.used >> 20,
            limit_mib = commit.limit >> 20,
            page_file_can_grow_mib = commit.growable() >> 20,
            headroom_mib = commit.headroom() >> 20,
            floor_mib = DRAWN_LOW_COMMIT_HEADROOM_BYTES >> 20,
            resume_mib = DRAWN_RESUME_COMMIT_HEADROOM_BYTES >> 20,
            "pipelines: Windows commit headroom fell below 4 GiB; pausing drawn-pipeline and quad mask variant retention to avoid OOM until it is back to 6 GiB"
        );
    } else {
        tracing::info!(
            used_mib = commit.used >> 20,
            limit_mib = commit.limit >> 20,
            headroom_mib = commit.headroom() >> 20,
            "pipelines: drawn-pipeline and quad mask variant retention {}",
            if paused {
                "paused again (Windows commit headroom below 4 GiB)"
            } else {
                "resumed (Windows commit headroom back to 6 GiB or more)"
            }
        );
    }
}

fn drawn_before(key: &str) -> bool {
    static DRAWN: OnceLock<std::collections::HashSet<String>> = OnceLock::new();
    DRAWN
        .get_or_init(|| {
            refresh_drawn_commit_guard();
            let drawn = super::created::drawn();
            tracing::info!(
                count = drawn.len(),
                "pipelines: graphics pipelines draws asked for in earlier runs are kept resident (CINDER_KEEP_DRAWN_PIPELINES=0 to disable)"
            );
            drawn
        })
        .contains(key)
}

/// The host pipeline [`Pending::make`] ends with for a pipeline, or `None`
/// if it was passed over for its blob and released ([`Pending::release_if_unasked`]).
///
/// `skip`: the warm manifest passes it over (`super::manifest::Warm::Skip`)
/// without describing it; otherwise `describe` makes it, loads it or passes
/// it over for its blob on disk (`super::blobs::unless_on_disk`), returning
/// what it made and whether it passed it over. Passed over either way, it is
/// released only if nothing asked for it meanwhile: the warming decision was
/// taken before (`Pending::needs_blob_only`), and a draw that asked since
/// then, under the queue's lock, makes `release` refuse, so the pipeline is
/// made here (`host`) rather than left unmade for a draw waiting for it.
fn warm_or_make<T>(
    skip: bool,
    describe: impl FnOnce() -> (Option<T>, bool),
    release: impl FnOnce() -> bool,
    host: impl FnOnce() -> Option<T>,
) -> Option<Option<T>> {
    let (made, passed) = if skip { (None, true) } else { describe() };
    if !passed {
        return Some(made);
    }
    if release() {
        return None;
    }
    Some(host())
}

/// Which counters a pipeline [`warm_or_make`] passed over adds to:
/// `super::blobs::PASSED_OVER`, and `super::manifest::SKIPPED` when the warm
/// manifest passed it over (`skip`). Neither unless it was `released`: one a
/// draw asked for meanwhile is made after all, and is counted as made.
fn passed_over_counted(skip: bool, released: bool) -> (bool, bool) {
    (released, released && skip)
}

/// Forgets what this thread's last description left for the warm manifest
/// (`super::blobs::take_last_name`, `super::samplers::take_run_own`), before
/// [`Pending::make`] describes a pipeline: what it notes is that pipeline's.
fn forget_described() {
    let _ = super::blobs::take_last_name();
    let _ = super::samplers::take_run_own();
}

/// Whether a quad mask variant is kept resident once made: yes, unless the
/// Windows commit headroom fell below the drawn-pipeline floor
/// ([`refresh_drawn_commit_guard`]), which pauses this retention as it does
/// the drawn pipelines'.
fn keeps_quad_variant(is_quad_variant: bool, commit_low: bool) -> bool {
    kept_under_commit_guard(is_quad_variant, commit_low)
}

/// Whether a pipeline `wanted` resident is kept: not while the Windows
/// commit headroom is below the drawn-pipeline floor
/// ([`refresh_drawn_commit_guard`]). The one guard of the quad mask variants
/// ([`keeps_quad_variant`]) and of the world's load (`CINDER_KEEP_WORLD_LOAD`,
/// [`world_load_may_mark`]).
fn kept_under_commit_guard(wanted: bool, commit_low: bool) -> bool {
    wanted && !commit_low
}

fn keep_drawn_pipeline(key: &str) -> bool {
    keep_drawn_pipelines_enabled() && !DRAWN_COMMIT_LOW.load(Ordering::Relaxed) && drawn_before(key)
}

/// Sets the startup policy before any host pipelines are created.
pub fn configure_graphics_pipeline_residency(keep: bool) {
    if KEEP_GRAPHICS_PIPELINES.set(keep).is_ok() {
        tracing::info!(keep_graphics_pipelines = keep, "pipelines: graphics pipeline residency");
        if keep {
            if let Some(commit) = SystemCommit::sample() {
                commit.report(STARTUP_COMMIT_HEADROOM_BYTES, "startup");
            } else {
                tracing::warn!("resident graphics pipelines: could not read Windows system commit");
            }
        }
    }
}

fn keep_graphics_pipelines() -> bool {
    KEEP_GRAPHICS_PIPELINES.get().copied().unwrap_or(false)
}

struct SystemCommit {
    used: u64,
    limit: u64,
    /// The commit limit the page files can grow to: the limit and what
    /// they can still grow ([`page_file_growth`]), read at one moment.
    /// Windows extends a page file below its maximum on demand, so part of
    /// it is commit the limit does not show yet (#2446); and as a file
    /// grows, the limit takes what the growth gives up, so the sum stays
    /// what it was and an older reading of it holds against a fresh limit.
    ceiling: u64,
}

/// One page file: its size now, the most Windows may grow it to, and the
/// free space on its volume (all bytes).
#[derive(Clone, Copy, Debug)]
struct PageFile {
    size: u64,
    most: u64,
    volume_free: u64,
}

/// How much `files` can still grow: per file, its maximum less its size
/// now, never more than its volume's free space (a volume shared by two
/// files is counted once).
fn growth_of(files: &[(PageFile, char)]) -> u64 {
    let mut per_volume: Vec<(char, u64, u64)> = Vec::new();
    for &(f, volume) in files {
        let grows = f.most.saturating_sub(f.size);
        match per_volume.iter_mut().find(|v| v.0 == volume) {
            Some(v) => v.1 = v.1.saturating_add(grows),
            None => per_volume.push((volume, grows, f.volume_free)),
        }
    }
    per_volume.iter().fold(0u64, |sum, &(_, grows, free)| {
        sum.saturating_add(grows.min(free))
    })
}

/// The drive letter of a page file named as the system names it
/// (`\??\C:\pagefile.sys`).
fn page_file_volume(name: &str) -> Option<char> {
    let path = name.strip_prefix("\\??\\").unwrap_or(name);
    let mut chars = path.chars();
    match (chars.next(), chars.next()) {
        (Some(letter), Some(':')) if letter.is_ascii_alphabetic() => {
            Some(letter.to_ascii_uppercase())
        }
        _ => None,
    }
}

/// Computes the effective commit ceiling for headroom gating (#6845).
/// System [`page_file_growth`] is only added when the process's effective commit
/// limit is not constrained below the system-wide limit (i.e. not under a tighter
/// Windows Job memory limit). On a Job-capped process or unknown system limit,
/// returns `process_limit` directly so page-file growth cannot mask tight caps.
fn effective_commit_ceiling(process_limit: u64, system_limit: Option<u64>, page_file_growth: u64) -> u64 {
    if system_limit.is_some_and(|sys| process_limit >= sys) {
        process_limit.saturating_add(page_file_growth)
    } else {
        process_limit
    }
}

/// System-wide commit limit paired with [`page_file_growth`], read at most once
/// every [`COMMIT_SAMPLE_INTERVAL`] so workers checking headroom do not query
/// page files and volume free space on every stride.
fn commit_growth_cached() -> (Option<u64>, u64) {
    static LAST: Mutex<Option<(Instant, (Option<u64>, u64))>> = Mutex::new(None);
    cached(&LAST, Instant::now(), COMMIT_SAMPLE_INTERVAL, || {
        let sys_limit = crate::host::system_commit().map(|(_, limit)| limit);
        (sys_limit, page_file_growth())
    })
}

/// The value in `cell` if it was read less than `every` before `now`, else
/// `read()`, kept with `now`. Readers that find it due at once wait on the
/// lock and take the one fresh reading.
fn cached<T: Copy>(
    cell: &Mutex<Option<(Instant, T)>>,
    now: Instant,
    every: Duration,
    read: impl FnOnce() -> T,
) -> T {
    let mut last = cell.lock().unwrap_or_else(|e| e.into_inner());
    match *last {
        Some((at, value)) if now.saturating_duration_since(at) < every => value,
        _ => {
            let value = read();
            *last = Some((now, value));
            value
        }
    }
}

/// How much the system's page files can still grow (`SystemPageFileInformationEx`:
/// each file's size now and maximum, a system-managed one's included),
/// capped by its volume's free space. 0 if it cannot be read: the reading
/// without it, the safe side.
fn page_file_growth() -> u64 {
    #[repr(C)]
    struct UnicodeString {
        length: u16,
        maximum_length: u16,
        buffer: *const u16,
    }
    #[repr(C)]
    struct PageFileInformationEx {
        next_entry_offset: u32,
        total_size: u32,
        total_in_use: u32,
        peak_usage: u32,
        page_file_name: UnicodeString,
        minimum_size: u32,
        maximum_size: u32,
    }
    const SYSTEM_PAGE_FILE_INFORMATION_EX: u32 = 144;
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtQuerySystemInformation(
            class: u32,
            info: *mut std::ffi::c_void,
            length: u32,
            returned: *mut u32,
        ) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            root: *const u16,
            free_to_caller: *mut u64,
            total: *mut u64,
            free: *mut u64,
        ) -> i32;
    }
    use windows_sys::Win32::System::SystemInformation::{GetSystemInfo, SYSTEM_INFO};
    // SAFETY: a plain query into a local.
    let page = unsafe {
        let mut info: SYSTEM_INFO = std::mem::zeroed();
        GetSystemInfo(&mut info);
        u64::from(info.dwPageSize)
    };
    /// `STATUS_INFO_LENGTH_MISMATCH`: the buffer is too small for the list.
    const LENGTH_MISMATCH: i32 = 0xC000_0004_u32 as i32;
    // u64s keep the entries (pointers inside) aligned. 4 KiB holds about a
    // hundred files; a longer list is asked for again in a buffer its size.
    let mut buffer = vec![0u64; 512];
    let mut returned = 0u32;
    let mut status = 0;
    for _ in 0..3 {
        // SAFETY: the buffer and its byte length describe writable memory.
        status = unsafe {
            NtQuerySystemInformation(
                SYSTEM_PAGE_FILE_INFORMATION_EX,
                buffer.as_mut_ptr().cast(),
                (buffer.len() * 8) as u32,
                &mut returned,
            )
        };
        if status != LENGTH_MISMATCH {
            break;
        }
        let wanted = (returned as usize).div_ceil(8).max(buffer.len() * 2);
        buffer = vec![0u64; wanted];
    }
    if status < 0 || returned == 0 || page == 0 {
        tracing::debug!(
            status = format_args!("{status:#x}"),
            returned,
            "pipelines: the page files' sizes are not read; the commit guard counts no growth"
        );
        return 0;
    }
    let bytes = (returned as usize).min(buffer.len() * 8);
    let base = buffer.as_ptr().cast::<u8>();
    let mut files = Vec::new();
    let entries = entry_offsets(bytes, size_of::<PageFileInformationEx>(), |at| {
        // SAFETY: inside the buffer: `entry_offsets` asks only where a whole
        // entry fits; its first field, 8-aligned.
        unsafe { base.add(at).cast::<u32>().read() }
    });
    for at in entries {
        // SAFETY: an entry the system wrote inside the buffer, 8-aligned.
        let entry = unsafe { &*base.add(at).cast::<PageFileInformationEx>() };
        // SAFETY: the name the system points the entry at, `length` bytes.
        let name = unsafe {
            String::from_utf16_lossy(std::slice::from_raw_parts(
                entry.page_file_name.buffer,
                usize::from(entry.page_file_name.length) / 2,
            ))
        };
        if let Some(volume) = page_file_volume(&name) {
            let root: Vec<u16> = format!("{volume}:\\").encode_utf16().chain([0]).collect();
            let mut free = 0u64;
            // SAFETY: a NUL-terminated root and a local to write.
            let known = unsafe {
                GetDiskFreeSpaceExW(
                    root.as_ptr(),
                    &mut free,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            } != 0;
            let file = PageFile {
                size: u64::from(entry.total_size) * page,
                most: u64::from(entry.maximum_size) * page,
                volume_free: if known { free } else { 0 },
            };
            files.push((file, volume));
        } else if !UNNAMED_SAID.swap(true, Ordering::Relaxed) {
            // The system names page files `\??\X:\...`; one named another
            // way (a volume device path) has its growth not counted.
            tracing::debug!(name = %name, "pipelines: a page file named without a drive letter; its growth is not counted");
        }
    }
    growth_of(&files)
}

static UNNAMED_SAID: AtomicBool = AtomicBool::new(false);

/// Where the entries of a list the system wrote lie: `bytes` long, entries
/// of `entry` bytes, each giving (`next`, from its place) how far on the
/// next one begins (0: the last). Only entries that fit whole are given;
/// an offset that would not move past the entry (a loop or an overlap)
/// ends the walk.
fn entry_offsets(bytes: usize, entry: usize, next: impl Fn(usize) -> u32) -> Vec<usize> {
    let mut out = Vec::new();
    let mut at = 0usize;
    while at.checked_add(entry).is_some_and(|end| end <= bytes) {
        out.push(at);
        let step = next(at) as usize;
        if step < entry {
            break;
        }
        at += step;
    }
    out
}

impl SystemCommit {
    fn sample() -> Option<Self> {
        let (used, limit) = crate::host::process_effective_commit()?;
        let (sys_limit, growth) = commit_growth_cached();
        Some(Self {
            used,
            limit,
            ceiling: effective_commit_ceiling(limit, sys_limit, growth),
        })
    }

    /// What the page files can still grow by, as of [`Self::ceiling`].
    fn growable(&self) -> u64 {
        self.ceiling.saturating_sub(self.limit)
    }

    /// The commit still to be had: up to the limit the page files can grow
    /// to (Windows grows them as commit nears the limit); never less than
    /// up to the limit now.
    fn headroom(&self) -> u64 {
        self.ceiling.max(self.limit).saturating_sub(self.used)
    }

    fn report(&self, threshold: u64, phase: &str) {
        let used_mib = self.used >> 20;
        let limit_mib = self.limit >> 20;
        let page_file_can_grow_mib = self.growable() >> 20;
        let headroom_mib = self.headroom() >> 20;
        if self.headroom() < threshold {
            tracing::warn!(
                phase,
                used_mib,
                limit_mib,
                page_file_can_grow_mib,
                headroom_mib,
                warning_below_mib = threshold >> 20,
                "resident graphics pipelines: Windows commit headroom is low. Close other apps, check the Windows page file, or disable pipeline retention and restart."
            );
        } else {
            tracing::info!(
                phase,
                used_mib,
                limit_mib,
                page_file_can_grow_mib,
                headroom_mib,
                "resident graphics pipelines: Windows system commit"
            );
        }
    }
}

/// Graphics pipelines kept for draws, including those retained at warmup, compute
/// pipelines (all kept), and the graphics pipelines released as soon as
/// made because nothing had asked ([`Pending::make`]).
static KEPT_FOR_DRAWS: AtomicU64 = AtomicU64::new(0);
static KEPT_COMPUTE: AtomicU64 = AtomicU64::new(0);
static RELEASED: AtomicU64 = AtomicU64::new(0);

/// Signalled whenever a worker has made a pipeline.
static DONE: (Mutex<()>, Condvar) = (Mutex::new(()), Condvar::new());

/// Waiting allowed per title frame, over all threads.
const WAIT_BUDGET: Duration = Duration::from_millis(500);

/// Pipelines queued and not made yet.
static WAITING: AtomicU64 = AtomicU64::new(0);

/// Pipelines queued and not made yet (for the frame line).
pub(crate) fn waiting() -> u64 {
    WAITING.load(Ordering::Relaxed)
}

static BUDGET_MISSES: AtomicU64 = AtomicU64::new(0);
static REPEAT_WAITS: AtomicU64 = AtomicU64::new(0);
static QUAD_FALLBACK: AtomicU64 = AtomicU64::new(0);

pub(super) fn report_waits() {
    let misses = BUDGET_MISSES.swap(0, Ordering::Relaxed);
    let repeat = REPEAT_WAITS.swap(0, Ordering::Relaxed);
    let quad = QUAD_FALLBACK.swap(0, Ordering::Relaxed);
    if misses | repeat | quad != 0 {
        tracing::info!(budget_misses = misses, repeat_waits = repeat, ready_base_fallback = quad,
            "pipeline wait window");
    }
}

/// The host pipeline if it is made (or is made within the frame's budget);
/// queues it on first use.
pub(crate) fn ready(p: &Arc<Pending>) -> Option<&HostPipeline> {
    let frame = crate::frame::current();
    if p.first_ask(frame) {
        observe::first(p, frame);
        if trace::enabled() && in_world() {
            p.trace.first_request(p);
        }
        if let Some(base) = &p.base {
            // The next start makes the variant with its pipeline ([`listed`]).
            super::created::note_quad(&base.key);
        }
        if !p.computes() {
            // The next start keeps it resident once made ([`drawn_before`]).
            super::created::note_drawn(&p.key);
            neighbours::first_draw(&p.key, matches!(p.made.get(), Some(Some(_))));
        }
    }
    if p.made.get().is_none() {
        if p.refuse_if_lost() { return None; }
        let guarding = (p.computes() && super::writes_buffers(&p.shaders))
            .then(|| super::INDIRECT_GUARD.begin());
        let mut wait_sample = observe::Wait::begin();
        start(p, REQUESTED);
        if p.refuse_if_lost() { return None; }
        // Only a published base can cover a missing quad variant. Do
        // not reinterpret an ordinary mesh PSO as a disposable variant.
        let fallback = p.base.as_ref().is_some_and(|base| matches!(base.made.get(), Some(Some(_))));
        let lasting = p.lasting() || p.base.as_ref().is_some_and(|base| !fallback || base.lasting());
        let mode = match budgeted_wait(
            lasting,
            fallback,
            p.dropped_once.load(Ordering::Relaxed),
            pipeline_wait_budget(),
            quad_variant_waits(),
        ) {
            BudgetedWait::SkipQuadVariant => {
                // `quad_mask` variant: `draw::State::quad_pipeline` seamlessly falls
                // back to the already-compiled `base` pipeline while workers compile
                // this variant in the background. Spend 0 ms of the frame's wait
                // budget so normal pipelines keep the full budget.
                if p.made.get().is_none() {
                    QUAD_FALLBACK.fetch_add(1, Ordering::Relaxed);
                }
                "quad"
            }
            BudgetedWait::Wait(budget) => {
                wait_budgeted(p, frame, budget, &mut wait_sample);
                if p.made.get().is_none() {
                    // This pipeline has now lost a draw to the budget once;
                    // the next ask waits in full (below), so an unknown
                    // one-time draw can only be lost once, never forever.
                    BUDGET_MISSES.fetch_add(1, Ordering::Relaxed);
                    p.dropped_once.store(true, Ordering::Relaxed);
                    wait_sample.missed = true;
                }
                "budget"
            }
            BudgetedWait::DefaultPath => {
                if p.dropped_once.load(Ordering::Relaxed) {
                    REPEAT_WAITS.fetch_add(1, Ordering::Relaxed);
                }
                if waits_for_all() {
                    wait_for(p, frame, &mut wait_sample);
                    "full"
                } else {
                    wait(p, frame, &mut wait_sample);
                    if p.made.get().is_none() && p.lasting() && p.asked.load(Ordering::Relaxed) == frame {
                        wait_lasting(p, frame, &mut wait_sample);
                    }
                    "frame"
                }
            }
        };
        let answer = p.made.get();
        if guarding.is_some() && !matches!(answer, Some(Some(_))) {
            // Only compute (one shader) can have a guard. Keep waiting
            // protection through the recheck and publication of the miss.
            let translation = p.shaders[0].translated.get().and_then(Option::as_ref);
            let reason = match answer {
                None => "pipeline_pending",
                _ if p.left_out.load(Ordering::Relaxed) => "pipeline_left_out",
                _ => "pipeline_unavailable",
            };
            super::INDIRECT_GUARD.after_wait(crate::frame::current(), p.key(), reason, translation);
        }
        wait_sample.finish(p, frame, mode, answer.map(Option::is_some));
        return answer?.as_ref();
    }
    p.made.get()?.as_ref()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BudgetedWait {
    SkipQuadVariant,
    Wait(Duration),
    DefaultPath,
}

/// A quad mask variant that is not lasting is never waited for unless
/// `CINDER_QUAD_VARIANT_WAIT=1` ([`quad_variant_waits`]), with or without a
/// wait budget: its draw has the base pipeline meanwhile
/// (`draw::State::quad_pipeline`). A lasting one (its pixel program bakes
/// into a target kept across frames) keeps the default wait: drawn whole
/// there, the pixels the mask leaves out would stay.
fn budgeted_wait(
    lasting: bool,
    is_quad_variant: bool,
    dropped_once: bool,
    budget: Option<Duration>,
    quad_variant_waits: bool,
) -> BudgetedWait {
    if lasting {
        return BudgetedWait::DefaultPath;
    }
    if is_quad_variant && !quad_variant_waits {
        return BudgetedWait::SkipQuadVariant;
    }
    match budget {
        Some(_) if !lasting && is_quad_variant => BudgetedWait::SkipQuadVariant,
        Some(d) if !lasting && !dropped_once => BudgetedWait::Wait(d),
        _ => BudgetedWait::DefaultPath,
    }
}

/// Whether a draw waits for its quad mask variant (`Pending::quad_of`)
/// being made, `CINDER_QUAD_VARIANT_WAIT=1` (the earlier behaviour). By
/// default it does not: a variant not made yet is made on the thread that
/// waits for it, the title's, a graphics compile of up to 2.7 s in one run
/// at sea with the whole frame held. Drawn with its base pipeline meanwhile,
/// the draw covers the pixels the mask would leave out, for the frames until
/// the workers have made the variant.
fn quad_variant_waits() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("CINDER_QUAD_VARIANT_WAIT").as_deref() == Ok("1");
        if on {
            tracing::info!("pipelines: draws wait for their quad mask variant being made (CINDER_QUAD_VARIANT_WAIT)");
        }
        on
    })
}

fn parse_wait_budget(raw: Option<&str>) -> Option<Duration> {
    let ms = raw?.trim().parse::<u64>().ok()?;
    (ms > 0).then(|| Duration::from_millis(ms))
}

/// Opt-in per-frame wait budget (`CINDER_PIPELINE_WAIT_MS=<ms>`) for
/// non-lasting graphics pipelines. Unset or 0 keeps the default wait path.
fn pipeline_wait_budget() -> Option<Duration> {
    static BUDGET: OnceLock<Option<Duration>> = OnceLock::new();
    *BUDGET.get_or_init(|| {
        let budget = parse_wait_budget(std::env::var("CINDER_PIPELINE_WAIT_MS").ok().as_deref());
        if let Some(d) = budget {
            tracing::info!(
                budget_ms = d.as_millis() as u64,
                "pipelines: graphics pipelines use opt-in per-frame wait budget (CINDER_PIPELINE_WAIT_MS)"
            );
        }
        budget
    })
}

/// Whether a draw or dispatch whose pipeline is being made waits for it,
/// however long that takes: nothing is dropped for a pipeline that is
/// being made. On where the title's watchdog can be fed
/// ([`feed_watchdog_at`]: this build of the title); otherwise the frame's
/// budget ([`wait`]) and the waits past it ([`wait_lasting`]).
///
/// Two cold runs dropped the first frames of work the title
/// sets up once and then carries from frame to frame (hair strands, the
/// sky's and the lights' caches), and stayed wrong minutes after every
/// pipeline was made (hair broken, the scene darker); a warm run,
/// same build, dropped almost nothing and was right. A warm run's late
/// pipeline is rare (18 first drops in all of it) and costs one load or
/// compile (a tenth of a second mostly; graphics ones are made on the
/// waiting thread), so it is waited for too.
fn waits_for_all() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = HEARTBEAT.load(Ordering::Relaxed) != 0;
        tracing::info!(
            on,
            "pipelines: draws and dispatches wait for every pipeline being made, however long (where the title's \
             watchdog is fed)"
        );
        on
    })
}

/// The title's watchdog heartbeat (0: not known for this build).
static HEARTBEAT: AtomicUsize = AtomicUsize::new(0);

/// The title's watchdog heartbeat is at `at` (`cinder_loader::watchdog_heartbeat`).
pub(crate) fn feed_watchdog_at(at: usize) {
    HEARTBEAT.store(at, Ordering::Relaxed);
    feeder();
}

/// Whether the watchdog is fed for the whole run and not only while a title
/// thread waits for a pipeline: with GPU-based validation on
/// (`CINDER_D3D12_GBV` with the debug layer; [`crate::host::d3d12_gbv_on`]). Validation
/// patches every shader, a pipeline's first use then takes a third of a
/// second to a second with no title thread in [`wait_for`], and the
/// world's first frame outlasts the watchdog's 30 seconds (one run
/// was ended by the watchdog). A frame's time under validation
/// says nothing the watchdog should judge.
fn feeds_always() -> bool {
    crate::host::d3d12_gbv_on()
}

/// Title threads waiting in [`wait_for`] now.
static IN_WAIT: AtomicU64 = AtomicU64::new(0);

/// A stretch of time in which title threads waited for pipelines
/// ([`wait_for`]), from the first wait to the last one's end with less
/// than a second between waits.
struct Episode {
    began: Instant,
    frame: u64,
    /// Library loads and compiles so far when it began, and those made by
    /// title threads ([`MADE_HERE`]).
    made: u64,
    here: u64,
    waits: u64,
    longest: Duration,
    /// When the last wait ended (`None` while one is under way).
    ended: Option<Instant>,
    /// When it was last said while under way ([`tell_episode`]).
    told: Option<Instant>,
}

static EPISODE: Mutex<Option<Episode>> = Mutex::new(None);

/// Library loads and compiles so far.
fn made_so_far() -> u64 {
    super::blobs::MADE.load(Ordering::Relaxed) + super::blobs::LOADED.load(Ordering::Relaxed)
}

/// Episodes under a second, and their milliseconds (said in the
/// "host pipelines: all made" line).
static SHORT: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Every microsecond a title thread spent in a pipeline wait scope, sampled
/// or not, including time in a compile past the frame's budget. Sequential
/// waits for one draw add up; the scopes do not nest.
static BLOCKED_US: AtomicU64 = AtomicU64::new(0);

/// [`BLOCKED_US`] in ms, for the log.
fn blocked_ms() -> f64 {
    BLOCKED_US.load(Ordering::Relaxed) as f64 / 1e3
}

/// Waits for `p` until it is made: on this thread if no worker has taken
/// it, else until the worker is done. The watchdog is fed meanwhile
/// ([`feeder`]).
///
/// A compute pipeline is made here too, not put at the front of the queue
/// for a worker: in one cold run a thread that waited hid the title's next
/// dispatch, so one pipeline was made at a time (240 compute
/// pipelines, one or two in flight, 7 of the 8 workers idle). With every
/// pipeline queued at creation ([`created`]) the workers are all busy, and
/// a pipeline put at the front waited for one of them to come free; made
/// here, the title's next need is a compiler of its own beside the
/// workers. (The budgeted waits leave compute to the workers: a compile
/// can take many seconds, and those waits can end.)
fn wait_for(p: &Arc<Pending>, frame: u64, sample: &mut observe::Wait) {
    let _zone = cinder_tracy::zone!("pipeline: wait until made");
    feeder();
    if IN_WAIT.fetch_add(1, Ordering::Relaxed) == 0 {
        let mut episode = EPISODE.lock().unwrap_or_else(|e| e.into_inner());
        match episode.as_mut() {
            Some(e) => e.ended = None,
            None => {
                *episode = Some(Episode {
                    began: Instant::now(),
                    frame,
                    made: made_so_far(),
                    here: MADE_HERE.load(Ordering::Relaxed),
                    waits: 0,
                    longest: Duration::ZERO,
                    ended: None,
                    told: None,
                })
            }
        }
    }
    let started = Instant::now();
    let (here, wait) = claim(p, true);
    if here {
        let _noted = crate::stall::doing(crate::stall::Doing::PipelineMake, frame);
        make_here(p);
    } else {
        let _noted = crate::stall::doing(crate::stall::Doing::PipelineWait, frame);
        // A worker took it ([`claim`] saw it taken, and [`Queue::pop`] set
        // its maker under the same lock): it runs below normal, this thread
        // does not, so it is raised for as long as it makes it.
        boost_maker(p);
        let (lock, done) = &DONE;
        let mut held = lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut said = Duration::from_secs(60);
        while p.made.get().is_none() {
            if crate::host::device_lost() {
                // DONE is already held. Never acquire it recursively.
                let _ = p.made.set(None);
                done.notify_all();
                break;
            }
            held = done.wait_timeout(held, Duration::from_secs(1)).unwrap_or_else(|e| e.into_inner()).0;
            if started.elapsed() >= said {
                said *= 2;
                tracing::warn!(
                    s = started.elapsed().as_secs(),
                    being_made = waiting(),
                    shaders = ?p.shaders,
                    "pipeline: a draw or dispatch is still waiting for it"
                );
            }
        }
    }
    let waited = started.elapsed();
    drop(wait);
    sample.measured(waited, here);
    BLOCKED_US.fetch_add(waited.as_micros() as u64, Ordering::Relaxed);
    if long_in_play(waited, holding_input()) {
        // Said for the first 16 and then at each power of two: which pipeline
        // a frame of the world stood for, and whether this thread made it.
        static SAID: AtomicU64 = AtomicU64::new(0);
        let nth = SAID.fetch_add(1, Ordering::Relaxed) + 1;
        if nth <= 16 || nth.is_power_of_two() {
            let (from_blob, compiled) = super::blobs::in_play_counts();
            tracing::info!(
                ms = waited.as_millis() as u64,
                made_by_this_thread = here,
                compute = p.computes(),
                lasting = p.lasting(),
                shaders = ?p.shaders,
                nth,
                frame,
                pso = %p.key(),
                quad = p.base.is_some(),
                base_pso = p.base.as_ref().map(|base| base.key()),
                created_in_play = from_blob.n + compiled.n,
                created_in_play_from_blob = from_blob.n,
                from_blob_driver_ms = format_args!("{:.1}", from_blob.total_ms),
                from_blob_longest_ms = format_args!("{:.1}", from_blob.longest_ms),
                created_in_play_compiled = compiled.n,
                compiled_driver_ms = format_args!("{:.1}", compiled.total_ms),
                compiled_longest_ms = format_args!("{:.1}", compiled.longest_ms),
                blocked_ms_total = format_args!("{:.3}", blocked_ms()),
                "pipeline: a draw or dispatch waited for its pipeline in play"
            );
        }
    }
    let mut episode = EPISODE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(e) = episode.as_mut() {
        e.waits += 1;
        e.longest = e.longest.max(waited);
        if IN_WAIT.fetch_sub(1, Ordering::Relaxed) == 1 {
            e.ended = Some(Instant::now());
        }
    } else {
        IN_WAIT.fetch_sub(1, Ordering::Relaxed);
    }
}

/// A wait for a pipeline long enough to be seen as a hitch.
const LONG_WAIT: Duration = Duration::from_millis(250);

/// Whether a wait of `waited` is said in the log ([`wait_for`]): a long one
/// once the title has its input (while it is held at its menu every draw
/// waits for the pipelines being made, and the count across the top says so).
fn long_in_play(waited: Duration, holding: bool) -> bool {
    !holding && waited >= LONG_WAIT
}

/// Ends the episode if no wait is under way and the last ended a second
/// ago or more: said in a line if it took a second or more.
fn end_episode() {
    let mut episode = EPISODE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(e) = episode.as_ref() else { return };
    let Some(ended) = e.ended else { return };
    if IN_WAIT.load(Ordering::Relaxed) != 0 || ended.elapsed() < Duration::from_secs(1) {
        return;
    }
    let took = ended.duration_since(e.began);
    if took >= Duration::from_secs(1) {
        let (from_blob, compiled) = super::blobs::in_play_counts();
        tracing::debug!(
            frames_begun_meanwhile = crate::frame::current().saturating_sub(e.frame),
            first_frame = e.frame,
            s = format_args!("{:.1}", took.as_secs_f64()),
            pipelines_made_meanwhile = made_so_far().saturating_sub(e.made),
            made_by_title_threads = MADE_HERE.load(Ordering::Relaxed).saturating_sub(e.here),
            created_in_play = from_blob.n + compiled.n,
            created_in_play_from_blob = from_blob.n,
            from_blob_driver_ms = format_args!("{:.1}", from_blob.total_ms),
            from_blob_longest_ms = format_args!("{:.1}", from_blob.longest_ms),
            created_in_play_compiled = compiled.n,
            compiled_driver_ms = format_args!("{:.1}", compiled.total_ms),
            compiled_longest_ms = format_args!("{:.1}", compiled.longest_ms),
            blocked_ms_total = format_args!("{:.3}", blocked_ms()),
            waits = e.waits,
            longest_s = format_args!("{:.1}", e.longest.as_secs_f64()),
            still_being_made = waiting(),
            "pipelines: title threads waited for pipelines being made"
        );
    } else {
        SHORT[0].fetch_add(1, Ordering::Relaxed);
        SHORT[1].fetch_add(took.as_millis() as u64, Ordering::Relaxed);
    }
    *episode = None;
}

/// Says an episode under way every 30 s (its end is said by
/// [`end_episode`]; in one run it never ended, and no single wait reached
/// the minute that [`wait_for`] warns at): how long so far, the pipelines
/// made meanwhile (by anyone: loaded or compiled), and who is making what.
fn tell_episode() {
    const EVERY: Duration = Duration::from_secs(30);
    let mut episode = EPISODE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(e) = episode.as_mut() else { return };
    if e.told.unwrap_or(e.began).elapsed() < EVERY {
        return;
    }
    e.told = Some(Instant::now());
    let workers = WORKERS.load(Ordering::Relaxed);
    let busy = BUSY.load(Ordering::Relaxed);
    tracing::debug!(
        s = e.began.elapsed().as_secs(),
        first_frame = e.frame,
        frames_begun_meanwhile = crate::frame::current().saturating_sub(e.frame),
        pipelines_made_meanwhile = made_so_far().saturating_sub(e.made),
        made_by_title_threads = MADE_HERE.load(Ordering::Relaxed).saturating_sub(e.here),
        waits_ended = e.waits,
        title_threads_waiting = IN_WAIT.load(Ordering::Relaxed),
        title_threads_making = HERE_NOW.load(Ordering::Relaxed),
        workers_making = busy,
        workers_idle = workers.saturating_sub(busy),
        being_made = waiting(),
        "pipelines: title threads are waiting for pipelines being made (every 30 s while it lasts)"
    );
}

/// Starts, once, the thread that feeds the title's watchdog twice a second
/// while pipelines are queued or being made ([`WAITING`]) or a title thread
/// waits for one, or all the time ([`feeds_always`]) (its heartbeat changes,
/// as when the title advances: the watchdog ends the title after 30 seconds
/// without a change), and ends the wait episodes ([`end_episode`]).
///
/// While the queue is not empty, and not only while a title thread waits
/// in here: at its start the title maps its memory pool for some hundred
/// frames' worth of time without ending a frame, in no call of ours, and
/// that stretch grows with what the workers compile beside it (2.3 s with
/// every pipeline loaded from its blob in one run; with the blobs refused
/// and compiled anew, 88 s in another, and three more were ended by
/// the watchdog 30 s into it with no wait of ours under way).
fn feeder() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let spawned = std::thread::Builder::new().name("cinder-watchdog-feed".into()).spawn(|| {
            let mut fed = false;
            loop {
                std::thread::sleep(Duration::from_millis(500));
                let at = HEARTBEAT.load(Ordering::Relaxed);
                if at != 0
                    && (WAITING.load(Ordering::Relaxed) != 0
                        || IN_WAIT.load(Ordering::Relaxed) != 0
                        || AT_PHASES.load(Ordering::Relaxed)
                        || crate::drivercache::is_probing()
                        || feeds_always())
                {
                    // SAFETY: the heartbeat of this build of the title
                    // (`cinder_loader::watchdog_heartbeat`), an aligned
                    // 8-byte value in its mapped data; the title only
                    // stores times there and compares them.
                    unsafe { (*(at as *const AtomicU64)).fetch_add(1, Ordering::Relaxed) };
                    FEEDS.fetch_add(1, Ordering::Relaxed);
                    if !fed {
                        fed = true;
                        if feeds_always() {
                            tracing::info!("title's watchdog: fed for the whole run (GPU-based validation is on)");
                        } else {
                            tracing::info!("title's watchdog: fed while pipelines are being made");
                        }
                    }
                }
                end_episode();
                tell_episode();
            }
        });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "title's watchdog: no thread to feed it");
        }
    });
}

/// Times the watchdog was fed ([`feeder`]).
static FEEDS: AtomicU64 = AtomicU64::new(0);

/// The waits past the frame's budget ([`wait_lasting`]) go only to work
/// the title asks for once (as first made they did not):
///
/// - Only in the frame a pipeline is first asked for. A program the title
///   runs every frame asks again in the next one and loses one frame's
///   output; one it runs once has no next frame. At world entry in one cold run
///   753 pipelines' lasting work and 562 others
///   were dropped in one frame; "made after drops" showed most of them
///   running every frame (CS_ComputeImposterTransform: 16,294 dispatches
///   dropped over 54 frames), and 15 of the 17 waits were lost, at
///   4 s a frame, until the 60 s the run had were gone.
/// - The pipeline waited for goes to the front of the queue: it waited
///   behind the 1,145 asked for before it, which a 4 s wait cannot outlast.
/// - In place of 60 s per run: waits bank a quarter of the time that
///   passes, up to this, so later once-work (a character baked as it
///   streams in) still finds some, and frames are held for no more than a
///   quarter of any long stretch.
const LASTING_BANK: Duration = Duration::from_secs(8);

/// Puts `p`, asked for and not taken by a worker yet, at the front of the queue.
fn bump(p: &Arc<Pending>) {
    let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    if p.queue_state.load(Ordering::Relaxed) == REQUESTED {
        // The entry further back is passed over once a worker has taken it.
        queue.requested.push_front(p.clone());
    }
}

/// A draw or dispatch keeps what it would write when its pipeline is still
/// being made:
///
/// - A graphics pipeline no worker has taken yet is made by the title's
///   thread that waits for it, within the frame's wait ([`wait`]), not
///   behind the queued ones. In one run the workers were
///   at the compute programs a change had made new (1,757 queued), and the
///   decoration bake's first draw (`PS_BakeDecorations`) waited
///   its 500 ms for one of them to come free and was dropped: its pipeline
///   was made 0.8 s after its first bind, the driver's part in 11 ms.
///   Graphics pipelines took a driver at most 2.1 s in those runs
///   (90% under 0.45 s); compute pipelines up to 14 s (90% under 2.6 s),
///   and are left to the workers.
/// - A draw or dispatch whose loss lasts ([`Pending::lasting`]) waits on
///   past the frame's wait ([`wait_lasting`]).
///
/// Called only when the draw will actually wait (including a nonempty
/// frame budget). Register under the same lock as the optional claim.
fn claim(p: &Pending, can_make_here: bool) -> (bool, Option<PlayWait<'static>>) {
    let playing = in_world() && !AT_PHASES.load(Ordering::Relaxed);
    claim_in(&QUEUE, &AVAILABLE, p, can_make_here, playing)
}

fn claim_in<'a>(
    queue: &'a Mutex<Queue>,
    available: &'a Condvar,
    p: &Pending,
    can_make_here: bool,
    playing: bool,
) -> (bool, Option<PlayWait<'a>>) {
    if !can_make_here && !playing {
        return (false, None);
    }
    let mut held = queue.lock().unwrap_or_else(|e| e.into_inner());
    if p.made.get().is_some() {
        return (false, None);
    }
    let wait = playing.then(|| {
        held.play_waits += 1;
        PlayWait { queue, available }
    });
    let state = p.queue_state.load(Ordering::Relaxed);
    let here = can_make_here && matches!(state, QUEUED | REQUESTED);
    if here {
        p.queue_state.store(MAKING, Ordering::Relaxed);
    }
    (here, wait)
}

/// Holds no lock while building or sleeping on DONE. Unlike IN_WAIT (full
/// waits for watchdog/episode accounting), this covers timed waits too.
struct PlayWait<'a> {
    queue: &'a Mutex<Queue>,
    available: &'a Condvar,
}

impl Drop for PlayWait<'_> {
    fn drop(&mut self) {
        let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        queue.play_waits -= 1;
        if queue.play_waits == 0 && !(queue.compute_queued.is_empty() && queue.queued.is_empty()) {
            // Workers still sleep on their usual condvar. Resume even if
            // no further enqueue follows the last completion or timeout.
            self.available.notify_all();
        }
    }
}

/// Makes `p` on this thread ([`claim`]ed): counted as a worker counts it,
/// and the last one made says the queue ran out as a worker would (in one run
/// title threads made the last ones of world entry, and the "all
/// made" line after it never came).
///
/// Its creation is counted towards the in-play split
/// ([`super::blobs::in_play`]).
fn make_here(p: &Pending) {
    HERE_NOW.fetch_add(1, Ordering::Relaxed);
    super::blobs::in_play(|| p.make(0));
    HERE_NOW.fetch_sub(1, Ordering::Relaxed);
    MADE_HERE.fetch_add(1, Ordering::Relaxed);
    finished();
}

/// Pipelines made by the title's threads that waited for them ([`claim`]).
static MADE_HERE: AtomicU64 = AtomicU64::new(0);
/// Title threads making a pipeline now ([`make_here`]), workers making one
/// now, and workers started ([`workers`]).
static HERE_NOW: AtomicU64 = AtomicU64::new(0);
static BUSY: AtomicU64 = AtomicU64::new(0);
static WORKERS: AtomicU64 = AtomicU64::new(0);

/// Pipelines being made now, by workers and by title threads.
pub(crate) fn making_now() -> u64 {
    BUSY.load(Ordering::Relaxed) + HERE_NOW.load(Ordering::Relaxed)
}

/// What all of a frame's waits past its budget may take ([`wait_lasting`]).
const LASTING_FRAME: Duration = Duration::from_secs(4);

/// Waits on for `p` after the frame's budget ([`wait`]) when what its draw
/// or dispatch writes would be lost for good: up to [`LASTING_FRAME`] for
/// all of a frame's such waits together, and what is banked
/// ([`LASTING_BANK`]), so no frame is held anywhere near the title's watchdog (about 30 s
/// without its main thread advancing, `cinder-loader` `hooks`). A compute
/// pipeline is waited for, not made here: one can take a driver many
/// seconds, and a wait can end.
fn wait_lasting(p: &Arc<Pending>, frame: u64, sample: &mut observe::Wait) {
    let _zone = cinder_tracy::zone!("pipeline: wait past the frame's budget");
    /// The frame `frame_spent` is of; what was taken of it; what is
    /// banked ([`LASTING_BANK`]) and when that was last counted.
    struct Spent {
        frame: u64,
        frame_spent: Duration,
        bank: Option<(Duration, Instant)>,
    }
    static SPENT: Mutex<Spent> = Mutex::new(Spent {
        frame: u64::MAX,
        frame_spent: Duration::ZERO,
        bank: None,
    });
    let left = {
        let mut spent = SPENT.lock().unwrap_or_else(|e| e.into_inner());
        if spent.frame != frame {
            (spent.frame, spent.frame_spent) = (frame, Duration::ZERO);
        }
        let now = Instant::now();
        let (banked, at) = spent.bank.unwrap_or((LASTING_BANK, now));
        let room = (banked + now.duration_since(at) / 4).min(LASTING_BANK);
        spent.bank = Some((room, now));
        let left = LASTING_FRAME.saturating_sub(spent.frame_spent).min(room);
        spent.frame_spent += left;
        if let Some((banked, _)) = spent.bank.as_mut() {
            *banked = banked.saturating_sub(left);
        }
        left
    };
    if left.is_zero() {
        return;
    }
    let started = Instant::now();
    let (here, wait) = claim(p, !p.computes());
    if here {
        make_here(p);
    } else {
        bump(p);
        until_made(p, left);
    }
    let whole = started.elapsed();
    drop(wait);
    sample.measured(whole, here);
    BLOCKED_US.fetch_add(whole.as_micros() as u64, Ordering::Relaxed);
    let waited = whole.min(left);
    {
        let mut spent = SPENT.lock().unwrap_or_else(|e| e.into_inner());
        if spent.frame == frame {
            spent.frame_spent = spent.frame_spent.saturating_sub(left - waited);
        }
        if let Some((banked, _)) = spent.bank.as_mut() {
            *banked = (*banked + (left - waited)).min(LASTING_BANK);
        }
    }
    let kept = p.made.get().is_some();
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        tracing::debug!(
            frame,
            ms = waited.as_millis() as u64,
            kept,
            "pipeline: a draw or dispatch whose loss would last waited for it past the frame's budget (the first)"
        );
    });
    KEPT[usize::from(!kept)].fetch_add(1, Ordering::Relaxed);
    KEPT_MS.fetch_add(waited.as_millis() as u64, Ordering::Relaxed);
}

/// Waits past the frames' budgets ([`wait_lasting`]) that ended with the
/// pipeline made, and those that did not; and their milliseconds.
static KEPT: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static KEPT_MS: AtomicU64 = AtomicU64::new(0);

/// Waits until `p` is made or `left` has passed. At each wake the worker
/// making it, once one has taken it, is raised to normal priority
/// ([`boost_maker`]), outside `DONE`'s lock; `made` is looked at under the
/// lock before each wait, and set before the lock is taken to notify, so no
/// notification is missed. A pipeline still queued when the wait begins has
/// no maker to raise, and the next wake may be its own completion: the
/// worker that takes it raises itself then, the ask being made before
/// ([`boost_on_pop`]).
fn until_made(p: &Pending, left: Duration) {
    let started = Instant::now();
    let (lock, done) = &DONE;
    loop {
        boost_maker(p);
        let held = lock.lock().unwrap_or_else(|e| e.into_inner());
        if p.made.get().is_some() {
            break;
        }
        if crate::host::device_lost() {
            let _ = p.made.set(None);
            done.notify_all();
            break;
        }
        let rest = left.saturating_sub(started.elapsed());
        if rest.is_zero() {
            break;
        }
        let _ = done.wait_timeout(held, rest).unwrap_or_else(|e| e.into_inner());
    }
}

/// The key of the quad mask variant of the pipeline with `key`.
fn quad_key(key: &str) -> String {
    blake3::hash(format!("{key} quad mask").as_bytes()).to_hex()[..32].to_owned()
}

/// Title pipelines by key: the title's creation of one the list named
/// gets the one queued or made already, and so does a second creation of
/// the same.
static SHARED: Mutex<Option<HashMap<String, Arc<Pending>>>> = Mutex::new(None);

/// The one pipeline with `p`'s key.
pub(crate) fn shared(p: Pending) -> Arc<Pending> {
    // pipeline::quad_pipeline lazily resolves this title object's variant.
    let p = intern(p);
    observe::register(&p, "quad_draw");
    p
}

fn intern(p: Pending) -> Arc<Pending> {
    let mut shared = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    shared.get_or_insert_with(HashMap::new).entry(p.key.clone()).or_insert_with(|| Arc::new(p)).clone()
}

/// Hands `p` to the workers unless it is queued or made, or one of its
/// shaders is skipped (`CINDER_SKIP_PIPELINES`).
fn queue(p: &Arc<Pending>) {
    // One made and released already has its blob: its first draw makes it,
    // unless the title created it during its world's load: a blob on disk
    // is not a live pipeline, so that one is made and kept now.
    if queue_skips_warmed(p.warmed.load(Ordering::Relaxed), p.world.load(Ordering::Relaxed)) {
        return;
    }
    if super::skipped_shader(&p.shaders).is_none() && !p.shaders.is_empty() {
        start(p, QUEUED);
    }
}

/// Whether [`queue`] leaves a pipeline to its first draw: one warmed from
/// its blob and released, unless it is kept for the world's load.
fn queue_skips_warmed(warmed: bool, world: bool) -> bool {
    warmed && !world
}

/// At the title's creation of a pipeline: the one with its key, queued for
/// the workers. The first creation starts the listed ones ([`listed`]).
pub(crate) fn created(p: Pending) -> Arc<Pending> {
    static LISTED: std::sync::Once = std::sync::Once::new();
    LISTED.call_once(listed);
    CREATED[usize::from(p.computes())].fetch_add(1, Ordering::Relaxed);
    let p = intern(p);
    if trace::enabled() {
        p.trace.title_created();
    }
    // The world's load (after the menu's hold or upon entering
    // `frame_render_phases_create`, before the render phases finish):
    // kept once made (`CINDER_KEEP_WORLD_LOAD`, on unless `0`). Otherwise these
    // are made and let go with nothing asking, and the world's first frames
    // make them again at their draws (139 in the first second of one run, a
    // 1.6 s frame).
    if keep_world_load()
        && !p.computes()
        && entry_window(
            safe_entry(),
            PHASES_HOOKED.load(Ordering::Relaxed),
            HOLD.load(Ordering::Relaxed),
            IN_PHASES_CREATE.load(Ordering::Relaxed),
            PHASES_DONE.load(Ordering::Relaxed),
            HOLD_ENDED_MS.load(Ordering::Relaxed),
            crate::host::now_ms(),
        )
    {
        admit_world_load(&p);
    }
    observe::register(&p, "title");
    queue(&p);
    // `CINDER_QUAD_PREWARM`: a creation before the render phases (the menu's
    // set, the world's load) has its quad mask variant queued with it, so
    // that the hold and the load make both, and keep it (`keeps_quad_variant`,
    // under the commit guard). Without it, on a start with no list of
    // variants (a new install) each variant's first draw finds none: drawn
    // whole with its base pipeline until the workers have made it
    // (`BudgetedWait::SkipQuadVariant`, the dithered fade-in flickering), or
    // made on the draw thread with `CINDER_QUAD_VARIANT_WAIT=1`. `shared` and
    // the queue hand back the one already queued or made, so a variant is
    // never queued twice.
    if quad_prewarm()
        && !PHASES_DONE.load(Ordering::Relaxed)
        && let Some(g) = p.graphics.as_deref()
        && g.takes_quad_mask()
    {
        let q = intern(Pending::quad_of(&p));
        observe::register(&q, "quad_title");
        if q.made.get().is_none() {
            queue(&q);
            QUAD_AT_CREATION.fetch_add(1, Ordering::Relaxed);
        }
    }
    p
}

/// Pipelines made and kept because the title created them during its
/// world's load ([`Pending::world`]).
static WORLD_LOAD_KEPT: AtomicU64 = AtomicU64::new(0);

/// The fewest creations the world's load marks to keep, and the most when
/// Windows commit headroom is under every tier in [`WORLD_LOAD_TIERS`] or
/// unread (`LarpCity #6458`).
const WORLD_LOAD_FLOOR: usize = 256;

/// Larger caps, highest first: from this much Windows commit headroom (bytes),
/// at most this many creations.
const WORLD_LOAD_TIERS: [(u64, usize); 2] = [(16 << 30, 1024), (8 << 30, 512)];

/// Cap for the Windows commit headroom sampled when the menu's hold ends (or
/// when `frame_render_phases_create` opens the window first).
fn world_load_cap(headroom_bytes: Option<u64>) -> usize {
    headroom_bytes
        .and_then(|headroom| WORLD_LOAD_TIERS.iter().find(|(from, _)| headroom >= *from))
        .map_or(WORLD_LOAD_FLOOR, |(_, cap)| *cap)
}

/// [`world_load_cap`] as read when the window opened; floor until then.
static WORLD_LOAD_CAP: AtomicUsize = AtomicUsize::new(WORLD_LOAD_FLOOR);

#[cfg(test)]
const WORLD_LOAD_MAX: u64 = WORLD_LOAD_FLOOR as u64;

/// Creations the world's load has marked ([`admit_world_load`]).
static WORLD_LOAD_MARKED: AtomicU64 = AtomicU64::new(0);
/// Commit-guard refreshes triggered by [`admit_world_load`] during the world's load.
static WORLD_LOAD_COMMIT_CHECKS: AtomicU64 = AtomicU64::new(0);
/// Cumulative wall-clock microseconds spent calling [`refresh_drawn_commit_guard`] from
/// [`admit_world_load`]. This includes [`GUARD_REFRESH`] lock wait, system/pagefile queries,
/// and state updates across threads, so it is not pure API latency.
static WORLD_LOAD_COMMIT_CHECK_US: AtomicU64 = AtomicU64::new(0);
/// Unmarked world-load creations skipped because [`WORLD_LOAD_MARKED`] already reached [`WORLD_LOAD_CAP`].
static WORLD_LOAD_CAP_SKIPS: AtomicU64 = AtomicU64::new(0);
/// Minimum interval between commit-guard recovery checks during world load when [`DRAWN_COMMIT_LOW`] is true.
const WORLD_LOAD_LOW_RETRY_INTERVAL: Duration = Duration::from_secs(1);
/// Serializes uncommitted world-load admission checks, boundary refreshes, counter increments,
/// and marking (`Pending::world`), storing the last time a low-commit refresh ran.
/// Lock order is strictly `WORLD_LOAD_ADMIT` -> `GUARD_REFRESH`; never acquired under `SHARED`.
static WORLD_LOAD_ADMIT: Mutex<Option<Instant>> = Mutex::new(None);

/// Admits `p` to be kept for the world's load if not yet past [`WORLD_LOAD_CAP`] and
/// Windows commit headroom is not low, updating `p.world` atomically under synchronization.
fn admit_world_load(p: &Pending) -> bool {
    let cap = WORLD_LOAD_CAP.load(Ordering::Relaxed) as u64;
    admit_world_load_with_cap(
        &p.world,
        &WORLD_LOAD_MARKED,
        cap,
        &DRAWN_COMMIT_LOW,
        &WORLD_LOAD_CAP_SKIPS,
        &WORLD_LOAD_ADMIT,
        Instant::now,
        || {
            let started = Instant::now();
            refresh_drawn_commit_guard();
            WORLD_LOAD_COMMIT_CHECKS.fetch_add(1, Ordering::Relaxed);
            WORLD_LOAD_COMMIT_CHECK_US.fetch_add(
                u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX),
                Ordering::Relaxed,
            );
        },
    )
}

#[cfg(test)]
fn admit_world_load_with(
    p_world: &AtomicBool,
    marked_counter: &AtomicU64,
    low: &AtomicBool,
    cap_skips: &AtomicU64,
    admit_state: &Mutex<Option<Instant>>,
    now: impl Fn() -> Instant,
    refresh: impl FnMut(),
) -> bool {
    admit_world_load_with_cap(
        p_world,
        marked_counter,
        WORLD_LOAD_FLOOR as u64,
        low,
        cap_skips,
        admit_state,
        now,
        refresh,
    )
}

#[allow(clippy::too_many_arguments)]
fn admit_world_load_with_cap(
    p_world: &AtomicBool,
    marked_counter: &AtomicU64,
    cap: u64,
    low: &AtomicBool,
    cap_skips: &AtomicU64,
    admit_state: &Mutex<Option<Instant>>,
    now: impl Fn() -> Instant,
    mut refresh: impl FnMut(),
) -> bool {
    if p_world.load(Ordering::Acquire) {
        return true;
    }
    if marked_counter.load(Ordering::Acquire) >= cap {
        cap_skips.fetch_add(1, Ordering::Relaxed);
        return false;
    }
    let mut last_low_refresh = admit_state.lock().unwrap_or_else(|e| e.into_inner());
    if p_world.load(Ordering::Acquire) {
        return true;
    }
    let marked = marked_counter.load(Ordering::Acquire);
    if marked >= cap {
        cap_skips.fetch_add(1, Ordering::Relaxed);
        return false;
    }
    let is_low = low.load(Ordering::Acquire);
    if !is_low {
        if marked.is_multiple_of(DRAWN_COMMIT_CHECK_STRIDE) {
            refresh();
            if low.load(Ordering::Acquire) {
                *last_low_refresh = Some(now());
            } else {
                *last_low_refresh = None;
            }
        }
    } else if last_low_refresh
        .is_none_or(|at| now().saturating_duration_since(at) >= WORLD_LOAD_LOW_RETRY_INTERVAL)
    {
        refresh();
        if low.load(Ordering::Acquire) {
            *last_low_refresh = Some(now());
        } else {
            *last_low_refresh = None;
        }
    }
    if !world_load_may_mark(marked, cap, low.load(Ordering::Acquire)) {
        return false;
    }
    marked_counter.store(marked + 1, Ordering::Release);
    p_world.store(true, Ordering::Release);
    true
}

/// [`world_load_admits`] for `marked` creations so far, the cap, and the
/// commit guard.
fn world_load_may_mark(marked: u64, cap: u64, commit_low: bool) -> bool {
    kept_under_commit_guard(marked < cap, commit_low)
}

/// Whether `CINDER_KEEP_WORLD_LOAD` keeps the pipelines made for the world's
/// load (`LarpCity #6458`): on by default unless an off word is given.
fn parse_keep_world_load(asked: Option<bool>) -> bool {
    asked.unwrap_or(true)
}

fn keep_world_load() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| parse_keep_world_load(cinder_core::switch::asked("CINDER_KEEP_WORLD_LOAD")))
}

/// The detour of the title's render-phase build is placed
/// ([`render_phases_hooked`]): only then does [`wait_until_all_made`] run,
/// so only then can [`PHASES_DONE`] close the world-load window.
static PHASES_HOOKED: AtomicBool = AtomicBool::new(false);

/// Inside `frame_render_phases_create`, before [`wait_until_all_made`] finishes
/// (`LarpCity #323`).
static IN_PHASES_CREATE: AtomicBool = AtomicBool::new(false);

/// When (host ms) the window opened (hold ended or `render_phases_begin`); 0 while it has not.
static HOLD_ENDED_MS: AtomicU64 = AtomicU64::new(0);

/// The longest the world-load window stays open after the hold, in case the
/// render phases are never built (a title left at its menu).
const WORLD_LOAD_WINDOW_MS: u64 = 600_000;

/// Opens the world-load window once and samples the commit-headroom tier cap.
fn open_world_load_window() {
    if !keep_world_load() || HOLD_ENDED_MS.load(Ordering::Acquire) != 0 {
        return;
    }
    let cap = world_load_cap(SystemCommit::sample().map(|c| c.headroom()));
    WORLD_LOAD_CAP.store(cap, Ordering::Relaxed);
    let _ = HOLD_ENDED_MS.compare_exchange(
        0,
        crate::host::now_ms().max(1),
        Ordering::Release,
        Ordering::Relaxed,
    );
}

/// The menu's hold ended: opens the world-load window ([`in_world_load`])
/// and chooses [`WORLD_LOAD_CAP`] from Windows commit headroom.
fn note_hold_ended() {
    open_world_load_window();
}

/// Called when the detour of the title's render-phase build is placed.
pub(crate) fn render_phases_hooked() {
    PHASES_HOOKED.store(true, Ordering::Relaxed);
}

/// Called on entry to `frame_render_phases_create` (`LarpCity #323`).
/// Opens world-load retention even when Play is pressed before the startup
/// hold ends or after idling past [`WORLD_LOAD_WINDOW_MS`] on the menu.
pub(crate) fn render_phases_begin() {
    PHASES_HOOKED.store(true, Ordering::Relaxed);
    IN_PHASES_CREATE.store(true, Ordering::Relaxed);
    open_world_load_window();
}

/// Whether a creation now falls in the world's load: the render-phase
/// detour is placed, the phases are not built yet, and either we are inside
/// `frame_render_phases_create` (`in_phases_create`) or the hold ended less
/// than [`WORLD_LOAD_WINDOW_MS`] ago.
fn in_world_load(
    hooked: bool,
    hold: bool,
    in_phases_create: bool,
    phases_done: bool,
    hold_ended_ms: u64,
    now_ms: u64,
) -> bool {
    if !hooked || phases_done {
        return false;
    }
    if in_phases_create {
        return true;
    }
    !hold && hold_ended_ms != 0 && now_ms.saturating_sub(hold_ended_ms) < WORLD_LOAD_WINDOW_MS
}

// With a working phase detour the end of the load, not time spent in the
// menu, closes the window. The existing count and commit guards still apply.
fn entry_window(
    guard: bool,
    hooked: bool,
    hold: bool,
    in_phases_create: bool,
    done: bool,
    ended: u64,
    now: u64,
) -> bool {
    if guard {
        hooked && !done && (in_phases_create || (!hold && ended != 0))
    } else {
        in_world_load(hooked, hold, in_phases_create, done, ended, now)
    }
}

static SAFE_ENTRY: OnceLock<bool> = OnceLock::new();

pub(super) fn safe_entry() -> bool {
    SAFE_ENTRY.get().copied().unwrap_or(false)
}

// Local successful holds lasted 10-15s. Both failed entries followed >890s
// with thousands of worker-seconds. Require sustained driver work as well,
// so time spent paused by the OS alone cannot request another process.
fn isolate_cold_hold(elapsed: Duration, driver: Duration, slow_calls: u64) -> bool {
    elapsed >= Duration::from_secs(90) && driver >= Duration::from_secs(120) && slow_calls >= 32
}

/// Queues every pipeline the list of earlier runs names
/// (`super::created`), on a thread of its own, and starts the progress
/// ([`progress`]). The title creates its first pipelines in its first
/// seconds, before its menu; from then the workers have the whole set, the
/// second batch included, which the title itself creates only when its
/// world loads.
///
/// Prewarm quad mask variants ([`Pending::quad_of`]) only for pipeline
/// keys a previous draw requested. Many pipelines share render targets
/// with fading draws but never use the mask. A first request for a new
/// variant is handled by [`ready`], including its usual cache lookup.
/// `CINDER_QUAD_PREWARM=1` ([`quad_prewarm`]) adds the variant of every
/// pipeline that can take the mask.
fn listed() {
    HOLD.store(true, Ordering::Relaxed);
    let _ = SAFE_ENTRY.set(cfg!(windows)
        && std::env::var("CINDER_PRELOAD_SAFE_ENTRY").as_deref() == Ok("1")
        && !preload_asked(std::env::var("CINDER_PRELOAD").ok().as_deref())
        && !crate::host::on_wine() && amd_host());
    let spawned = std::thread::Builder::new().name("cinder-pipelines-listed".into()).spawn(|| {
        let began = Instant::now();
        // Before any listed pipeline is queued: those it names are then
        // passed over undescribed (`Pending::make`).
        super::manifest::load();
        let with_variant = super::created::quads();
        let [mut queued, mut variants] = [0u64; 2];
        // What is read here is also what the first save of the list needs
        // of the files (`super::created::seed`), so that the blobs' writer
        // does not read and key them again; only when both read whole.
        let read = super::blobs::dir().map(|dir| super::created::read_listed(dir, |pending| {
            let p = intern(pending);
            if trace::enabled() {
                p.trace.listed();
            }
            observe::register(&p, "listed");
            queue(&p);
            queued += 1;
            // `CINDER_QUAD_PREWARM=1`: also every pipeline that can take the
            // quad sample mask (the title's dithered fade-in), not only those
            // an earlier run's draw asked a variant of. An unseen variant is
            // not ready at its first fade-in draw: since v1.2.1 that draw is
            // drawn whole with the base pipeline until the workers have made
            // it (by default), or waits for it to be compiled on the draw
            // thread, 0.3-1.8 s each (83 of one run's 93 in-play compiles),
            // with `CINDER_QUAD_VARIANT_WAIT=1`. Prewarmed, it is made here and
            // kept (`keeps_quad_variant`), so it is ready. Guessing is why it
            // is opt-in: #109 narrowed the startup prewarm to the variants
            // used before, as guessed ones caused real creations on warm
            // starts. `takes_quad_mask` keeps the guess to pipelines that can
            // take the mask at all.
            if let Some(g) = p.graphics.as_deref() {
                let known = with_variant.contains(p.key());
                if known || (quad_prewarm() && g.takes_quad_mask()) {
                    let q = intern(Pending::quad_of(&p));
                    observe::register(&q, if known { "quad_listed" } else { "quad_guess" });
                    queue(&q);
                    variants += 1;
                }
            }
            p
        }));
        let (without_shader, status) = match read {
            Some(Ok(read)) => {
                let n = read.without_shader;
                super::created::seed(read);
                (n, "ok")
            }
            Some(Err(e)) => {
                tracing::warn!(error = %e, "pipelines: the listed creations could not be read");
                (0, "error")
            }
            None => (0, "absent"),
        };
        observe::list(status, queued, variants, without_shader);
        tracing::info!(
            listed = queued + without_shader,
            queued,
            quad_mask_variants = variants,
            without_a_stored_shader = without_shader,
            ms = began.elapsed().as_millis() as u64,
            "pipelines: those of the title's creations in earlier runs are queued"
        );
        LISTED_QUEUED.store(true, Ordering::Relaxed);
    });
    if let Err(e) = spawned {
        observe::list("spawn_failed", 0, 0, 0);
        tracing::warn!(error = %e, "pipelines: no thread to queue the listed ones");
        LISTED_QUEUED.store(true, Ordering::Relaxed);
    }
    progress();
}

/// `CINDER_QUAD_PREWARM=1`: [`listed`] and [`created`] also prewarm the quad
/// mask variant of every pipeline that can take the mask
/// (`GraphicsState::takes_quad_mask`), not only those a draw asked for in an
/// earlier run. Opt-in: upstream's #109 narrowed the startup prewarm to
/// previously used variants because guessing caused real creations on warm
/// starts. Since v1.2.1 every quad mask variant made is kept resident while
/// the commit headroom holds (`keeps_quad_variant`), so the guessed ones cost
/// memory too; the drawn-pipeline commit guard pauses that.
fn quad_prewarm() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = parse_quad_prewarm(std::env::var("CINDER_QUAD_PREWARM").ok().as_deref());
        if on {
            tracing::info!("pipelines (CINDER_QUAD_PREWARM): quad mask variants of every depth-tested triangle pipeline are prewarmed");
        }
        on
    })
}

/// The value of `CINDER_QUAD_PREWARM`: on only for `1`.
fn parse_quad_prewarm(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

/// Quad mask variants queued with their pipeline's creation before the
/// render phases (`CINDER_QUAD_PREWARM`).
static QUAD_AT_CREATION: AtomicU64 = AtomicU64::new(0);

/// Whether [`listed`] has queued all it had.
static LISTED_QUEUED: AtomicBool = AtomicBool::new(false);

/// Whether the title is kept at its menu ([`holding_input`]).
static HOLD: AtomicBool = AtomicBool::new(false);

/// Whether the title gets no input yet: from its first creation of a
/// pipeline until the workers' queue has been empty for [`HOLD_EMPTY`]
/// with the listed pipelines queued. The title's menu shows and its world
/// does not start; the menu's own first batch is created within 4 s of
/// the first creation (58,003 graphics pipelines), far
/// faster than the workers make it, so a queue that long empty has no
/// more coming before a button is pressed. Held once: the pipelines the title creates
/// later (the second batch of a first run, with no list; tens in play)
/// are made beside the title.
pub fn holding_input() -> bool {
    HOLD.load(Ordering::Relaxed)
}

const HOLD_EMPTY: Duration = Duration::from_secs(3);

/// The title's render phases are built ([`wait_until_all_made`] returned):
/// its creations from then are in play.
static PHASES_DONE: AtomicBool = AtomicBool::new(false);

pub(super) const SLOW_BUILD: Duration = Duration::from_millis(50);

pub(super) fn gameplay_ready() -> bool {
    in_world() && !IN_PHASES_CREATE.load(Ordering::Relaxed) && !AT_PHASES.load(Ordering::Relaxed)
}

pub(super) fn in_world() -> bool {
    PHASES_DONE.load(Ordering::Relaxed) && !holding_input()
}

/// Whether the title stands in [`wait_until_all_made`] (its watchdog is
/// fed meanwhile, [`feeder`]).
static AT_PHASES: AtomicBool = AtomicBool::new(false);

/// Returns when no pipeline is queued or being made: called on the
/// title's thread where the title itself waits for all its pipeline jobs,
/// at the end of the routine that builds its render phases
/// (`frame_render_phases_create`).
/// That routine's constructors create the
/// title's second batch, some 23,500 pipelines, after the start is
/// pressed, and then wait with no limit for the console's compiles; here
/// a creation returns at once, so that wait is over at once and the world
/// started 23 s later with the batch still being made. In a run whose
/// list named the batch ([`listed`]) the queue is empty by then, and this
/// returns at once; in a first run the title stands on its loading screen
/// until the batch is made, the count at the top ([`progress`]).
pub fn wait_until_all_made() {
    let began = Instant::now();
    let waiting = WAITING.load(Ordering::Relaxed);
    feeder();
    AT_PHASES.store(true, Ordering::Relaxed);
    while WAITING.load(Ordering::Relaxed) > 0 && !crate::host::device_lost() {
        std::thread::sleep(Duration::from_millis(50));
    }
    AT_PHASES.store(false, Ordering::Relaxed);
    IN_PHASES_CREATE.store(false, Ordering::Relaxed);
    PHASES_DONE.store(true, Ordering::Relaxed);
    tracing::info!(
        queued_at_its_start = waiting,
        ms = began.elapsed().as_millis() as u64,
        "pipelines: the title's render phases are built, it was held until every queued pipeline was made"
    );
    if keep_world_load() {
        tracing::info!(
            world_load_kept = WORLD_LOAD_KEPT.load(Ordering::Relaxed),
            world_load_marked = WORLD_LOAD_MARKED.load(Ordering::Relaxed),
            world_load_cap = WORLD_LOAD_CAP.load(Ordering::Relaxed),
            world_load_commit_checks = WORLD_LOAD_COMMIT_CHECKS.load(Ordering::Relaxed),
            world_load_commit_check_us = WORLD_LOAD_COMMIT_CHECK_US.load(Ordering::Relaxed),
            world_load_cap_skips = WORLD_LOAD_CAP_SKIPS.load(Ordering::Relaxed),
            "pipelines: the world's load is over, no more of its pipelines are marked to keep (CINDER_KEEP_WORLD_LOAD=0 to disable)"
        );
    }
}

/// Pipelines made of those ever queued (by workers and by title threads).
static FINISHED: AtomicU64 = AtomicU64::new(0);

/// One left the queue made.
fn finished() {
    FINISHED.fetch_add(1, Ordering::Relaxed);
    if WAITING.fetch_sub(1, Ordering::Relaxed) == 1 {
        say_drained();
    }
}

/// `CINDER_HIDE_PIPELINE_BANNER`: hides the top-of-screen "Compiling pipelines"
/// progress banner while keeping startup holding and background compilation intact.
fn parse_hide_pipeline_banner(value: Option<&str>) -> bool {
    value.is_some_and(|v| {
        matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes")
    })
}

fn hide_pipeline_banner() -> bool {
    static HIDE: OnceLock<bool> = OnceLock::new();
    *HIDE.get_or_init(|| {
        let hide = parse_hide_pipeline_banner(std::env::var("CINDER_HIDE_PIPELINE_BANNER").ok().as_deref());
        if hide {
            tracing::info!("pipelines: top progress banner hidden (CINDER_HIDE_PIPELINE_BANNER=1)");
        }
        hide
    })
}

/// Starts the thread that shows the queue's progress across the top of
/// the picture while pipelines are being made, a bar and "made / of" for
/// the batch since the queue was last empty (while the title is held, and
/// later for a batch of [`SHOWN_FROM`] or more), and that ends the hold.
fn progress() {
    /// A batch smaller than this after the hold is not shown: a handful
    /// made in play would flash the bar.
    const SHOWN_FROM: u64 = 10;
    let hide_banner = hide_pipeline_banner();
    let spawned = std::thread::Builder::new().name("cinder-pipelines-progress".into()).spawn(move || {
        // What was finished when the batch began, and since when the queue is empty.
        let hold_start = Instant::now();
        let mut logged_slow_hold = false;
        let mut batch_from = FINISHED.load(Ordering::Relaxed);
        let mut batch_made_from = super::blobs::MADE.load(Ordering::Relaxed);
        let mut batch_loaded_from = super::blobs::LOADED.load(Ordering::Relaxed);
        let mut empty_since: Option<Instant> = None;
        let mut shown: Option<(u64, u64, bool)> = None;
        let mut last_commit_sample = Instant::now();
        let mut commit_warning_active = false;
        loop {
            std::thread::sleep(Duration::from_millis(250));
            let paused = DRAWN_COMMIT_LOW.load(Ordering::Relaxed);
            if commit_sample_wanted(keep_graphics_pipelines(), keep_drawn_pipelines_enabled(), paused)
                && last_commit_sample.elapsed() >= COMMIT_SAMPLE_INTERVAL
            {
                last_commit_sample = Instant::now();
                let _one = GUARD_REFRESH.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(commit) = SystemCommit::sample() {
                    let recovered = crate::commit_pressure::note(crate::commit_pressure::Reading {
                        used: commit.used,
                        limit: commit.limit,
                        ceiling: commit.ceiling,
                    });
                    if recovered {
                        AVAILABLE.notify_all();
                    }
                    if keep_graphics_pipelines() {
                        let low = commit.headroom() < LOW_COMMIT_HEADROOM_BYTES;
                        if low && !commit_warning_active {
                            commit.report(LOW_COMMIT_HEADROOM_BYTES, "running");
                        }
                        commit_warning_active = low;
                    }
                    // Every sample, not only a low one: a pause ends once
                    // the headroom is back (#2446). A paused guard is
                    // looked at whatever the settings: a quad mask variant's
                    // worker pauses it with drawn-pipeline retention off.
                    if keep_drawn_pipelines_enabled() || DRAWN_COMMIT_LOW.load(Ordering::Relaxed) {
                        apply_drawn_commit_guard(&commit);
                    }
                }
            }
            let waiting = WAITING.load(Ordering::Relaxed);
            if waiting != 0 {
                refresh_compile_room();
            }
            let made = FINISHED.load(Ordering::Relaxed).saturating_sub(batch_from);
            let of = made + waiting;
            let compiled = super::blobs::MADE.load(Ordering::Relaxed).saturating_sub(batch_made_from);
            let loaded = super::blobs::LOADED.load(Ordering::Relaxed).saturating_sub(batch_loaded_from);
            let loading_cache = loaded > 0 && loaded >= compiled;
            let hold = HOLD.load(Ordering::Relaxed);
            if hold && safe_entry() && !logged_slow_hold && hold_start.elapsed() >= Duration::from_secs(30) {
                logged_slow_hold = true;
                super::host::warm_driver_report(hold_start.elapsed(), false);
            }
            if waiting == 0 {
                let since = *empty_since.get_or_insert_with(Instant::now);
                if hold && LISTED_QUEUED.load(Ordering::Relaxed) && since.elapsed() >= HOLD_EMPTY {
                    neighbours::summary();
                    if safe_entry() {
                        let elapsed = hold_start.elapsed();
                        let (driver, slow) = super::host::warm_driver_report(elapsed, true);
                        if isolate_cold_hold(elapsed, driver, slow) {
                            // Keep input blocked through the normal preload drain.
                            // Never retry after device loss or an incomplete flush.
                            let pending = flush_preload();
                            if pending != 0 {
                                tracing::error!(pending, "safe entry: preload drain timed out");
                                std::process::exit(74);
                            }
                            tracing::info!(made, driver_us = driver.as_micros() as u64, "safe entry: cold hold drained before input");
                            std::process::exit(73);
                        }
                    }
                    note_hold_ended();
                    HOLD.store(false, Ordering::Relaxed);
                    let (shader_cache_hits, shader_cache_misses) = crate::shader_cache::counts();
                    // The `_s` times are thread-seconds summed over every
                    // thread since the start, as in the "host pipelines: all
                    // made" line: they run past the wall time with workers
                    // side by side.
                    let secs = |ns: &AtomicU64| ns.load(Ordering::Relaxed) as f64 / 1e9;
                    tracing::info!(
                        made,
                        resident_graphics = KEPT_FOR_DRAWS.load(Ordering::Relaxed),
                        loaded_with_blob = super::blobs::LOADED.load(Ordering::Relaxed),
                        skipped_with_blob = super::blobs::PASSED_OVER.load(Ordering::Relaxed),
                        created_without_blob = super::blobs::MADE.load(Ordering::Relaxed),
                        manifest_skipped = super::manifest::SKIPPED.load(Ordering::Relaxed),
                        translating_s = format_args!("{:.1}", secs(&super::TRANSLATION_NS[0])),
                        waiting_for_translations_s = format_args!("{:.1}", secs(&super::TRANSLATION_NS[1])),
                        workers_making_s = format_args!("{:.1}", secs(&WORKER_NS[1])),
                        pipeline_queue_peak = HOLD_PEAK.load(Ordering::Relaxed),
                        blob_writer_queue_peak = super::blobs::queue_peak(),
                        shader_cache_hits,
                        shader_cache_misses,
                        worker_priority_boosts = BOOSTS.load(Ordering::Relaxed),
                        "pipelines: every queued one is made, the title gets its input"
                    );
                    if quad_prewarm() {
                        tracing::info!(
                            quad_variants_at_creation = QUAD_AT_CREATION.load(Ordering::Relaxed),
                            "pipelines (CINDER_QUAD_PREWARM): quad mask variants queued with their pipeline's creation"
                        );
                    }
                    if preload_asked(std::env::var("CINDER_PRELOAD").ok().as_deref()) {
                        preload_done(made);
                    }
                }
                if !HOLD.load(Ordering::Relaxed) {
                    batch_from = FINISHED.load(Ordering::Relaxed);
                    batch_made_from = super::blobs::MADE.load(Ordering::Relaxed);
                    batch_loaded_from = super::blobs::LOADED.load(Ordering::Relaxed);
                    if shown.take().is_some() {
                        crate::overlay::hide_top();
                    }
                    continue;
                }
            } else {
                empty_since = None;
            }
            if !hide_banner
                && (hold || of >= SHOWN_FROM)
                && shown != Some((made, of, loading_cache))
            {
                shown = Some((made, of, loading_cache));
                crate::overlay::show_at_top(progress_panel(made, of, loading_cache));
            }
        }
    });
    if let Err(e) = spawned {
        tracing::warn!(error = %e, "pipelines: no thread for their progress, the title is not held at its menu");
        note_hold_ended();
        HOLD.store(false, Ordering::Relaxed);
    }
}

/// The progress panel: the count, and a bar under it, the panel widened
/// for a title longer than the English one ([`crate::overlay::Panel::fit`]).
fn progress_panel(made: u64, of: u64, loading_cache: bool) -> crate::overlay::Panel {
    use crate::overlay::{Band, Panel, Row, Span, Tone};
    const COLUMNS: u16 = 40;
    let key = if loading_cache { "overlay.loading_pipelines" } else { "overlay.compiling_pipelines" };
    let title = cinder_core::i18n::text(key);
    let count = format!("{made} / {of}");
    let count_w = cinder_core::i18n::display_width(&count) as u16;
    let filled = if of == 0 { u16::MAX } else { (made * u64::from(u16::MAX) / of) as u16 };
    Panel {
        columns: COLUMNS,
        rows: vec![
            Row {
                band: Band::Plain,
                spans: vec![
                    Span { column: 0, text: title.into(), tone: Tone::Text },
                    Span { column: COLUMNS.saturating_sub(count_w), text: count, tone: Tone::Value },
                ],
            },
            Row { band: Band::Meter { parts: vec![(filled, [120, 170, 255])], mark: None, thick: 4 }, spans: Vec::new() },
        ],
    }
    .fit(COLUMNS)
}

/// Title pipelines created (with shaders): graphics and mesh, compute.
static CREATED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Waits for `p` while frame `frame` has budget left ([`WAIT_BUDGET`]).
///
/// The frame's budget is one for all threads together: a thread that
/// waits takes what is left of it and gives back what it did not use.
/// Counted only when a wait had ended, the budget was one per thread: each
/// of the title's five recording threads began its first wait of a frame
/// with nothing counted yet and waited the whole half second, 2.5 s of
/// waiting in every frame in which pipelines were being made (several runs:
/// "2504 ms waiting for pipelines" in each such frame).
fn run_with_frame_budget(
    spent_lock: &Mutex<(u64, Duration)>,
    budget: Duration,
    frame: u64,
    f: impl FnOnce(Duration),
) {
    let left = {
        let mut spent = spent_lock.lock().unwrap_or_else(|e| e.into_inner());
        if spent.0 != frame {
            *spent = (frame, Duration::ZERO);
        }
        let left = budget.saturating_sub(spent.1);
        spent.1 += left;
        left
    };
    if left.is_zero() {
        return;
    }
    let started = Instant::now();
    f(left);
    let whole = started.elapsed();
    BLOCKED_US.fetch_add(whole.as_micros() as u64, Ordering::Relaxed);
    let waited = whole.min(left);
    {
        let mut spent = spent_lock.lock().unwrap_or_else(|e| e.into_inner());
        // A frame that began meanwhile has its own budget.
        if spent.0 == frame {
            spent.1 = spent.1.saturating_sub(left - waited);
        }
    }
    #[cfg(feature = "diagnostics")]
    crate::copystat::add(crate::copystat::C::PipelineWaitUs, whole.as_micros() as u64);
}

fn wait(p: &Pending, frame: u64, sample: &mut observe::Wait) {
    let _zone = cinder_tracy::zone!("pipeline: wait in the frame's budget");
    // The frame the budget belongs to, and what was waited of it (or is
    // taken by a thread waiting now).
    static SPENT: Mutex<(u64, Duration)> = Mutex::new((u64::MAX, Duration::ZERO));
    run_with_frame_budget(&SPENT, WAIT_BUDGET, frame, |left| {
        // (A graphics pipeline takes a driver well under the budget mostly;
        // one made here can take longer, and the frame's budget is spent then.)
        let started = sample.start();
        let (here, _wait) = claim(p, !p.computes());
        if here {
            make_here(p);
        } else {
            until_made(p, left);
        }
        sample.end(started, here);
    });
}

/// Waits up to `budget` per title frame (shared across all threads) for a
/// worker to finish `p`, never calling `make_here()` on the title thread.
fn wait_budgeted(p: &Pending, frame: u64, budget: Duration, sample: &mut observe::Wait) {
    let _zone = cinder_tracy::zone!("pipeline: budgeted worker wait");
    static SPENT: Mutex<(u64, Duration)> = Mutex::new((u64::MAX, Duration::ZERO));
    run_with_frame_budget(&SPENT, budget, frame, |left| {
        let started = sample.start();
        let (_, _wait) = claim(p, false);
        until_made(p, left);
        sample.end(started, false);
    });
}

/// Where a pipeline stands with the makers.
const NOT_QUEUED: u8 = 0;
/// Listed, or created by the title, and asked for by nothing yet.
const QUEUED: u8 = 1;
/// A draw or dispatch asks for it now ([`ready`]): ahead of the queued.
const REQUESTED: u8 = 2;
const MAKING: u8 = 3;

/// How far into the graphics lane [`Queue::pop`] looks for a pipeline
/// whose new shaders no other worker is compiling: a material's variants
/// run to more than 64 in the world's load (a model of the queue over its
/// 22,882 pipelines left 441 such starts at 64, 4 at 256).
const GRAPHICS_SCAN: usize = 256;

struct Queue {
    /// Compute pipelines, made ahead of the graphics variants: the slowest
    /// to make start with every worker free, not as the last few. (Each
    /// lane in the order queued: largest shaders first took a quarter
    /// longer, 2,164 s against 1,731 s for the whole set made anew.)
    compute_queued: VecDeque<Arc<Pending>>,
    queued: VecDeque<Arc<Pending>>,
    requested: VecDeque<Arc<Pending>>,
    /// A requested pipeline may already be building with the request lane empty.
    play_waits: usize,
    /// Limit on speculative starts only, refreshed by the progress thread.
    memory_cap: usize,
    /// Consecutive low samples for deferred work. Never blocks requested draws.
    low_samples: u8,
    /// Every shader a popped pipeline had ([`Pending::stage_keys`]): the
    /// first pipeline with one has the driver compile it.
    started: BTreeSet<usize>,
    /// Of those, the ones the first pipeline is still being made with, and
    /// by which worker: until that worker pops again ([`Queue::done`]).
    compiling: Vec<(usize, usize)>,
}

impl Queue {
    const fn new() -> Self {
        Self {
            compute_queued: VecDeque::new(),
            queued: VecDeque::new(),
            requested: VecDeque::new(),
            play_waits: 0,
            memory_cap: usize::MAX,
            low_samples: 0,
            started: BTreeSet::new(),
            compiling: Vec::new(),
        }
    }

    /// Worker `worker` made what it popped last (or leaves).
    fn done(&mut self, worker: usize) {
        self.compiling.retain(|&(w, _)| w != worker);
    }

    /// Queues a pipeline, or puts a queued one among those asked for.
    /// Returns whether it is new to the queue, or `None` if nothing changed.
    fn push(&mut self, p: &Arc<Pending>, priority: u8) -> Option<bool> {
        let prev = p.queue_state.load(Ordering::Relaxed);
        if prev >= priority {
            return None;
        }
        p.queue_state.store(priority, Ordering::Relaxed);
        if priority == REQUESTED {
            self.requested.push_back(p.clone());
        } else if p.computes() {
            self.compute_queued.push_back(p.clone());
        } else {
            self.queued.push_back(p.clone());
        }
        Some(prev == NOT_QUEUED)
    }

    /// The next pipeline for worker `worker` to make, marked as being made
    /// by it ([`Pending::maker`]) under the queue's lock.
    #[cfg(test)]
    fn pop(&mut self, worker: usize) -> Option<Arc<Pending>> {
        self.pop_allowed(worker, true)
    }

    fn pop_allowed(&mut self, worker: usize, any: bool) -> Option<Arc<Pending>> {
        self.done(worker);
        // A requested entry can have been claimed by a title thread ([`claim`]).
        let requested = std::iter::from_fn(|| self.requested.pop_front())
            .find(|p| p.queue_state.load(Ordering::Relaxed) == REQUESTED);
        // Keep taking requests, even with only one worker. Pause only new
        // speculative starts, including when a large backlog lifts the cap.
        if requested.is_none() && (!any || self.play_waits != 0) {
            return None;
        }
        let p = requested
            .or_else(|| {
                std::iter::from_fn(|| self.compute_queued.pop_front())
                    .find(|p| p.queue_state.load(Ordering::Relaxed) == QUEUED)
            })
            .or_else(|| self.pop_graphics())?;
        for key in p.stage_keys() {
            if self.started.insert(key) {
                self.compiling.push((worker, key));
            }
        }
        p.queue_state.store(MAKING, Ordering::Relaxed);
        p.maker.store(worker_id(worker), Ordering::Release);
        Some(p)
    }

    /// The first queued graphics pipeline none of whose shaders another
    /// worker is compiling for the first time, within [`GRAPHICS_SCAN`] of
    /// the front; else the front one. The host driver compiles each new
    /// shader at the pipeline it first comes with and reuses it whatever
    /// the partner or state (NVIDIA, cold cache: 5.0 s for a pipeline with
    /// a new mesh and pixel shader, 37 ms with both compiled), and the title
    /// creates a material's variants one after another. Taken in order, 12
    /// workers started 5,943 of the world load's 22,882 pipelines while one
    /// of their shaders was being compiled elsewhere, and the driver compiled
    /// it again: 8,354 s of process time; 7 such starts and 7,164 s (-14 %)
    /// with this (2,000 of them: 1,151-1,177 s against 856-907 s).
    /// Only the order changes, never what is made.
    fn pop_graphics(&mut self) -> Option<Arc<Pending>> {
        // A queued entry can have been asked for since, and claimed.
        while self.queued.front().is_some_and(|p| p.queue_state.load(Ordering::Relaxed) != QUEUED) {
            self.queued.pop_front();
        }
        let compiling = &self.compiling;
        let at = if compiling.is_empty() {
            0
        } else {
            self.queued
                .iter()
                .take(GRAPHICS_SCAN)
                .position(|p| {
                    p.queue_state.load(Ordering::Relaxed) == QUEUED
                        && !p.stage_keys().any(|k| compiling.iter().any(|&(_, c)| c == k))
                })
                .unwrap_or(0)
        };
        self.queued.remove(at)
    }
}
static QUEUE: Mutex<Queue> = Mutex::new(Queue::new());
static AVAILABLE: Condvar = Condvar::new();

/// Queues `p`, or puts it ahead of the queued for a draw that asks. Queue
/// changes and worker claims happen under the same lock.
fn start(p: &Arc<Pending>, priority: u8) {
    if p.refuse_if_lost() { return; }
    // An ask looks under the lock ([`Queue::push`]): a worker may be about
    // to release the pipeline it is making ([`Pending::make`]).
    if priority != REQUESTED && p.queue_state.load(Ordering::Relaxed) >= priority {
        return;
    }
    if !workers() {
        if p.queue_state.swap(MAKING, Ordering::Relaxed) == NOT_QUEUED {
            if let Some(sample) = observe::enqueue(p, "inline", waiting()) {
                sample.emit(p);
            }
            p.make(0);
        }
        return;
    }
    let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    if crate::host::device_lost() {
        drop(queue);
        p.refuse_when(true);
        return;
    }
    let mut sample = None;
    if let Some(new) = queue.push(p, priority) {
        if new {
            if trace::enabled() && in_world() {
                p.trace.enqueued();
            }
            let waiting = WAITING.fetch_add(1, Ordering::Relaxed) + 1;
            PEAK.fetch_max(waiting, Ordering::Relaxed);
            HOLD_PEAK.fetch_max(waiting, Ordering::Relaxed);
            let kind = if priority == REQUESTED { "request" } else { "warm" };
            sample = observe::enqueue(p, kind, waiting);
        }
        AVAILABLE.notify_one();
        if priority == REQUESTED || bulk_building() {
            REQUEST_AVAILABLE.notify_one();
        }
    }
    drop(queue);
    if let Some(sample) = sample {
        sample.emit(p);
    }
}

// Request-only workers must not take the last wake for background work.
static REQUEST_AVAILABLE: Condvar = Condvar::new();

// A lead storage worker may borrow one speculative start while serving an
// overdue read. Never interrupt a compile or reduce requested work.
static LATE_READS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[must_use]
pub fn servicing_late_read() -> impl Drop {
    struct Reading;
    impl Drop for Reading {
        fn drop(&mut self) {
            if LATE_READS.fetch_sub(1, Ordering::Relaxed) == 1 {
                REQUEST_AVAILABLE.notify_one();
            }
        }
    }
    LATE_READS.fetch_add(1, Ordering::Relaxed);
    Reading
}

fn speculative_cap(cap: usize, bulk: bool, reading: bool) -> usize {
    if !bulk && reading && cap > 1 { cap - 1 } else { cap }
}

#[test]
fn late_reads_leave_requested_work_and_one_speculative_worker() {
    for cap in 0..=4 {
        assert_eq!(speculative_cap(cap, true, true), cap);
        assert_eq!(speculative_cap(cap, false, false), cap);
        assert_eq!(speculative_cap(cap, false, true), if cap > 1 { cap - 1 } else { cap });
    }
    let first = servicing_late_read();
    let second = servicing_late_read();
    drop(first);
    assert_eq!(LATE_READS.load(Ordering::Relaxed), 1);
    drop(second);
    assert_eq!(LATE_READS.load(Ordering::Relaxed), 0);
}

fn next(worker: usize, index: usize) -> Arc<Pending> {
    let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        let bulk = !in_world() || bulk_building();
        let any_cap = crate::commit_pressure::background_cap(if bulk {
            usize::MAX
        } else {
            in_world_worker_cap()
        });
        let eligible = index < speculative_cap(any_cap, bulk, LATE_READS.load(Ordering::Relaxed) != 0);
        // A backlog alone (bulk_building at 64 jobs) must not defeat
        // the pause. Only startup and a blocking phase need a progress floor.
        let any = eligible && index < queue.memory_cap
            && (queue.low_samples < 2 || !in_world() || AT_PHASES.load(Ordering::Relaxed));
        let requested = eligible || index < in_world_requested_cap();
        if (any || requested) && let Some(p) = queue.pop_allowed(worker, any) {
            return p;
        }
        queue.done(worker);
        if any {
            queue = AVAILABLE.wait(queue).unwrap_or_else(|e| e.into_inner());
        } else {
            // Transfer a wake taken across the bulk-to-world transition.
            AVAILABLE.notify_one();
            queue = REQUEST_AVAILABLE.wait_timeout(queue, Duration::from_millis(100))
                .unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}

/// How many workers make pipelines: three quarters of the logical
/// processors, 2 to 24. A worker is busy for the whole of a compile (the
/// driver's compiler runs on the calling thread), and the whole set is
/// made while the title stands at its menu ([`holding_input`]), where it
/// has little to do itself. On a 32-thread PC (16 cores) the
/// driver's compiles run side by side, at a cost each: the 176 compute
/// pipelines over 0.2 s that one run made one or two at a time took 344 s
/// there, 427 s with eight in flight (1.24 times as long each)
/// and 710 s with 24 (an offline warm of that time on an empty cache, our
/// translation on the same threads, 2.06 times): 8 / 1.24 = 6.5 and
/// 24 / 2.06 = 11.7 compiles' worth at once. Offline, 32 threads made the
/// 83,579 listed pipelines anew in 253 s.
///
/// Fewer on a PC with less memory ([`default_workers_for`]), and more
/// while the title is held at its menu ([`hold_workers_for`]): the second
/// count, of which those past the first leave when the hold ends.
/// On AMD the default is capped at 8: the driver's compiler (amdxc64)
/// crashes under parallel load (cinder #208). An explicit
/// `CINDER_PRELOAD_THREADS` (or `CINDER_PRELOAD_CPU`) value still wins:
/// `low`, `medium`, `high`, `max` or a number.
fn worker_count() -> (usize, usize) {
    let logical = cinder_core::processors::available(4);
    let ram_gib = total_ram_gib();
    let default = default_workers_for(logical, ram_gib);
    let env_val = std::env::var("CINDER_PRELOAD_THREADS")
        .or_else(|_| std::env::var("CINDER_PRELOAD_CPU"))
        .ok();
    let asked = match env_val.as_deref().map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("low") => Some((logical / 4).max(1)),
        Some("medium" | "med") => Some((logical / 2).max(2)),
        Some("high") => Some((logical * 3 / 4).clamp(2, 24)),
        Some("max" | "full") => Some(logical.clamp(2, 32)),
        Some(n) => n.parse::<usize>().ok().map(|v| v.clamp(1, 32)),
        None => None,
    };
    let (mut workers, mut while_held) = match asked {
        Some(n) => (n, n),
        None => (default.min(logical), hold_workers_for(logical, ram_gib).min(logical)),
    };
    let amd_capped = asked.is_none() && amd_host();
    if amd_capped {
        workers = workers.min(8);
        while_held = while_held.min(8);
        tracing::info!(
            workers,
            while_held,
            logical,
            "host pipeline workers: AMD default capped at 8 (amdxc64 compiler crashes, cinder #208; CINDER_PRELOAD_THREADS wins)"
        );
    }
    let in_world = in_world_worker_cap();
    let in_world_requested = in_world_requested_cap();
    tracing::info!(
        workers,
        while_held,
        in_world,
        in_world_requested,
        logical,
        ram_gib = ?ram_gib,
        "host pipeline workers: started"
    );
    (workers, while_held)
}

/// CPU-scaled background compile cap during active gameplay (`vodka-rdna #236`
/// / MiniXS `#501`): `(logical / 6).clamp(1, 3)` — specifically `2` on 6C/12T
/// (Ryzen 5 5600) so background compiles do not starve recording threads.
fn in_world_worker_cap_for(logical: usize) -> usize {
    (logical / 6).clamp(1, 3)
}

fn in_world_requested_cap_for(logical: usize, in_world: usize) -> usize {
    (logical / 3).clamp(2, 3).max(in_world)
}

/// Active-gameplay background compile worker cap, overrideable via
/// `CINDER_IN_WORLD_PIPELINE_WORKERS`.
#[cfg_attr(not(test), allow(dead_code))]
fn in_world_worker_cap() -> usize {
    static CAP: OnceLock<usize> = OnceLock::new();
    *CAP.get_or_init(|| {
        let logical = cinder_core::processors::available(4);
        let default = in_world_worker_cap_for(logical);
        std::env::var("CINDER_IN_WORLD_PIPELINE_WORKERS")
            .ok()
            .and_then(|s| s.trim().parse::<usize>().ok())
            .filter(|&n| n > 0)
            .unwrap_or(default)
            .clamp(1, 24)
    })
}

fn in_world_requested_cap() -> usize {
    static CAP: OnceLock<usize> = OnceLock::new();
    *CAP.get_or_init(|| {
        let logical = cinder_core::processors::available(4);
        in_world_requested_cap_for(logical, in_world_worker_cap())
    })
}

/// Free memory budgeted per warm-start blob-load worker (`VODKA #2997`).
const WARM_BYTES_PER_WORKER: u64 = 1 << 29;
/// Pipelines begun without a usable blob before warm-start workers leave.
const WARM_UNCACHED_LIMIT: u64 = 8;

/// Maximum workers a warm start may run: one per logical processor (at most
/// 24). `None` leaves the pool as planned when the count was asked for or the
/// vendor policy caps it (e.g. AMD `amdxc64` limit of 8).
fn warm_ceiling(logical: usize, asked: Option<usize>, amd_capped: bool) -> Option<usize> {
    (asked.is_none() && !amd_capped).then(|| logical.clamp(2, 24))
}

fn uncached_creations() -> u64 {
    let cache = super::blobs::cache_summary();
    cache.no_entry + cache.damaged + cache.refused
}

fn startup_cache_cold(uncached: u64) -> bool {
    uncached > WARM_UNCACHED_LIMIT
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WarmPool {
    steady: usize,
    started: usize,
    ceiling: Option<usize>,
}

impl WarmPool {
    /// Warm-start target worker count, keeping 512 MiB per extra worker and
    /// 4 GiB clear of low-headroom pressure.
    fn warm_target(&self, holding: bool, uncached: u64, headroom: Option<u64>) -> usize {
        let (Some(ceiling), Some(headroom)) = (self.ceiling, headroom) else {
            return self.started;
        };
        if !holding || startup_cache_cold(uncached) {
            return self.started;
        }
        let kept = (self.started as u64).saturating_mul(512 << 20).saturating_add(4 << 30);
        let extra = usize::try_from(headroom.saturating_sub(kept) / WARM_BYTES_PER_WORKER)
            .unwrap_or(usize::MAX);
        self.started.saturating_add(extra).min(ceiling).max(self.started)
    }
}

struct WarmStart {
    pool: Option<WarmPool>,
    manifest: bool,
    taken: bool,
}

impl WarmStart {
    const fn new() -> Self {
        Self { pool: None, manifest: false, taken: false }
    }

    fn pool_started(&mut self, pool: WarmPool) -> Option<WarmPool> {
        self.pool = Some(pool);
        self.take()
    }

    fn manifest_loaded(&mut self) -> Option<WarmPool> {
        self.manifest = true;
        self.take()
    }

    fn take(&mut self) -> Option<WarmPool> {
        if self.taken || !self.manifest {
            return None;
        }
        let pool = self.pool?;
        self.taken = true;
        Some(pool)
    }
}

static WARM_START: Mutex<WarmStart> = Mutex::new(WarmStart::new());

/// Called when `super::manifest::load` loads entries (`VODKA #2997`).
/// Scales startup blob-load workers up to `warm_ceiling` while the menu hold
/// is active and the cache remains warm; added workers retire immediately if
/// more than [`WARM_UNCACHED_LIMIT`] creations miss the cache.
pub(super) fn warm_manifest_loaded() {
    let pool = WARM_START.lock().unwrap_or_else(|e| e.into_inner()).manifest_loaded();
    if let Some(pool) = pool {
        add_warm_start_workers(pool);
    }
}

fn add_warm_start_workers(pool: WarmPool) {
    let headroom = avail_memory_headroom().map(|(commit, phys)| commit.min(phys));
    let target = pool.warm_target(holding_input(), uncached_creations(), headroom);
    let mut workers = pool.started;
    while workers < target && spawn_worker_slot(Some((workers, pool.steady)), true) {
        workers += 1;
    }
    if workers > pool.started {
        tracing::info!(
            added = workers - pool.started,
            workers,
            headroom_mb = ?headroom.map(|b| b >> 20),
            "host pipeline workers: warm start, more until the startup queue is drained"
        );
    }
}

fn memory_status() -> Option<windows_sys::Win32::System::SystemInformation::MEMORYSTATUSEX> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut mem = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..unsafe { std::mem::zeroed() }
    };
    // SAFETY: `dwLength` is initialized to the struct's exact size.
    if unsafe { GlobalMemoryStatusEx(&mut mem) } != 0 {
        Some(mem)
    } else {
        None
    }
}

/// Installed physical RAM in GiB (rounded down), or `None` if unavailable.
fn total_ram_gib() -> Option<u64> {
    memory_status().filter(|m| m.ullTotalPhys > 0).map(|m| m.ullTotalPhys >> 30)
}

/// Tightest of Windows virtual commit headroom (`ullAvailPageFile`) and
/// physical free RAM (`ullAvailPhys`): monitoring both prevents compile
/// bursts from exhausting physical RAM and disk-thrashing the pagefile (#239).
fn avail_memory_headroom() -> Option<(u64, u64)> {
    memory_status().map(|m| (m.ullAvailPageFile, m.ullAvailPhys))
}

/// Reserve live commit and physical RAM for the title. Budget 600 MiB
/// per worker (LarpCity #1661). Counting every admitted lane at peak
/// avoids tracking in-flight driver allocations across samples.
fn compile_room(reading: Option<(u64, u64)>) -> usize {
    let Some((commit, physical)) = reading else { return usize::MAX };
    let room = commit.saturating_sub(3 << 30).min(physical.saturating_sub(1 << 30));
    (room / (600 << 20)).max(1) as usize
}

// Preserve the one-lane startup floor. In play, leave speculative
// work queued (never pop and re-enqueue) until both reserves recover.
fn deferred_pressure(previous: u8, reading: Option<(u64, u64)>) -> u8 {
    let Some((commit, physical)) = reading else { return 0 };
    let room = commit.min(physical);
    if room < 1536 << 20 {
        previous.saturating_add(1).min(2)
    } else if previous == 2 && room < 1792 << 20 {
        2
    } else {
        0
    }
}

fn refresh_compile_room() {
    if !crate::commit_pressure::enabled() {
        return;
    }
    // Sample outside the queue lock. Keep the existing bulk guard and
    // job-aware retention policy independent of this short-term budget.
    let reading = avail_memory_headroom();
    let cap = compile_room(reading);
    let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let was_paused = queue.low_samples == 2;
    queue.low_samples = deferred_pressure(queue.low_samples, reading);
    if cap > queue.memory_cap || (was_paused && queue.low_samples < 2) {
        REQUEST_AVAILABLE.notify_all();
    }
    queue.memory_cap = cap;
}

const BULK_MEM_LOW_BYTES: u64 = 2 << 30;
const BULK_MEM_RESUME_BYTES: u64 = 3 << 30;
const BULK_THROTTLED_WORKERS: usize = 2;

fn bulk_building() -> bool {
    HOLD.load(Ordering::Relaxed) || AT_PHASES.load(Ordering::Relaxed) || WAITING.load(Ordering::Relaxed) >= 64
}

fn should_throttle_memory(throttled: bool, commit: u64, phys: u64) -> bool {
    if throttled {
        commit < BULK_MEM_RESUME_BYTES || phys < BULK_MEM_RESUME_BYTES
    } else {
        commit < BULK_MEM_LOW_BYTES || phys < BULK_MEM_LOW_BYTES
    }
}

static BULK_MEM_STATE: Mutex<BulkMemState> = Mutex::new(BulkMemState::new());
static BULK_MEM_THROTTLED_HINT: AtomicBool = AtomicBool::new(false);

struct BulkMemState {
    checks: u64,
    throttled: bool,
    warned: bool,
    last_sample: Option<Instant>,
}

impl BulkMemState {
    const fn new() -> Self {
        Self {
            checks: 0,
            throttled: false,
            warned: false,
            last_sample: None,
        }
    }
}

fn update_bulk_mem_state(
    state: &mut BulkMemState,
    bulk: bool,
    now: Instant,
    sample: impl FnOnce() -> Option<(u64, u64)>,
) -> (bool, Option<(u64, u64)>) {
    const SAMPLE_STRIDE: u64 = 8;
    const RESAMPLE_INTERVAL: Duration = Duration::from_millis(100);

    if !bulk {
        state.throttled = false;
        state.last_sample = None;
        return (false, None);
    }
    if !state.throttled {
        let check = state.checks;
        state.checks = state.checks.wrapping_add(1);
        if !check.is_multiple_of(SAMPLE_STRIDE) {
            return (false, None);
        }
    } else if state
        .last_sample
        .is_some_and(|t| now.saturating_duration_since(t) < RESAMPLE_INTERVAL)
    {
        return (true, None);
    }
    let Some((commit, phys)) = sample() else {
        // Leave `state.throttled` untouched on transient query failure so hysteresis
        // is not clobbered, while letting this waiter proceed rather than hanging.
        return (false, None);
    };
    state.last_sample = Some(now);
    let next = should_throttle_memory(state.throttled, commit, phys);
    state.throttled = next;
    let warn = if next && !state.warned {
        state.warned = true;
        Some((commit, phys))
    } else {
        None
    };
    (next, warn)
}

fn bulk_mem_should_wait() -> bool {
    let (wait, warn) = {
        let mut state = BULK_MEM_STATE.lock().unwrap_or_else(|e| e.into_inner());
        update_bulk_mem_state(&mut state, bulk_building(), Instant::now(), avail_memory_headroom)
    };
    BULK_MEM_THROTTLED_HINT.store(wait, Ordering::Relaxed);
    if let Some((commit, phys)) = warn {
        tracing::warn!(
            avail_commit_mb = commit >> 20,
            avail_phys_mb = phys >> 20,
            "host pipeline workers: low Windows memory headroom; throttling bulk compile to 2 workers until memory drains"
        );
    }
    wait
}

/// During bulk first-time pipeline compilation, cap extra workers (`worker >= 2`)
/// if Windows commit headroom OR available physical RAM drops below 2 GiB until
/// both recover above 3 GiB (or bulk compilation ends).
fn wait_for_memory_headroom(worker_idx: usize, hold_role: Option<(usize, usize)>) {
    loop {
        if !bulk_building() {
            if BULK_MEM_THROTTLED_HINT.swap(false, Ordering::Relaxed) {
                let mut state = BULK_MEM_STATE.lock().unwrap_or_else(|e| e.into_inner());
                state.throttled = false;
                state.last_sample = None;
            }
            return;
        }
        if worker_idx < BULK_THROTTLED_WORKERS
            || WORKERS.load(Ordering::Relaxed) <= BULK_THROTTLED_WORKERS as u64
        {
            return;
        }
        if let Some((i, steady)) = hold_role
            && leaves(i, steady, holding_input())
        {
            return;
        }
        if !bulk_mem_should_wait() {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Opts the process out of Windows 11 EcoQoS execution-speed throttling.
fn disable_process_power_throttling() {
    // SAFETY: plain call on our own process pseudo-handle; `state` outlives the call.
    unsafe {
        use windows::Win32::System::Threading::{
            GetCurrentProcess, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
            ProcessPowerThrottling, SetProcessInformation,
        };
        let state = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            StateMask: 0,
        };
        let _ = SetProcessInformation(
            GetCurrentProcess(),
            ProcessPowerThrottling,
            (&raw const state).cast(),
            size_of_val(&state) as u32,
        );
    }
}

/// Opts a pipeline compile worker out of Windows 11 EcoQoS thread power
/// throttling so unfocused/Alt-Tabbed pipeline builds keep full CPU clocks.
fn disable_worker_power_throttling() {
    // SAFETY: plain call on our own thread pseudo-handle; `state` outlives the call.
    unsafe {
        use windows::Win32::System::Threading::{
            GetCurrentThread, SetThreadInformation, THREAD_POWER_THROTTLING_CURRENT_VERSION,
            THREAD_POWER_THROTTLING_EXECUTION_SPEED, THREAD_POWER_THROTTLING_STATE,
            ThreadPowerThrottling,
        };
        let state = THREAD_POWER_THROTTLING_STATE {
            Version: THREAD_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: THREAD_POWER_THROTTLING_EXECUTION_SPEED,
            StateMask: 0,
        };
        let _ = SetThreadInformation(
            GetCurrentThread(),
            ThreadPowerThrottling,
            (&raw const state).cast(),
            size_of_val(&state) as u32,
        );
    }
}

/// Default pipeline compiler worker count: scaled to CPU threads AND capped by
/// physical RAM so concurrent D3D12 driver compiles (~400–600 MB working set each)
/// do not exhaust system memory or thrash the pagefile on 16–32 GiB PCs.
///
/// Measured on 12 threads with 32 GiB, the whole set made anew (83,961
/// pipelines, the driver's own cache empty): 8 workers 2,104 s and 9.9 GB
/// private at most, 9 workers 1,854 s and 9.5 GB, 12 workers 1,723 s and
/// 11.5 GB with 13 GB of the PC's memory still free.
fn default_workers_for(logical: usize, ram_gib: Option<u64>) -> usize {
    let cpu_target = (logical * 3 / 4).clamp(2, 24);
    cpu_target.min(memory_cap(ram_gib)).max(2)
}

/// The most workers a PC's memory lets compile at once.
fn memory_cap(ram_gib: Option<u64>) -> usize {
    // (A PC sold with n GiB reports a little under it: 31 for 32.)
    match ram_gib {
        Some(gb) if gb <= 16 => 4,
        Some(gb) if gb <= 24 => 6,
        Some(gb) if gb <= 32 => 12,
        Some(gb) if gb <= 64 => 16,
        Some(_) => 24,
        None => 8,
    }
}

/// How many workers make pipelines while the title is held at its menu
/// ([`holding_input`]): one for each logical processor, up to 24 and to what
/// the memory lets ([`memory_cap`]). The title draws its menu and nothing
/// else then, and the workers stay below its threads' priority.
fn hold_workers_for(logical: usize, ram_gib: Option<u64>) -> usize {
    logical.clamp(2, 24).min(memory_cap(ram_gib)).max(default_workers_for(logical, ram_gib))
}

/// Whether worker `index` leaves: one of those only the hold has
/// ([`hold_workers_for`]), once the hold is over.
fn leaves(index: usize, steady: usize, holding: bool) -> bool {
    index >= steady && !holding
}

/// The pipeline workers' stack size, if not the default (2 MiB).
///
/// The host driver compiles on these threads: under Wine, vkd3d-proton's
/// DXIL to SPIR-V translation recurses deep enough to pass 2 MiB on some of
/// the title's programs (taken from the Darner fork, `0a7cc751e`).
/// `CINDER_WORKER_STACK_MB=<n>` sets it (`0`: the default); unset, 64 MiB
/// under Wine, the default elsewhere. Reserved, not committed: it costs
/// address space, not memory.
fn worker_stack() -> Option<usize> {
    let mb = std::env::var("CINDER_WORKER_STACK_MB").ok().and_then(|v| v.trim().parse::<usize>().ok());
    match mb {
        Some(0) => None,
        Some(mb) => Some(mb.min(1024) << 20),
        None => crate::host::on_wine().then_some(64 << 20),
    }
}

/// Starts the workers ([`worker_count`]) on first use.
fn workers() -> bool {
    static RUNNING: OnceLock<bool> = OnceLock::new();
    *RUNNING.get_or_init(|| {
        disable_process_power_throttling();
        feeder();
        crate::drivercache::warm_at_startup(|| crate::indirect::own_pipeline().is_some());
        let mut running = false;
        guard_start();
        let logical = cinder_core::processors::available(4);
        let env_val = std::env::var("CINDER_PRELOAD_THREADS")
            .or_else(|_| std::env::var("CINDER_PRELOAD_CPU"))
            .ok();
        let asked_present = env_val.is_some();
        let (steady, while_held) = worker_count();
        refresh_compile_room();
        let amd_capped = !asked_present && amd_host();
        let mut started = 0usize;
        for _ in 0..while_held {
            if spawn_worker_slot(Some((started, steady)), false) {
                running = true;
                started += 1;
            }
        }
        let warm_pool = WarmPool {
            steady,
            started,
            ceiling: if running {
                warm_ceiling(logical, asked_present.then_some(steady), amd_capped)
            } else {
                None
            },
        };
        let to_add = WARM_START.lock().unwrap_or_else(|e| e.into_inner()).pool_started(warm_pool);
        if let Some(pool) = to_add {
            add_warm_start_workers(pool);
        }
        running
    })
}

/// Whether the workers run at normal priority while the title is held at
/// its menu ([`holding_input`]), and below normal only from then on.
/// `CINDER_PIPELINE_HOLD_PRIORITY=normal|below`.
fn raise_in_hold() -> bool {
    static RAISE: OnceLock<bool> = OnceLock::new();
    *RAISE.get_or_init(|| parse_raise_in_hold(std::env::var("CINDER_PIPELINE_HOLD_PRIORITY").ok().as_deref()))
}

fn parse_raise_in_hold(value: Option<&str>) -> bool {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("normal" | "1") => true,
        Some("below" | "below_normal" | "0") => false,
        _ => RAISE_IN_HOLD_DEFAULT,
    }
}

const RAISE_IN_HOLD_DEFAULT: bool = false;

/// Whether a worker runs at normal priority for the pipeline it makes next.
fn raised_now(holding: bool, raise_in_hold: bool) -> bool {
    holding && raise_in_hold
}

/// Workers a waiting thread can raise ([`boost_maker`]); any past these
/// keep their own priority throughout.
const BOOSTABLE: usize = 64;

/// Each worker's thread, duplicated with only the rights to set and read
/// its priority ([`register_worker`]); 0 before it starts or if that
/// failed. Never closed: a waiter may hold one it just read, and a closed
/// handle's value can be reused for another object; a thread that left
/// keeps a valid handle its priority calls fail on.
static WORKER_HANDLES: [AtomicUsize; BOOSTABLE] = [const { AtomicUsize::new(0) }; BOOSTABLE];

/// Boost state per worker in [`BOOSTED`]: unboosted, provisionally
/// checking ownership under [`PRIORITY_LOCKS`], or raised to normal priority.
/// Separating `BOOST_CHECKING` from `BOOST_RAISED` keeps `after_made`
/// lock-free when unboosted without letting a stale waiter's provisional
/// check make a live waiter (or `boost_on_pop`) skip raising on its
/// lock-free fast path.
const BOOST_NONE: u8 = 0;
const BOOST_CHECKING: u8 = 1;
const BOOST_RAISED: u8 = 2;

/// Workers raised to normal priority by a thread waiting for the pipeline
/// they make ([`boost_maker`]), until they set themselves back
/// ([`after_made`]). Set and cleared only under the worker's lock
/// ([`PRIORITY_LOCKS`]); read without it only to skip taking it.
static BOOSTED: [AtomicU8; BOOSTABLE] = [const { AtomicU8::new(BOOST_NONE) }; BOOSTABLE];

/// Taken around each change of worker `i`'s priority and of its mark in
/// [`BOOSTED`], by the worker and by the threads that raise it: every
/// priority call on one worker is ordered by it, so a worker never sets
/// itself back over a raise it has not seen, and a raise never lands after
/// the worker is done with the pipeline it was for. Not taken by a worker
/// whose priority stays as it knows it, nor by a waiter that finds it marked.
static PRIORITY_LOCKS: [Mutex<()>; BOOSTABLE] = [const { Mutex::new(()) }; BOOSTABLE];

/// Worker `i`'s id in [`Pending::maker`]: its index plus one.
fn worker_id(i: usize) -> u32 {
    u32::try_from(i + 1).unwrap_or(u32::MAX)
}

/// Sets the calling worker's own priority: normal, or below normal.
/// Whether it was set.
fn set_own_thread_priority(normal: bool) -> bool {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL, THREAD_PRIORITY_NORMAL,
    };
    let priority = if normal { THREAD_PRIORITY_NORMAL } else { THREAD_PRIORITY_BELOW_NORMAL };
    // SAFETY: a plain call on our own thread's pseudo handle.
    unsafe { SetThreadPriority(GetCurrentThread(), priority) != 0 }
}

/// Keeps worker `i`'s thread handle for [`boost_maker`] (on the worker's own thread).
fn register_worker(i: usize) {
    use windows_sys::Win32::Foundation::{DuplicateHandle, HANDLE};
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetCurrentThread, THREAD_QUERY_LIMITED_INFORMATION, THREAD_SET_LIMITED_INFORMATION,
    };
    let Some(slot) = WORKER_HANDLES.get(i) else { return };
    let mut handle: HANDLE = std::ptr::null_mut();
    // SAFETY: duplicates this thread's pseudo handle into a real one, for
    // this process, with no options.
    let duplicated = unsafe {
        DuplicateHandle(
            GetCurrentProcess(),
            GetCurrentThread(),
            GetCurrentProcess(),
            &mut handle,
            THREAD_SET_LIMITED_INFORMATION | THREAD_QUERY_LIMITED_INFORMATION,
            0,
            0,
        )
    } != 0;
    if duplicated {
        slot.store(handle as usize, Ordering::Release);
    } else {
        tracing::debug!(worker = i, "host pipeline workers: no handle to raise one by, waits on it are not boosted");
    }
}

/// The worker a thread waiting for a pipeline raises: the one making it
/// (`maker`, its index plus one, [`Pending::maker`]), unless it is made or
/// past [`BOOSTABLE`].
fn boost_target(maker: u32, made: bool) -> Option<usize> {
    let i = usize::try_from(maker).ok()?.checked_sub(1)?;
    (!made && i < BOOSTABLE).then_some(i)
}

/// Raises a worker (`raise`) and marks it raised (`mark`), under its lock
/// (`lock`), if it is not marked yet and still makes the pipeline the raise
/// is for (`still_making`): whether it raised it. A `raise` that fails
/// (false) leaves it unmarked. Once at most, never retried: the worker
/// clears the mark and sets itself back only under the same lock
/// ([`after_made`], [`set_own_priority`]), so no raise lands unmarked after
/// it set itself back, and none outlasts the pipeline it was for.
///
/// `BOOST_CHECKING` is stored before `still_making` looks, as the worker
/// gives the pipeline up ([`Making`]) before it looks at the mark
/// ([`after_made`]), all sequentially consistent: either the worker sees
/// `!= BOOST_NONE` and waits for the lock to clear it, or `still_making`
/// sees the pipeline given up and the mark returns to `BOOST_NONE` with no
/// raise. Because the lock-free fast path only skips on `BOOST_RAISED`, a
/// stale waiter checking an already-finished pipeline never causes a
/// concurrent live waiter or `boost_on_pop` to skip raising.
fn raise_marked(
    lock: &Mutex<()>,
    mark: &AtomicU8,
    still_making: impl FnOnce() -> bool,
    raise: impl FnOnce() -> bool,
) -> bool {
    if mark.load(Ordering::Acquire) == BOOST_RAISED {
        return false;
    }
    let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
    if mark.load(Ordering::Relaxed) == BOOST_RAISED {
        return false;
    }
    mark.store(BOOST_CHECKING, Ordering::SeqCst);
    if still_making() && raise() {
        mark.store(BOOST_RAISED, Ordering::SeqCst);
        return true;
    }
    mark.store(BOOST_NONE, Ordering::SeqCst);
    false
}

/// A worker's priority as it knows it (`raised`, [`raised_now`]) after a
/// pipeline: forgotten if a waiter raised it meanwhile (`mark`), so the
/// worker sets it again before its next pipeline. Waiters only raise; only
/// the worker lowers itself. Its lock (`lock`) is taken only when
/// `mark != BOOST_NONE`.
fn after_made(lock: &Mutex<()>, mark: &AtomicU8, raised: Option<bool>) -> Option<bool> {
    if mark.load(Ordering::SeqCst) == BOOST_NONE {
        return raised;
    }
    let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
    if mark.swap(BOOST_NONE, Ordering::SeqCst) == BOOST_RAISED { None } else { raised }
}

/// Sets a worker's own priority (`set`, normal if true) to `want` for its
/// next pipeline, unless it has it already as it knows it (`raised`), or a
/// waiter raised it (`mark`): raised, it stays so until [`after_made`].
/// The priority it knows then. Under its lock (`lock`) only to change it,
/// so no waiter's raise falls between the look at the mark and the change.
fn set_own_priority(
    lock: &Mutex<()>,
    mark: &AtomicU8,
    raised: Option<bool>,
    want: bool,
    set: impl FnOnce(bool),
) -> Option<bool> {
    if raised == Some(want) {
        return raised;
    }
    let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
    if mark.load(Ordering::Relaxed) == BOOST_RAISED {
        return raised;
    }
    set(want);
    Some(want)
}

/// Raises a worker that just took `p` ([`Queue::pop`]) itself (`raise`), if
/// a draw asked for `p` before ([`ready`] marks the ask before it queues it,
/// under the queue's lock): whether it did ([`raise_marked`]). A thread that
/// waits for `p` and looks at its maker later ([`boost_maker`]) finds it
/// marked and leaves it.
fn boost_on_pop(lock: &Mutex<()>, mark: &AtomicU8, p: &Pending, raise: impl FnOnce() -> bool) -> bool {
    p.asked.load(Ordering::Relaxed) != u64::MAX && raise_marked(lock, mark, || true, raise)
}

/// Raises the worker making `p` (`raise`, given its index), through its
/// lock and mark in `locks` and `marks` ([`raise_marked`]): whether it did.
/// Its maker is looked at again under the lock, so a worker that finished
/// `p` or gave it up to another meanwhile is left as it is.
fn boost_maker_in(p: &Pending, locks: &[Mutex<()>], marks: &[AtomicU8], raise: impl FnOnce(usize) -> bool) -> bool {
    let target = || boost_target(p.maker.load(Ordering::SeqCst), p.made.get().is_some());
    let Some(i) = target() else { return false };
    let (Some(lock), Some(mark)) = (locks.get(i), marks.get(i)) else { return false };
    raise_marked(lock, mark, || target() == Some(i), || raise(i))
}

/// Raises the worker making `p` to normal priority, for a thread that waits
/// for it: a below-normal worker is otherwise preempted by the title's own
/// threads while the title's render thread waits on it (priority
/// inversion). Once per worker until it sets itself back ([`after_made`]);
/// never one that is done with `p` ([`boost_maker_in`]).
fn boost_maker(p: &Pending) {
    let raised = boost_maker_in(p, &PRIORITY_LOCKS, &BOOSTED, |i| {
        let handle = WORKER_HANDLES[i].load(Ordering::Acquire);
        // SAFETY: a handle of ours with the right to set the priority, never closed.
        handle != 0
            && unsafe {
                use windows_sys::Win32::System::Threading::{SetThreadPriority, THREAD_PRIORITY_NORMAL};
                SetThreadPriority(handle as windows_sys::Win32::Foundation::HANDLE, THREAD_PRIORITY_NORMAL) != 0
            }
    });
    if raised {
        BOOSTS.fetch_add(1, Ordering::Relaxed);
    }
}

/// Workers raised by a waiting thread ([`boost_maker`]), since the start.
static BOOSTS: AtomicU64 = AtomicU64::new(0);

/// Gives up a pipeline's maker (`slot`, [`Pending::maker`]) when the worker
/// whose id it holds (`id`, [`worker_id`]) is done with it, however
/// [`Pending::make`] ends. Left to another worker that took it since: one
/// released unasked ([`Pending::release_if_unasked`]) can be asked for,
/// queued and taken again before the worker that released it gets here.
struct Making<'a> {
    slot: &'a AtomicU32,
    id: u32,
}

impl<'a> Making<'a> {
    fn new(slot: &'a AtomicU32, id: u32) -> Self {
        Self { slot, id }
    }
}

impl Drop for Making<'_> {
    fn drop(&mut self) {
        // Sequentially consistent, before the worker looks at its mark
        // ([`raise_marked`]).
        let _ = self.slot.compare_exchange(self.id, 0, Ordering::SeqCst, Ordering::SeqCst);
    }
}

/// Hold-role assigned to each spawned worker slot so crash replacements inherit
/// their predecessor's steady/hold index instead of collapsing to `0`.
#[derive(Clone, Copy, Default)]
struct WorkerRole {
    hold: Option<(usize, usize)>,
    warm_extra: bool,
}
static WORKER_ROLES: Mutex<Vec<WorkerRole>> = Mutex::new(Vec::new());

/// Starts one pipeline worker, preserving `hold_role` across [`lost`] replacements.
fn spawn_worker_slot(hold_role: Option<(usize, usize)>, warm_extra: bool) -> bool {
    let slot = NEXT_SLOT.fetch_add(1, Ordering::Relaxed);
    {
        let mut roles = WORKER_ROLES.lock().unwrap_or_else(|e| e.into_inner());
        if roles.len() <= slot {
            roles.resize(slot + 1, WorkerRole::default());
        }
        roles[slot] = WorkerRole { hold: hold_role, warm_extra };
    }
    let mut builder = std::thread::Builder::new().name(format!("cinder-pipelines-{slot}"));
    if let Some(stack) = worker_stack() {
        builder = builder.stack_size(stack);
    }
    // The new thread can exit (or fault) before spawn returns.
    WORKERS.fetch_add(1, Ordering::Relaxed);
    let spawned = builder.spawn(move || {
        disable_worker_power_throttling();
        WORKER_SLOT.set((slot, crate::host::thread_id()));
        register_worker(slot);
        let worker_idx = hold_role.map_or(slot, |(i, _)| i);
        // Its lock and mark ([`PRIORITY_LOCKS`], [`BOOSTED`]); a worker past
        // them (a replacement for one the compiler crashed under, [`lost`])
        // has its own, which no waiter raises by.
        let spare = (Mutex::new(()), AtomicU8::new(BOOST_NONE));
        let (lock, mark) = match (PRIORITY_LOCKS.get(slot), BOOSTED.get(slot)) {
            (Some(lock), Some(mark)) => (lock, mark),
            _ => (&spare.0, &spare.1),
        };
        let mut raised: Option<bool> = None;
        loop {
            if warm_extra && startup_cache_cold(uncached_creations()) {
                static TOLD: AtomicBool = AtomicBool::new(false);
                if !TOLD.swap(true, Ordering::Relaxed) {
                    tracing::info!(
                        uncached = uncached_creations(),
                        "host pipeline workers: pipelines are compiled without a cached blob, the warm-start workers leave"
                    );
                }
                QUEUE.lock().unwrap_or_else(|e| e.into_inner()).done(slot);
                WORKERS.fetch_sub(1, Ordering::Relaxed);
                AVAILABLE.notify_one();
                return;
            }
            if let Some((i, steady)) = hold_role
                && leaves(i, steady, holding_input())
            {
                QUEUE.lock().unwrap_or_else(|e| e.into_inner()).done(slot);
                WORKERS.fetch_sub(1, Ordering::Relaxed);
                return;
            }
            wait_for_memory_headroom(worker_idx, hold_role);
            if let Some((i, steady)) = hold_role
                && leaves(i, steady, holding_input())
            {
                QUEUE.lock().unwrap_or_else(|e| e.into_inner()).done(slot);
                WORKERS.fetch_sub(1, Ordering::Relaxed);
                return;
            }
            let asked = Instant::now();
            let p = next(slot, worker_idx);
            // A draw asked for it before this worker took it: raised from the
            // start, and set back after it ([`after_made`]).
            if boost_on_pop(lock, mark, &p, || set_own_thread_priority(true)) {
                BOOSTS.fetch_add(1, Ordering::Relaxed);
            }
            // Below the title's own threads (loading, recording), but not
            // while it is held at its menu, where it has little to do
            // ([`raise_in_hold`]); not over a raise a waiter made meanwhile
            // ([`set_own_priority`]).
            let want = raised_now(holding_input(), raise_in_hold());
            raised = set_own_priority(lock, mark, raised, want, |normal| {
                set_own_thread_priority(normal);
            });
            let began = Instant::now();
            BUSY.fetch_add(1, Ordering::Relaxed);
            {
                // Cleared however `make` ends: no stale maker for a waiter
                // to raise. If the compiler crashes in here this thread never
                // returns: `lost` accounts for what follows for it.
                let _making = Making::new(&p.maker, worker_id(slot));
                let _compile = Compile::begin(slot, &p);
                p.make(worker_id(slot));
            }
            BUSY.fetch_sub(1, Ordering::Relaxed);
            // Raised by a waiter: only the worker sets itself back, at its
            // next pipeline ([`after_made`]).
            raised = after_made(lock, mark, raised);
            let ns = |d: Duration| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX);
            WORKER_NS[0].fetch_add(ns(began - asked), Ordering::Relaxed);
            WORKER_NS[1].fetch_add(ns(began.elapsed()), Ordering::Relaxed);
            finished();
        }
    });
    if let Err(e) = spawned {
        WORKERS.fetch_sub(1, Ordering::Relaxed);
        tracing::warn!(error = %e, "host pipeline workers: one not started");
        false
    } else {
        true
    }
}
/// The workers' time since the start, in ns: waiting for a pipeline to
/// make, and making them (of which the translations' and the host's are
/// `TRANSLATION_NS` and the blobs' counts). Read by [`say_drained`].
static WORKER_NS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// The most pipelines waiting at once since the workers last ran out.
static PEAK: AtomicU64 = AtomicU64::new(0);

/// The most pipelines waiting at once since the start: never reset, unlike
/// [`PEAK`] ([`say_drained`]); said when the hold ends ([`progress`]).
static HOLD_PEAK: AtomicU64 = AtomicU64::new(0);

/// The workers ran out of work: the "host pipelines: all made" line, after
/// a batch of 10 or more.
fn say_drained() {
    use super::blobs::{LOADED, MADE};
    if PEAK.swap(0, Ordering::Relaxed) >= 10 {
        let (from_blob, compiled) = super::blobs::in_play_counts();
        tracing::debug!(
            made = MADE.load(Ordering::Relaxed),
            loaded = LOADED.load(Ordering::Relaxed),
            made_by_title_threads = MADE_HERE.load(Ordering::Relaxed),
            created_in_play = from_blob.n + compiled.n,
            created_in_play_from_blob = from_blob.n,
            from_blob_driver_ms = format_args!("{:.1}", from_blob.total_ms),
            from_blob_longest_ms = format_args!("{:.1}", from_blob.longest_ms),
            created_in_play_compiled = compiled.n,
            compiled_driver_ms = format_args!("{:.1}", compiled.total_ms),
            compiled_longest_ms = format_args!("{:.1}", compiled.longest_ms),
            blocked_ms_total = format_args!("{:.3}", blocked_ms()),
            kept_for_draws = KEPT_FOR_DRAWS.load(Ordering::Relaxed),
            kept_compute = KEPT_COMPUTE.load(Ordering::Relaxed),
            released_unasked = RELEASED.load(Ordering::Relaxed),
            not_made_blob_on_disk = super::blobs::PASSED_OVER.load(Ordering::Relaxed),
            lasting_waits_kept = KEPT[0].load(Ordering::Relaxed),
            lasting_waits_lost = KEPT[1].load(Ordering::Relaxed),
            lasting_wait_ms = KEPT_MS.load(Ordering::Relaxed),
            created_graphics = CREATED[0].load(Ordering::Relaxed),
            created_compute = CREATED[1].load(Ordering::Relaxed),
            skipped_compiler_crash_list = SKIPPED_BAD.load(Ordering::Relaxed),
            workers_lost_to_compiler_crashes = GUARD_CAUGHT.load(Ordering::Relaxed),
            short_wait_episodes = SHORT[0].load(Ordering::Relaxed),
            short_wait_episode_ms = SHORT[1].load(Ordering::Relaxed),
            watchdog_feeds = FEEDS.load(Ordering::Relaxed),
            resident_gb = format_args!("{:.1}", crate::host::private_resident() as f64 / 1e9),
            workers_waiting_s = WORKER_NS[0].load(Ordering::Relaxed) / 1_000_000_000,
            workers_making_s = WORKER_NS[1].load(Ordering::Relaxed) / 1_000_000_000,
            translating_s = super::TRANSLATION_NS[0].load(Ordering::Relaxed) / 1_000_000_000,
            waiting_for_translations_s =
                super::TRANSLATION_NS[1].load(Ordering::Relaxed) / 1_000_000_000,
            "host pipelines: all made"
        );
    }
}

/// Breakable-glass alpha prepass pixel shader that crashes AMD's `amdxc64`
/// shader compiler on RX 9060 XT / 9070 XT (RDNA 4). Kept on RX 6000/7000
/// (leaving it out there makes car glass turn black or flicker) and skipped
/// automatically on RDNA 4 unless `CINDER_AMD_GLASS_PREPASS=1`; `=0` forces skip.
const AMD_GLASS_PREPASS: &str = "cad3ecfdcdcf2a7d";

/// Car head and tail lamp lens alpha prepass (`PS_AlphaPrepass`,
/// `3f1c61d954b46f31`): on AMD cards leaving its pipelines out removes the
/// "TV static" sparkle on car lamp lenses while the lens itself stays drawn by
/// other programs (Clancy v1.9.6). `CINDER_AMD_SKIP_LENS_PREPASS=0` keeps it.
const AMD_LENS_PREPASS: &str = "3f1c61d954b46f31";

/// Parses `CINDER_LEAVE_OUT` hashes (with an optional `0x` prefix) and invalid entries.
fn parse_leave_out(value: Option<&str>) -> (Vec<String>, Vec<String>) {
    let mut hashes = Vec::new();
    let mut invalid = Vec::new();
    for raw in value.unwrap_or_default().split(',') {
        let token = raw.trim();
        if token.is_empty() {
            continue;
        }
        let hash = token
            .strip_prefix("0x")
            .or_else(|| token.strip_prefix("0X"))
            .unwrap_or(token)
            .to_ascii_lowercase();
        if hash.len() == 16 && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            if !hashes.contains(&hash) {
                hashes.push(hash);
            }
        } else {
            invalid.push(token.to_owned());
        }
    }
    (hashes, invalid)
}

/// Shader hashes whose pipelines are skipped via `CINDER_LEAVE_OUT=<hash>[,...]`.
fn leave_out() -> &'static [String] {
    static HASHES: OnceLock<Vec<String>> = OnceLock::new();
    HASHES.get_or_init(|| {
        let value = std::env::var("CINDER_LEAVE_OUT").ok();
        let (hashes, invalid) = parse_leave_out(value.as_deref());
        if !invalid.is_empty() {
            tracing::warn!(
                invalid = ?invalid,
                valid = hashes.len(),
                "CINDER_LEAVE_OUT ignored invalid shader hash entries"
            );
        }
        hashes
    })
}

fn glass_left_out_for(is_amd: bool, is_rdna4: bool, asked: Option<&str>) -> bool {
    if !is_amd {
        return false;
    }
    match asked.map(str::trim) {
        Some(v) if v == "1" || v.eq_ignore_ascii_case("on") || v.eq_ignore_ascii_case("true") => false,
        Some(v) if v == "0" || v.eq_ignore_ascii_case("off") || v.eq_ignore_ascii_case("false") => true,
        _ => is_rdna4,
    }
}

fn amd_glass_left_out(shaders: &[Arc<Shader>]) -> bool {
    static OUT: OnceLock<bool> = OnceLock::new();
    let out = *OUT.get_or_init(|| {
        let host = crate::host::host();
        let is_amd = host.is_some_and(|h| h.is_amd());
        let is_rdna4 = host.is_some_and(|h| h.is_rdna4());
        let asked = std::env::var("CINDER_AMD_GLASS_PREPASS").ok();
        let out = glass_left_out_for(is_amd, is_rdna4, asked.as_deref());
        if is_amd {
            tracing::info!(left_out = out, is_rdna4, "pipelines: breakable-glass prepass on AMD (CINDER_AMD_GLASS_PREPASS)");
        }
        out
    });
    out && shaders.iter().any(|s| s.hash.eq_ignore_ascii_case(AMD_GLASS_PREPASS))
}

fn lens_prepass_left_out(is_amd: bool, asked: Option<&str>) -> bool {
    let kept = asked.map(str::trim).is_some_and(|v| {
        v == "0" || v.eq_ignore_ascii_case("off") || v.eq_ignore_ascii_case("false") || v.eq_ignore_ascii_case("no")
    });
    is_amd && !kept
}

fn amd_lens_left_out(shaders: &[Arc<Shader>]) -> bool {
    static OUT: OnceLock<bool> = OnceLock::new();
    let out = *OUT.get_or_init(|| {
        let is_amd = crate::host::host().is_some_and(|h| h.is_amd());
        let asked = std::env::var("CINDER_AMD_SKIP_LENS_PREPASS").ok();
        let out = lens_prepass_left_out(is_amd, asked.as_deref());
        if is_amd {
            tracing::info!(left_out = out, "pipelines: car lamp lens alpha prepass on AMD (CINDER_AMD_SKIP_LENS_PREPASS)");
        }
        out
    });
    out && shaders.iter().any(|s| s.hash.eq_ignore_ascii_case(AMD_LENS_PREPASS))
}

fn left_out(shaders: &[Arc<Shader>]) -> Option<&'static str> {
    if !leave_out().is_empty() && shaders.iter().any(|s| leave_out().contains(&s.hash)) {
        return Some("named in CINDER_LEAVE_OUT");
    }
    if amd_glass_left_out(shaders) {
        return Some("AMD RDNA 4 amdxc64 breakable-glass prepass crash workaround (CINDER_AMD_GLASS_PREPASS=1 keeps it)");
    }
    if amd_lens_left_out(shaders) {
        return Some("AMD car lamp lens TV-static sparkle prepass workaround (CINDER_AMD_SKIP_LENS_PREPASS=0 keeps it)");
    }
    None
}

#[cfg(test)]
#[test]
fn amd_prepass_policies_match_card_and_switches() {
    // Glass prepass: kept on RDNA 3 (RX 7900 XT), skipped on RDNA 4 unless forced.
    assert!(!glass_left_out_for(true, false, None));
    assert!(glass_left_out_for(true, true, None));
    assert!(!glass_left_out_for(true, true, Some("1")));
    assert!(glass_left_out_for(true, false, Some("0")));
    assert!(!glass_left_out_for(false, true, None));
    // Lens prepass: skipped on AMD unless explicitly kept with 0/off/false/no.
    assert!(lens_prepass_left_out(true, None));
    assert!(lens_prepass_left_out(true, Some("1")));
    assert!(!lens_prepass_left_out(true, Some("0")));
    assert!(!lens_prepass_left_out(true, Some(" off ")));
    assert!(!lens_prepass_left_out(false, None));
    // Cull/shadow wait defaults on, warm compute defaults on for 16GB+ VRAM & 24GB+ RAM AMD.
    assert!(cull_chain_bare("PS_DownsampleMinDepth"));
    assert!(cull_chain_bare("CS_HiZBuild"));
    assert!(!cull_chain_bare("PS_DefaultOpaque"));
    assert!(shadow_wait_for(None));
    assert!(!shadow_wait_for(Some("0")));
    assert!(warm_compute_enabled_for(None, true, false, 20 << 30, Some(48)));
    assert!(!warm_compute_enabled_for(None, true, false, 8 << 30, Some(48)));
    assert!(!warm_compute_enabled_for(Some("0"), true, false, 20 << 30, Some(48)));
    assert!(warm_compute_enabled_for(Some("1"), false, false, 8 << 30, Some(16)));
}

/// Compiler crashes and hangs recorded by the runtime guard, one per line
/// (`warm-bad.txt` beside the pipeline blobs). Ported from RedHex's
/// `pipeline/known.rs`, from eikkapine/jaxe amd 09023980: recorded entries
/// use `<key> fp=<fingerprint> ...` so older binaries still see the key in
/// column one while translator updates retry them automatically; bare
/// `<key> ...` lines remain compatible and `#` begins a comment.
pub(crate) const WARM_BAD_FILE: &str = "warm-bad.txt";

/// Pipelines not made for being on the warm-bad list: the driver's compiler
/// crashed on them before.
static SKIPPED_BAD: AtomicU64 = AtomicU64::new(0);
/// Workers the driver's compiler crashed under and `lost` replaced.
static GUARD_CAUGHT: AtomicU64 = AtomicU64::new(0);

/// The keys of the pipelines the driver's compiler crashed or hung on.
/// Loaded on first use; `CINDER_WARM_BAD=0` leaves the file unread.
static BAD_KEYS: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// Whether `warm-bad.txt` is ignored (`CINDER_WARM_BAD=0`).
fn warm_bad_disabled() -> bool {
    std::env::var("CINDER_WARM_BAD").is_ok_and(|v| v.trim() == "0")
}

/// Whether the host GPU is an AMD card (read-only use of the existing host
/// detector; `host.rs` is untouched by this lane).
fn amd_host() -> bool {
    static AMD: OnceLock<bool> = OnceLock::new();
    *AMD.get_or_init(|| crate::host::host().is_some_and(|h| h.is_amd()))
}

/// Translator revision for the failure journal only. Pipeline and shader
/// cache keys are independent of this record.
fn warm_fingerprint() -> String {
    let mut h = blake3::Hasher::new();
    for source in cinder_shader::sources().iter().copied().chain([include_str!("../shader_cache.rs")]) {
        h.update(&(source.len() as u64).to_le_bytes());
        h.update(source.as_bytes());
    }
    h.update(env!("CARGO_PKG_VERSION").as_bytes());
    h.finalize().to_hex()[..16].to_owned()
}

fn scoped_fingerprint(
    device: super::blobs::WindowsIdentity,
    revision: &str,
    settings: &[u8; 32],
    replacements: &[u8; 32],
) -> String {
    let mut h = blake3::Hasher::new();
    h.update(&device.adapter);
    h.update(&device.driver.to_le_bytes());
    h.update(&[u8::from(device.pix)]);
    h.update(revision.as_bytes());
    h.update(settings);
    h.update(replacements);
    h.finalize().to_hex()[..16].to_owned()
}

// Snapshot the effective translation switches while the driver is healthy.
// Leave the larger source and replacement hashes lazy until a journal is used.
fn guard_settings() -> &'static [u8; 32] {
    static SETTINGS: OnceLock<[u8; 32]> = OnceLock::new();
    SETTINGS.get_or_init(|| {
        let mut settings = blake3::Hasher::new();
        crate::shader_cache::hash_translation_settings(&mut settings, cinder_shader::emit::host_float_bits());
        *settings.finalize().as_bytes()
    })
}

/// Use the already selected native device. Never query DXGI from the watcher
/// after a driver crash. Incomplete identity allows only in-process strikes.
fn guard_fingerprint() -> Option<&'static str> {
    static FP: OnceLock<String> = OnceLock::new();
    let device = super::blobs::windows_identity()?;
    Some(FP.get_or_init(|| {
        scoped_fingerprint(device, &warm_fingerprint(), guard_settings(), &crate::shader_replace::identity())
    }))
}

fn is_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Formats a `warm-bad.txt` entry with the pipeline key in column one (so
/// older binaries still quarantine the key) and a tagged fingerprint so
/// translator updates retry it automatically.
fn format_bad_entry(key: &str, fingerprint: &str, reason: &str) -> String {
    if reason.is_empty() {
        format!("{key} fp={fingerprint}")
    } else {
        format!("{key} fp={fingerprint} {reason}")
    }
}

/// Pipeline keys from `warm-bad.txt` that apply to `fingerprint`.
///
/// Blank lines and `#` comments are ignored. Entries tagged with a
/// fingerprint (`<key> fp=<16-hex-fingerprint> ...`, or
/// `<16-hex-fingerprint> <32-hex-key> ...`) apply only when their
/// fingerprint matches `fingerprint`, so a translator update
/// automatically retries them. Legacy or manually added bare-key lines
/// (`<key> ...`) continue to apply regardless of fingerprint.
fn parse_bad_keys(text: &str, fingerprint: &str) -> HashSet<String> {
    let mut keys = HashSet::new();
    for line in text.lines() {
        let line = line.trim_start();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(first) = parts.next() else {
            continue;
        };
        if let Some(second) = parts.next() {
            if let Some(fp) = second.strip_prefix("fp=")
                && is_hex(fp, 16)
            {
                if fp == fingerprint {
                    keys.insert(first.to_owned());
                }
                continue;
            }
            if is_hex(first, 16) && is_hex(second, 32) {
                if first == fingerprint {
                    keys.insert(second.to_owned());
                }
                continue;
            }
        }
        keys.insert(first.to_owned());
    }
    keys
}

/// A first crash of `key`'s pipeline under `fingerprint`: a comment line, so
/// it leaves nothing out by itself ([`parse_bad_keys`] and older builds skip
/// `#` lines).
fn strike_line(key: &str, fingerprint: &str, shaders: &str) -> String {
    format!("# strike {key} fp={fingerprint} ended the compiler once: {shaders}")
}

/// Whether `listed` holds a strike for `key` under `fingerprint`.
fn has_strike(listed: &str, key: &str, fingerprint: &str) -> bool {
    let tag = format!("fp={fingerprint}");
    listed.lines().any(|line| {
        let mut parts = line.trim_start().strip_prefix("# strike ").into_iter().flat_map(str::split_whitespace);
        parts.next() == Some(key) && parts.next() == Some(tag.as_str())
    })
}

fn bad_keys<R>(f: impl FnOnce(&mut HashSet<String>) -> R) -> R {
    let mut keys = BAD_KEYS.lock().unwrap_or_else(|e| e.into_inner());
    let keys = keys.get_or_insert_with(|| {
        if warm_bad_disabled() {
            return Default::default();
        }
        let listed = super::blobs::dir()
            .and_then(|d| std::fs::read_to_string(d.join(WARM_BAD_FILE)).ok())
            .unwrap_or_default();
        if listed.is_empty() {
            return Default::default();
        }
        // No valid tagged entry matches the empty string. Preserve manual bare keys.
        parse_bad_keys(&listed, guard_fingerprint().unwrap_or(""))
    });
    f(keys)
}

fn is_bad_key(key: &str) -> bool {
    bad_keys(|keys| keys.contains(key))
}

/// Whether the driver's compiler crashes are caught
/// (`CINDER_COMPILER_GUARD=0`: not).
fn guard_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("CINDER_COMPILER_GUARD").map_or(true, |v| v.trim() != "0"))
}

/// Worker threads that can be told apart by the guard, over the run.
const MAX_SLOTS: usize = 128;
/// Per worker slot: its compile crashed (set in the handler), where.
static CRASHED: [AtomicBool; MAX_SLOTS] = [const { AtomicBool::new(false) }; MAX_SLOTS];
static FAULT_ADDR: [AtomicU64; MAX_SLOTS] = [const { AtomicU64::new(0) }; MAX_SLOTS];
static FAULT_RIP: [AtomicU64; MAX_SLOTS] = [const { AtomicU64::new(0) }; MAX_SLOTS];
static FAULT_ACCESS: [AtomicUsize; MAX_SLOTS] = [const { AtomicUsize::new(0) }; MAX_SLOTS];
static FAULT_TID: [AtomicU32; MAX_SLOTS] = [const { AtomicU32::new(0) }; MAX_SLOTS];
static FAULT_IN_CREATE: [AtomicBool; MAX_SLOTS] = [const { AtomicBool::new(false) }; MAX_SLOTS];
static NEXT_SLOT: AtomicUsize = AtomicUsize::new(0);
/// The event the handler signals (a Win32 handle).
static CRASH_EVENT: AtomicUsize = AtomicUsize::new(0);
struct ActiveJob {
    pipeline: Arc<Pending>,
    journal: Option<precompile_guard::Task<'static>>,
}

/// What each slot's worker is making. Never locked by the handler.
static ACTIVE_JOBS: Mutex<Vec<Option<ActiveJob>>> = Mutex::new(Vec::new());

fn take_job(slot: usize) -> Option<ActiveJob> {
    ACTIVE_JOBS.lock().unwrap_or_else(|e| e.into_inner()).get_mut(slot).and_then(Option::take)
}

/// Keep the opt-in journal's reference count recoverable if the worker
/// parks. Unguarded callers retain their original stack-owned task.
fn track_journal(task: precompile_guard::Task<'static>) -> Option<precompile_guard::Task<'static>> {
    if COMPILING.get() {
        let mut jobs = ACTIVE_JOBS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(Some(job)) = jobs.get_mut(WORKER_SLOT.get().0) {
            job.journal = Some(task);
            return None;
        }
    }
    Some(task)
}

thread_local! {
    /// This worker's slot (`usize::MAX`: none).
    static WORKER_SLOT: std::cell::Cell<(usize, u32)> = const { std::cell::Cell::new((usize::MAX, 0)) };
    /// Whether this thread is inside the compile of a pipeline.
    static COMPILING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A worker's compile of `p`: noted for the guard while it lasts.
struct Compile {
    slot: usize,
}

impl Compile {
    fn begin(slot: usize, p: &Arc<Pending>) -> Compile {
        if slot < MAX_SLOTS && CRASH_EVENT.load(Ordering::Acquire) != 0 {
            let mut jobs = ACTIVE_JOBS.lock().unwrap_or_else(|e| e.into_inner());
            if jobs.len() < MAX_SLOTS {
                jobs.resize_with(MAX_SLOTS, || None);
            }
            jobs[slot] = Some(ActiveJob { pipeline: p.clone(), journal: None });
            drop(jobs);
            COMPILING.set(true);
        }
        Compile { slot }
    }
}

impl Drop for Compile {
    fn drop(&mut self) {
        if COMPILING.replace(false) && self.slot < MAX_SLOTS {
            drop(take_job(self.slot)); // Journal I/O outside ACTIVE_JOBS.
        }
    }
}

/// Installs the handler for the driver's compiler crashing (AMD's does on an
/// RX 9070 XT, and not on the same pipelines in every run: an access of the
/// first pages in `amdxc64.dll`, cinder #208) and the thread that deals with
/// what it left. The handler does the least there is: it notes where,
/// signals, and leaves the worker asleep for good. No allocation, no lock,
/// no file: the crash may have been under any of them. The watcher puts the
/// pipeline on the list of those left out (`warm-bad.txt`), says it is not
/// made and starts another worker.
fn guard_start() {
    use windows_sys::Win32::System::Diagnostics::Debug::AddVectoredExceptionHandler;
    use windows_sys::Win32::System::Threading::CreateEventW;
    static ONCE: std::sync::Once = std::sync::Once::new();
    if !guard_on() {
        return;
    }
    ONCE.call_once(|| {
        // Only AMD's D3D12 compiler is known to crash so (#208): with no
        // `amdxc64.dll` in the process (other vendors, Wine/vkd3d) nothing
        // is caught, and where it is loaded only faults inside it are.
        let Some((base, end)) = amdxc_range() else {
            tracing::info!("the driver's compiler guard is not installed: amdxc64.dll is not loaded (not an AMD D3D12 driver)");
            return;
        };
        // Snapshot translation settings while the driver is healthy.
        if super::blobs::dir().is_some() && super::blobs::windows_identity().is_some() && !warm_bad_disabled() {
            let _ = guard_settings();
        }
        AMDXC_BASE.store(base, Ordering::Relaxed);
        AMDXC_END.store(end, Ordering::Release);
        // SAFETY: an unnamed auto-reset event, no security attributes.
        let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
        if event.is_null() {
            tracing::warn!("no event for the driver's compiler crashes: they are not caught");
            return;
        }
        // Workers cannot arm until both the VEH and the watcher exist.
        // SAFETY: the callback lives for the process and the event is still private.
        let handler = unsafe { AddVectoredExceptionHandler(1, Some(compiler_crashed)) };
        if handler.is_null() {
            let error = std::io::Error::last_os_error();
            unsafe { windows_sys::Win32::Foundation::CloseHandle(event) };
            tracing::warn!(%error, "AddVectoredExceptionHandler failed: compiler guard not installed");
            return;
        }
        let handle = event as usize;
        let spawned = std::thread::Builder::new().name("cinder-pipeline-watch".into()).spawn(move || watch(handle));
        if let Err(e) = spawned {
            // SAFETY: the event was never published and no watcher started.
            unsafe {
                windows_sys::Win32::System::Diagnostics::Debug::RemoveVectoredExceptionHandler(handler);
                windows_sys::Win32::Foundation::CloseHandle(event);
            }
            tracing::warn!(error = %e, "no thread for the driver's compiler crashes: they are not caught");
            return;
        }
        CRASH_EVENT.store(handle, Ordering::Release);
        tracing::info!("the driver's compiler crashing on a worker is caught (CINDER_COMPILER_GUARD=0: not)");
    });
}

/// Where `amdxc64.dll` is mapped, `[base, end)`: set once by [`guard_start`]
/// before the handler is added, read by the handler without a lock.
static AMDXC_BASE: AtomicU64 = AtomicU64::new(0);
static AMDXC_END: AtomicU64 = AtomicU64::new(0);

/// The range `amdxc64.dll` is mapped at, if it is loaded.
fn amdxc_range() -> Option<(u64, u64)> {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::ProcessStatus::{K32GetModuleInformation, MODULEINFO};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let name: Vec<u16> = "amdxc64.dll".encode_utf16().chain([0]).collect();
    // SAFETY: a NUL-terminated name; the module, if found, stays loaded with
    // the device, and the query only fills `info`.
    unsafe {
        let module = GetModuleHandleW(name.as_ptr());
        if module.is_null() {
            return None;
        }
        let mut info: MODULEINFO = std::mem::zeroed();
        if K32GetModuleInformation(GetCurrentProcess(), module, &mut info, std::mem::size_of::<MODULEINFO>() as u32) == 0 {
            return None;
        }
        let base = info.lpBaseOfDll as u64;
        Some((base, base + u64::from(info.SizeOfImage)))
    }
}

// Indexed-null write observed across AMD driver versions. See LarpCity
// 229c0233 and phoenixclyde #213 (funk-larp 7000d312, GPL-3.0-or-later).
// Keep Cinder's existing low-page policy. No other high address qualifies.
fn guarded_fault(
    record: &windows_sys::Win32::System::Diagnostics::Debug::EXCEPTION_RECORD,
    rip: u64,
    amdxc: std::ops::Range<u64>,
    slot: usize,
    compiling: bool,
    enabled: bool,
) -> bool {
    enabled && compiling && slot < MAX_SLOTS && amdxc.contains(&rip)
        && record.ExceptionCode == windows_sys::Win32::Foundation::EXCEPTION_ACCESS_VIOLATION
        && record.NumberParameters >= 2
        && (record.ExceptionInformation[1] < 0x10000
            || (record.ExceptionInformation[0] == 1 && record.ExceptionInformation[1] == 0x2000_000c))
}

/// Only publish to the watcher here. The driver may hold locks, including the allocator's.
unsafe extern "system" fn compiler_crashed(
    info: *mut windows_sys::Win32::System::Diagnostics::Debug::EXCEPTION_POINTERS,
) -> i32 {
    use windows_sys::Win32::System::Diagnostics::Debug::EXCEPTION_CONTINUE_SEARCH;
    use windows_sys::Win32::System::Threading::{SetEvent, Sleep};
    // SAFETY: Windows supplies a live record and context. Only x64 has a verified RIP.
    unsafe {
        let record = &*(*info).ExceptionRecord;
        #[cfg(target_arch = "x86_64")]
        let rip = (*(*info).ContextRecord).Rip;
        #[cfg(not(target_arch = "x86_64"))]
        let rip = 0;
        let event = CRASH_EVENT.load(Ordering::Acquire);
        let range = AMDXC_BASE.load(Ordering::Relaxed)..AMDXC_END.load(Ordering::Relaxed);
        let (slot, tid) = WORKER_SLOT.try_with(|s| s.get()).unwrap_or((usize::MAX, 0));
        let compiling = COMPILING.try_with(|c| c.get()).unwrap_or(false);
        if !guarded_fault(record, rip, range, slot, compiling, event != 0) {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        let _ = COMPILING.try_with(|c| c.set(false));
        let creating = super::host::IN_CREATE.try_with(|c| c.get()).unwrap_or(false);
        FAULT_IN_CREATE[slot].store(creating, Ordering::Relaxed);
        FAULT_TID[slot].store(tid, Ordering::Relaxed);
        FAULT_ACCESS[slot].store(record.ExceptionInformation[0], Ordering::Relaxed);
        FAULT_ADDR[slot].store(record.ExceptionInformation[1] as u64, Ordering::Relaxed);
        FAULT_RIP[slot].store(rip, Ordering::Relaxed);
        CRASHED[slot].store(true, Ordering::Release);
        SetEvent(event as windows_sys::Win32::Foundation::HANDLE);
        loop {
            Sleep(u32::MAX - 1);
        }
    }
}

/// How long pipelines may be in the making with none created by the driver
/// since its compiler crashed before the run is ended ([`watch`]). The
/// longest compiles seen took 14 s.
const STUCK_AFTER_CRASH: Duration = Duration::from_secs(120);

/// The thread that deals with the workers the compiler crashed under.
///
/// A crashed worker sleeps inside the driver, holding whatever the driver
/// held there: if that is a lock of its own, every later creation waits on
/// it for good and the title stands frozen. So after a crash, pipelines
/// in the making with none created or loaded by the driver for
/// [`STUCK_AFTER_CRASH`] end the run as a host failure.
fn watch(event: usize) {
    use windows_sys::Win32::System::Threading::{INFINITE, WaitForSingleObject};
    let created = || super::blobs::MADE.load(Ordering::Relaxed) + super::blobs::LOADED.load(Ordering::Relaxed);
    // Since the last crash: when, and the driver's creations then.
    let mut since: Option<(Instant, u64)> = None;
    loop {
        let wait = if since.is_some() { 5_000 } else { INFINITE };
        // SAFETY: the event lives as long as the process.
        unsafe { WaitForSingleObject(event as windows_sys::Win32::Foundation::HANDLE, wait) };
        for slot in 0..MAX_SLOTS {
            if CRASHED[slot].swap(false, Ordering::AcqRel) {
                lost(slot);
                since = Some((Instant::now(), created()));
            }
        }
        if let Some((at, then)) = since {
            // Disarmed only by the driver creating or loading a pipeline
            // again: `lost` already took the crashed worker out of the busy
            // count, so nothing in the making right after a crash says
            // nothing about the driver's state. While nothing is in the
            // making the clock restarts, so a later compile that never
            // returns (the crash left a driver lock held) still ends the run.
            if created() != then {
                since = None;
            } else if making_now() == 0 {
                since = Some((Instant::now(), then));
            } else if at.elapsed() >= STUCK_AFTER_CRASH {
                crate::host::fail(format_args!(
                    "pipelines: none created in {} s since the driver's compiler crashed, with {} in the making: \
                     the driver is stuck where the crash left it (CINDER_COMPILER_GUARD=0: not caught)",
                    STUCK_AFTER_CRASH.as_secs(),
                    making_now()
                ));
            }
        }
    }
}

/// Take the job exactly once. The parked worker cannot run its Drop handlers.
fn settle_parked(slot: usize) -> Option<Arc<Pending>> {
    let job = take_job(slot)?;
    let p = job.pipeline;
    drop(Making::new(&p.maker, worker_id(slot)));
    QUEUE.lock().unwrap_or_else(|e| e.into_inner()).done(slot);
    if FAULT_IN_CREATE[slot].swap(false, Ordering::Relaxed) {
        super::host::COMPILING.fetch_sub(1, Ordering::Relaxed);
    }
    let tid = FAULT_TID[slot].load(Ordering::Relaxed);
    let call = super::blobs::forget_parked_call(tid);
    let published = p.made.set(None).is_ok();
    std::sync::atomic::fence(Ordering::SeqCst);
    {
        let (lock, done) = &DONE;
        let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
        done.notify_all();
    }
    BUSY.fetch_sub(1, Ordering::Relaxed);
    WORKERS.fetch_sub(1, Ordering::Relaxed);
    finished();
    observe::lost_worker(&p, published);
    let rip = FAULT_RIP[slot].load(Ordering::Relaxed);
    let access = match FAULT_ACCESS[slot].load(Ordering::Relaxed) {
        0 => "read", 1 => "write", 8 => "execute", _ => "unknown",
    };
    tracing::error!(
        slot, tid, access, key = %p.key, shaders = ?p.shaders, ?call,
        address = format_args!("{:#x}", FAULT_ADDR[slot].load(Ordering::Relaxed)),
        rip = format_args!("{rip:#x}"),
        module = format_args!("amdxc64+{:#x}", rip.saturating_sub(AMDXC_BASE.load(Ordering::Relaxed))),
        "driver compiler crashed on a worker; pipeline unavailable"
    );
    Some(p)
}

fn record_crash(p: &Pending) {
    use std::io::Write;
    if !bad_keys(|keys| keys.insert(p.key.clone())) || warm_bad_disabled() {
        return;
    }
    let Some(dir) = super::blobs::dir() else { return };
    let Some(fp) = guard_fingerprint() else {
        tracing::warn!(key = %p.key, "incomplete device identity; compiler failure kept in memory only");
        return;
    };
    let path = dir.join(WARM_BAD_FILE);
    // This process inserts the key only once. A strike can be promoted
    // only by a matching key and device/translation scope in a later run.
    let listed = std::fs::read_to_string(&path).unwrap_or_default();
    let line = if has_strike(&listed, &p.key, fp) {
        format_bad_entry(&p.key, fp, &format!("ended the compiler in two runs: {:?}", p.shaders))
    } else {
        strike_line(&p.key, fp, &format!("{:?}", p.shaders))
    };
    if let Err(error) = std::fs::OpenOptions::new().create(true).append(true).open(&path)
        .and_then(|mut f| writeln!(f, "{line}"))
    {
        tracing::warn!(%error, key = %p.key, "could not record compiler failure in warm-bad.txt");
    }
}

/// The worker at `slot` is gone with the pipeline it was making.
fn lost(slot: usize) {
    let Some(p) = settle_parked(slot) else { return };
    let caught = GUARD_CAUGHT.fetch_add(1, Ordering::Relaxed) + 1;
    record_crash(&p);
    // Each crashed worker stays parked with what the driver allocated for
    // its compile (hundreds of MB), so replacements are bounded: past that
    // the run ends, saying so, rather than growing past the worker cap.
    let role = WORKER_ROLES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(slot)
        .copied().unwrap_or_default();
    if !can_replace(caught, NEXT_SLOT.load(Ordering::Relaxed)) {
        crate::host::fail(format_args!(
            "pipelines: the driver's compiler crashed {caught} times; worker replacement limit reached"
        ));
    } else if !spawn_worker_slot(role.hold, role.warm_extra) {
        crate::host::fail(format_args!("pipelines: could not replace crashed compiler worker {slot}"));
    }
}

/// Bound parked workers even if a sequence of distinct pipelines faults.
const MAX_GUARD_REPLACEMENTS: u64 = 8;

fn can_replace(caught: u64, next_slot: usize) -> bool {
    caught <= MAX_GUARD_REPLACEMENTS && next_slot < MAX_SLOTS
}

/// `CINDER_PRELOAD=1` (off unless set): the run only makes the pipelines the
/// list of earlier runs names, then leaves before any input, once the
/// list and the blobs are on disk; the next start finds them all and its
/// hold at the menu is short. `CINDER_PRELOAD_FLUSH_S` (default 120): how long
/// it waits at most for the blob writer before leaving.
fn flush_preload() -> u64 {
    super::blobs::save_created();
    // The blobs are written by their own thread: until it has none left.
    let limit = Duration::from_secs(flush_limit_s(std::env::var("CINDER_PRELOAD_FLUSH_S").ok().as_deref()));
    let began = Instant::now();
    while !flushed(super::blobs::queued_writes(), began.elapsed(), limit) {
        std::thread::sleep(Duration::from_millis(100));
    }
    super::blobs::queued_writes()
}

fn preload_done(made: u64) {
    let not_written = flush_preload();
    tracing::info!(made, blobs_not_written = not_written, "pipelines: preload done, leaving");
    std::process::exit(0);
}

const PRELOAD_FLUSH_S: u64 = 120;

/// Whether `CINDER_PRELOAD`'s value asks for a preload run, which leaves
/// before any input: only `1` (or `on`, `true`, `yes`), case and
/// surrounding whitespace ignored. Anything else, empty and `0 ` (cmd
/// keeps the space in `set CINDER_PRELOAD=0 && ...`) among them, is a
/// normal run.
fn preload_asked(value: Option<&str>) -> bool {
    value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
}

/// `CINDER_PRELOAD_FLUSH_S`'s value in seconds, [`PRELOAD_FLUSH_S`] when unset or not a number.
fn flush_limit_s(value: Option<&str>) -> u64 {
    value.and_then(|s| s.trim().parse().ok()).unwrap_or(PRELOAD_FLUSH_S)
}

/// Whether a preload run leaves: the blob writer has none queued (and had
/// a moment to be handed the last), or `limit` has passed. With a fixed
/// wait of 10 s a run of 12 workers left 5,722 of 74,632 blobs unwritten.
fn flushed(queued: u64, waited: Duration, limit: Duration) -> bool {
    waited >= limit || (queued == 0 && waited >= Duration::from_secs(1).min(limit))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_paused_guard_is_sampled_with_every_retention_setting_off() {
        assert!(commit_sample_wanted(false, false, true));
        assert!(!commit_sample_wanted(false, false, false));
        assert!(commit_sample_wanted(true, false, false));
        assert!(commit_sample_wanted(false, true, false));
    }

    #[test]
    fn effective_commit_ceiling_respects_job_caps_growth_and_hysteresis() {
        const GIB: u64 = 1 << 30;
        // Under a tighter Windows Job cap (24 GiB vs 80 GiB system), system pagefile growth must NOT inflate ceiling.
        let job_ceiling = effective_commit_ceiling(24 * GIB, Some(80 * GIB), 16 * GIB);
        assert_eq!(job_ceiling, 24 * GIB);
        let job_commit = SystemCommit {
            used: 21 * GIB,
            limit: 24 * GIB,
            ceiling: job_ceiling,
        };
        assert_eq!(job_commit.headroom(), 3 * GIB);
        assert!(drawn_commit_paused(false, job_commit.headroom()));

        // Unconstrained process (process_limit == sys_limit) includes growable pagefile headroom.
        let host_ceiling = effective_commit_ceiling(80 * GIB, Some(80 * GIB), 16 * GIB);
        assert_eq!(host_ceiling, 96 * GIB);
        let host_commit = SystemCommit {
            used: 77 * GIB,
            limit: 80 * GIB,
            ceiling: host_ceiling,
        };
        assert_eq!(host_commit.headroom(), 19 * GIB);
        assert!(!drawn_commit_paused(false, host_commit.headroom()));

        // Fixed pagefile (growth=0) and unknown system limit fall back safely to process_limit.
        assert_eq!(effective_commit_ceiling(64 * GIB, Some(64 * GIB), 0), 64 * GIB);
        assert_eq!(effective_commit_ceiling(64 * GIB, None, 16 * GIB), 64 * GIB);

        // Full 4 GiB pause / 5 GiB stay paused / 6 GiB resume hysteresis check.
        assert!(drawn_commit_paused(false, 4 * GIB - 1));
        assert!(!drawn_commit_paused(false, 4 * GIB));
        assert!(drawn_commit_paused(true, 5 * GIB));
        assert!(!drawn_commit_paused(true, 6 * GIB));
    }

    #[test]
    fn the_page_file_query_runs_once_per_interval_however_often_it_is_asked() {
        let cell = Mutex::new(None);
        let reads = std::cell::Cell::new(0u32);
        let read = || {
            reads.set(reads.get() + 1);
            u64::from(reads.get()) << 30
        };
        let start = Instant::now();
        let every = Duration::from_secs(30);
        // 1,000 stride checks inside one interval: one query.
        for k in 0..1000u64 {
            assert_eq!(
                cached(&cell, start + Duration::from_millis(k * 20), every, read),
                1 << 30
            );
        }
        assert_eq!(reads.get(), 1);
        // Due again at the interval: read once more, then kept.
        assert_eq!(cached(&cell, start + every, every, read), 2 << 30);
        assert_eq!(
            cached(&cell, start + every + Duration::from_secs(1), every, read),
            2 << 30
        );
        assert_eq!(reads.get(), 2);
    }

    #[test]
    fn the_world_load_marks_at_most_its_cap_and_none_when_commit_is_low() {
        for cap in [256u64, 512, 1024] {
            assert!(world_load_may_mark(0, cap, false));
            assert!(world_load_may_mark(cap - 1, cap, false));
            assert!(!world_load_may_mark(cap, cap, false));
            assert!(!world_load_may_mark(0, cap, true));
        }
        assert!(!world_load_may_mark(256, 256, false));
        assert!(world_load_may_mark(256, 512, false));
    }

    #[test]
    fn world_load_cap_scales_with_commit_headroom() {
        const GIB: u64 = 1 << 30;
        assert_eq!(world_load_cap(None), 256);
        assert_eq!(world_load_cap(Some(0)), 256);
        assert_eq!(world_load_cap(Some(8 * GIB - 1)), 256);
        assert_eq!(world_load_cap(Some(8 * GIB)), 512);
        assert_eq!(world_load_cap(Some(16 * GIB - 1)), 512);
        assert_eq!(world_load_cap(Some(16 * GIB)), 1024);
        assert_eq!(world_load_cap(Some(u64::MAX)), 1024);
    }

    #[test]
    fn world_load_admits_checks_on_stride_and_skips_refresh_at_or_above_cap() {
        let marked = AtomicU64::new(0);
        let low = AtomicBool::new(false);
        let skips = AtomicU64::new(0);
        let refreshes = AtomicU64::new(0);
        let state = Mutex::new(None);
        let t0 = Instant::now();
        let call = || {
            let obj = AtomicBool::new(false);
            let ok = admit_world_load_with(&obj, &marked, &low, &skips, &state, || t0, || {
                refreshes.fetch_add(1, Ordering::Relaxed);
            });
            assert_eq!(obj.load(Ordering::Relaxed), ok);
            ok
        };

        // 0: stride boundary -> refresh (1), admitted (marked -> 1)
        assert!(call());
        assert_eq!((refreshes.load(Ordering::Relaxed), marked.load(Ordering::Relaxed)), (1, 1));

        // 1..63 -> 63 is not a stride boundary -> no new refresh, admitted (marked -> 64)
        for _ in 1..63 {
            assert!(call());
        }
        assert_eq!(refreshes.load(Ordering::Relaxed), 1);
        assert!(call()); // at 63 -> marked becomes 64
        assert_eq!((refreshes.load(Ordering::Relaxed), marked.load(Ordering::Relaxed)), (1, 64));

        // 64: stride boundary -> refresh (2), admitted (marked -> 65)
        assert!(call());
        assert_eq!((refreshes.load(Ordering::Relaxed), marked.load(Ordering::Relaxed)), (2, 65));

        // Run up to 255 (128 and 192 trigger refreshes 3 and 4; 255 does not)
        for _ in 65..255 {
            assert!(call());
        }
        assert_eq!((refreshes.load(Ordering::Relaxed), marked.load(Ordering::Relaxed)), (4, 255));
        assert!(call()); // at 255 -> marked becomes 256, still 4 refreshes
        assert_eq!(
            (
                refreshes.load(Ordering::Relaxed),
                marked.load(Ordering::Relaxed),
                skips.load(Ordering::Relaxed)
            ),
            (4, 256, 0)
        );

        // 256 (multiple of 64!) and above: must skip refresh and return false.
        for expected_skip in 1..=256 {
            assert!(!call());
            assert_eq!(refreshes.load(Ordering::Relaxed), 4);
            assert_eq!(skips.load(Ordering::Relaxed), expected_skip);
            assert_eq!(marked.load(Ordering::Relaxed), 256);
        }

        // Explicitly verify past-cap values including 257 and 320 (320 % 64 == 0).
        for past in [256u64, 257, 320] {
            let m = AtomicU64::new(past);
            let s = AtomicU64::new(0);
            let r = AtomicU64::new(0);
            let st = Mutex::new(None);
            let obj = AtomicBool::new(false);
            assert!(!admit_world_load_with(&obj, &m, &low, &s, &st, || t0, || {
                r.fetch_add(1, Ordering::Relaxed);
            }));
            assert!(!obj.load(Ordering::Relaxed));
            assert_eq!(r.load(Ordering::Relaxed), 0);
            assert_eq!(s.load(Ordering::Relaxed), 1);
            assert_eq!(m.load(Ordering::Relaxed), past);
        }
    }

    #[test]
    fn world_load_admits_preserves_already_marked_and_rate_limits_low_commit_recovery() {
        let t0 = Instant::now();
        // Already-marked objects bypass cap, refresh, and low-commit pause without changing counters.
        for start in [0u64, 64, WORLD_LOAD_MAX, 320] {
            for is_low in [false, true] {
                let marked = AtomicU64::new(start);
                let low = AtomicBool::new(is_low);
                let skips = AtomicU64::new(0);
                let refreshes = AtomicU64::new(0);
                let state = Mutex::new(None);
                let obj = AtomicBool::new(true);
                assert!(admit_world_load_with(&obj, &marked, &low, &skips, &state, || t0, || {
                    refreshes.fetch_add(1, Ordering::Relaxed);
                }));
                assert!(obj.load(Ordering::Relaxed));
                assert_eq!(marked.load(Ordering::Relaxed), start);
                assert_eq!(skips.load(Ordering::Relaxed), 0);
                assert_eq!(refreshes.load(Ordering::Relaxed), 0);
            }
        }

        // At cap, low=true still skips via fast path with 0 refreshes and increments cap_skips.
        {
            let marked = AtomicU64::new(WORLD_LOAD_MAX);
            let low = AtomicBool::new(true);
            let skips = AtomicU64::new(0);
            let refreshes = AtomicU64::new(0);
            let state = Mutex::new(None);
            let obj = AtomicBool::new(false);
            assert!(!admit_world_load_with(&obj, &marked, &low, &skips, &state, || t0, || {
                refreshes.fetch_add(1, Ordering::Relaxed);
            }));
            assert_eq!(refreshes.load(Ordering::Relaxed), 0);
            assert_eq!(skips.load(Ordering::Relaxed), 1);
        }

        // Low-commit pause at 64: rate-limited recovery checks (<1s skipped, >=1s checks once, recovers when headroom returns).
        let clock = Mutex::new(t0);
        let marked = AtomicU64::new(64);
        let low = AtomicBool::new(false);
        let skips = AtomicU64::new(0);
        let refreshes = AtomicU64::new(0);
        let state = Mutex::new(None);
        let recover = AtomicBool::new(false);

        let attempt = || {
            let obj = AtomicBool::new(false);
            let ok = admit_world_load_with(
                &obj,
                &marked,
                &low,
                &skips,
                &state,
                || *clock.lock().unwrap(),
                || {
                    refreshes.fetch_add(1, Ordering::Relaxed);
                    low.store(!recover.load(Ordering::Relaxed), Ordering::Release);
                },
            );
            assert_eq!(obj.load(Ordering::Relaxed), ok);
            ok
        };

        // 1. At 64, refresh sets low=true -> blocked, refreshes=1, marked stays 64.
        assert!(!attempt());
        assert_eq!((refreshes.load(Ordering::Relaxed), marked.load(Ordering::Relaxed)), (1, 64));

        // 2. Within retry interval (<1s): consecutive calls do 0 refreshes and stay blocked.
        *clock.lock().unwrap() = t0 + Duration::from_millis(500);
        for _ in 0..5 {
            assert!(!attempt());
        }
        assert_eq!((refreshes.load(Ordering::Relaxed), marked.load(Ordering::Relaxed)), (1, 64));

        // 3. After >= 1s while headroom is still low: refreshes once, stays blocked, resets timer.
        *clock.lock().unwrap() = t0 + WORLD_LOAD_LOW_RETRY_INTERVAL;
        assert!(!attempt());
        assert_eq!((refreshes.load(Ordering::Relaxed), marked.load(Ordering::Relaxed)), (2, 64));

        *clock.lock().unwrap() = t0 + WORLD_LOAD_LOW_RETRY_INTERVAL + Duration::from_millis(400);
        assert!(!attempt());
        assert_eq!((refreshes.load(Ordering::Relaxed), marked.load(Ordering::Relaxed)), (2, 64));

        // 4. After another >= 1s when headroom has recovered to >= 6 GiB: refreshes once, clears low, admits -> 65.
        recover.store(true, Ordering::Relaxed);
        *clock.lock().unwrap() = t0 + WORLD_LOAD_LOW_RETRY_INTERVAL * 2;
        assert!(attempt());
        assert_eq!((refreshes.load(Ordering::Relaxed), marked.load(Ordering::Relaxed)), (3, 65));
        assert!(!low.load(Ordering::Relaxed));
        assert_eq!(skips.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn world_load_admits_deterministic_concurrent_boundaries() {
        let t0 = Instant::now();

        // Case 1: Two threads concurrently race at marked=255 -> strictly 1 admits, marked==256, skips==1, 0 refreshes.
        for _ in 0..32 {
            let marked = Arc::new(AtomicU64::new(WORLD_LOAD_MAX - 1));
            let low = Arc::new(AtomicBool::new(false));
            let skips = Arc::new(AtomicU64::new(0));
            let refreshes = Arc::new(AtomicU64::new(0));
            let state = Arc::new(Mutex::new(None));
            let admitted = Arc::new(AtomicU64::new(0));
            let barrier = Arc::new(std::sync::Barrier::new(2));
            std::thread::scope(|scope| {
                for _ in 0..2 {
                    let marked = Arc::clone(&marked);
                    let low = Arc::clone(&low);
                    let skips = Arc::clone(&skips);
                    let refreshes = Arc::clone(&refreshes);
                    let state = Arc::clone(&state);
                    let admitted = Arc::clone(&admitted);
                    let barrier = Arc::clone(&barrier);
                    scope.spawn(move || {
                        let obj = AtomicBool::new(false);
                        barrier.wait();
                        if admit_world_load_with(&obj, &marked, &low, &skips, &state, || t0, || {
                            refreshes.fetch_add(1, Ordering::Relaxed);
                        }) {
                            admitted.fetch_add(1, Ordering::Relaxed);
                        }
                    });
                }
            });
            assert_eq!(admitted.load(Ordering::Relaxed), 1);
            assert_eq!(marked.load(Ordering::Relaxed), WORLD_LOAD_MAX);
            assert_eq!(skips.load(Ordering::Relaxed), 1);
            assert_eq!(refreshes.load(Ordering::Relaxed), 0);
        }

        // Case 2: Four threads race across 63 -> 64 boundary -> exactly 1 refresh at 64, marked==67.
        {
            let marked = Arc::new(AtomicU64::new(63));
            let low = Arc::new(AtomicBool::new(false));
            let skips = Arc::new(AtomicU64::new(0));
            let refreshes = Arc::new(AtomicU64::new(0));
            let state = Arc::new(Mutex::new(None));
            let barrier = Arc::new(std::sync::Barrier::new(4));
            std::thread::scope(|scope| {
                for _ in 0..4 {
                    let marked = Arc::clone(&marked);
                    let low = Arc::clone(&low);
                    let skips = Arc::clone(&skips);
                    let refreshes = Arc::clone(&refreshes);
                    let state = Arc::clone(&state);
                    let barrier = Arc::clone(&barrier);
                    scope.spawn(move || {
                        let obj = AtomicBool::new(false);
                        barrier.wait();
                        assert!(admit_world_load_with(&obj, &marked, &low, &skips, &state, || t0, || {
                            assert_eq!(marked.load(Ordering::Acquire), 64);
                            refreshes.fetch_add(1, Ordering::Relaxed);
                        }));
                    });
                }
            });
            assert_eq!(marked.load(Ordering::Relaxed), 67);
            assert_eq!(refreshes.load(Ordering::Relaxed), 1);
            assert_eq!(skips.load(Ordering::Relaxed), 0);
        }

        // Case 3: Eight threads race from 192 with 128 objects total -> exactly 1 refresh at 192, never at >=256.
        {
            let marked = Arc::new(AtomicU64::new(192));
            let low = Arc::new(AtomicBool::new(false));
            let skips = Arc::new(AtomicU64::new(0));
            let refreshes = Arc::new(AtomicU64::new(0));
            let state = Arc::new(Mutex::new(None));
            let barrier = Arc::new(std::sync::Barrier::new(8));
            std::thread::scope(|scope| {
                for _ in 0..8 {
                    let marked = Arc::clone(&marked);
                    let low = Arc::clone(&low);
                    let skips = Arc::clone(&skips);
                    let refreshes = Arc::clone(&refreshes);
                    let state = Arc::clone(&state);
                    let barrier = Arc::clone(&barrier);
                    scope.spawn(move || {
                        barrier.wait();
                        for _ in 0..16 {
                            let obj = AtomicBool::new(false);
                            admit_world_load_with(&obj, &marked, &low, &skips, &state, || t0, || {
                                assert!(marked.load(Ordering::Acquire) < WORLD_LOAD_MAX);
                                refreshes.fetch_add(1, Ordering::Relaxed);
                            });
                        }
                    });
                }
            });
            assert_eq!(marked.load(Ordering::Relaxed), WORLD_LOAD_MAX);
            assert_eq!(refreshes.load(Ordering::Relaxed), 1);
            assert_eq!(skips.load(Ordering::Relaxed), 64);
        }

        // Case 4: Shared Pending (`p.world` shared across 8 threads) -> all 8 return true, marked increments once.
        {
            let marked = Arc::new(AtomicU64::new(10));
            let low = Arc::new(AtomicBool::new(false));
            let skips = Arc::new(AtomicU64::new(0));
            let refreshes = Arc::new(AtomicU64::new(0));
            let state = Arc::new(Mutex::new(None));
            let shared_world = Arc::new(AtomicBool::new(false));
            let barrier = Arc::new(std::sync::Barrier::new(8));
            std::thread::scope(|scope| {
                for _ in 0..8 {
                    let marked = Arc::clone(&marked);
                    let low = Arc::clone(&low);
                    let skips = Arc::clone(&skips);
                    let refreshes = Arc::clone(&refreshes);
                    let state = Arc::clone(&state);
                    let shared_world = Arc::clone(&shared_world);
                    let barrier = Arc::clone(&barrier);
                    scope.spawn(move || {
                        barrier.wait();
                        assert!(admit_world_load_with(&shared_world, &marked, &low, &skips, &state, || t0, || {
                            refreshes.fetch_add(1, Ordering::Relaxed);
                        }));
                    });
                }
            });
            assert!(shared_world.load(Ordering::Relaxed));
            assert_eq!(marked.load(Ordering::Relaxed), 11);
            assert_eq!(refreshes.load(Ordering::Relaxed), 0);
            assert_eq!(skips.load(Ordering::Relaxed), 0);
        }
    }

    #[test]
    fn world_load_admits_concurrent_cap_and_no_post_cap_refresh() {
        let marked = Arc::new(AtomicU64::new(0));
        let low = Arc::new(AtomicBool::new(false));
        let skips = Arc::new(AtomicU64::new(0));
        let refreshes = Arc::new(AtomicU64::new(0));
        let admitted = Arc::new(AtomicU64::new(0));
        let post_cap_refresh = Arc::new(AtomicBool::new(false));
        let state = Arc::new(Mutex::new(None));
        let t0 = Instant::now();

        std::thread::scope(|scope| {
            for _ in 0..8 {
                let marked = Arc::clone(&marked);
                let low = Arc::clone(&low);
                let skips = Arc::clone(&skips);
                let refreshes = Arc::clone(&refreshes);
                let admitted = Arc::clone(&admitted);
                let post_cap_refresh = Arc::clone(&post_cap_refresh);
                let state = Arc::clone(&state);
                scope.spawn(move || {
                    for _ in 0..256 {
                        let obj = AtomicBool::new(false);
                        if admit_world_load_with(&obj, &marked, &low, &skips, &state, || t0, || {
                            refreshes.fetch_add(1, Ordering::Relaxed);
                            if marked.load(Ordering::Acquire) >= WORLD_LOAD_MAX {
                                post_cap_refresh.store(true, Ordering::Relaxed);
                            }
                        }) {
                            assert!(obj.load(Ordering::Relaxed));
                            admitted.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                });
            }
        });

        assert_eq!(admitted.load(Ordering::Relaxed), WORLD_LOAD_MAX);
        assert_eq!(marked.load(Ordering::Relaxed), WORLD_LOAD_MAX);
        assert_eq!(refreshes.load(Ordering::Relaxed), 4);
        assert_eq!(skips.load(Ordering::Relaxed), 8 * 256 - WORLD_LOAD_MAX);
        assert!(!post_cap_refresh.load(Ordering::Relaxed));
    }

    #[test]
    fn a_warmed_pipeline_is_queued_again_only_for_the_world_load() {
        assert!(!queue_skips_warmed(false, false));
        assert!(!queue_skips_warmed(false, true));
        assert!(queue_skips_warmed(true, false));
        assert!(!queue_skips_warmed(true, true));
    }

    #[test]
    fn safe_entry_keeps_idle_menus_bounded_by_phases_and_memory() {
        let late = WORLD_LOAD_WINDOW_MS + 40_000;
        assert!(!entry_window(false, true, false, false, false, 1, late));
        assert!(entry_window(true, true, false, false, false, 1, late));
        assert!(entry_window(true, true, true, true, false, 0, late));
        assert!(!entry_window(true, false, false, false, false, 1, late));
        assert!(!entry_window(true, true, false, false, false, 0, late));
        assert!(!entry_window(true, true, true, false, false, 1, late));
        assert!(!entry_window(true, true, false, false, true, 1, late));
        assert!(!entry_window(true, true, true, true, true, 1, late));
        assert!(!world_load_may_mark(WORLD_LOAD_MAX, WORLD_LOAD_MAX, false));
        assert!(!world_load_may_mark(0, WORLD_LOAD_MAX, true));
    }

    #[test]
    fn safe_entry_requires_sustained_driver_cost_and_slow_calls() {
        let s = Duration::from_secs;
        assert!(!isolate_cold_hold(s(15), s(140), 60));
        assert!(!isolate_cold_hold(s(940), s(119), 40));
        assert!(!isolate_cold_hold(s(940), s(500), 31));
        assert!(isolate_cold_hold(s(90), s(120), 32));
        assert!(isolate_cold_hold(s(940), s(7000), 3000));
    }

    #[test]
    fn world_load_window_needs_the_detour_and_closes() {
        let ended = 10_000;
        // Open: detour placed, hold over, phases not built, within the window.
        assert!(in_world_load(true, false, false, false, ended, ended + 5_000));
        // No detour (no hook for this build, or not placed): never opens.
        assert!(!in_world_load(false, false, false, false, ended, ended + 5_000));
        assert!(!in_world_load(false, true, true, false, ended, ended + 5_000));
        // Still at the menu's hold, or the hold never ended (not in phases_create).
        assert!(!in_world_load(true, true, false, false, ended, ended + 5_000));
        assert!(!in_world_load(true, false, false, false, 0, 5_000));
        // The render phases are built: closed.
        assert!(!in_world_load(true, false, false, true, ended, ended + 5_000));
        assert!(!in_world_load(true, true, true, true, ended, ended + 5_000));
        // Past the time limit on the menu: closed.
        assert!(in_world_load(true, false, false, false, ended, ended + WORLD_LOAD_WINDOW_MS - 1));
        assert!(!in_world_load(true, false, false, false, ended, ended + WORLD_LOAD_WINDOW_MS));
        // Inside `frame_render_phases_create` (#323): open even during hold or after timeout.
        assert!(in_world_load(true, true, true, false, 0, ended));
        assert!(in_world_load(true, false, true, false, ended, ended + WORLD_LOAD_WINDOW_MS));
    }

    #[test]
    fn keep_world_load_is_on_unless_off_word() {
        assert!(parse_keep_world_load(None));
        assert!(parse_keep_world_load(Some(true)));
        assert!(!parse_keep_world_load(Some(false)));
        let read = |v: Option<&str>| {
            parse_keep_world_load(cinder_core::switch::asked_in(
                "CINDER_KEEP_WORLD_LOAD",
                v.map(std::ffi::OsStr::new),
            ))
        };
        assert!(read(None));
        assert!(read(Some("")));
        assert!(read(Some("1")));
        for off in ["0", "off", "false", "no"] {
            assert!(!read(Some(off)), "{off}");
        }
    }

    #[test]
    fn compile_room_preserves_one_lane_and_does_not_block_promoted_draws() {
        const GIB: u64 = 1 << 30;
        const EACH: u64 = 600 << 20;
        assert_eq!(compile_room(None), usize::MAX);
        assert_eq!(compile_room(Some((0, 0))), 1);
        assert_eq!(compile_room(Some((3 * GIB + 3 * EACH, 16 * GIB))), 3);
        assert_eq!(compile_room(Some((16 * GIB, GIB + 3 * EACH - 1))), 2);
        assert!(compile_room(Some((20 * GIB, 12 * GIB))) >= 8);
        let mut q = Queue::new();
        q.memory_cap = compile_room(Some((4 * GIB, GIB)));
        let p = pending("pixel", "urgent");
        q.push(&p, QUEUED);
        assert!(q.pop_allowed(1, 1 < q.memory_cap).is_none());
        q.push(&p, REQUESTED);
        assert!(Arc::ptr_eq(&q.pop_allowed(1, 1 < q.memory_cap).unwrap(), &p));
        q.push(&pending("pixel", "warm"), QUEUED);
        assert!(q.pop_allowed(0, 0 < q.memory_cap).is_some());
    }

    #[test]
    fn deferred_pressure_keeps_tickets_and_allows_real_draws() {
        let mut q = Queue::new();
        let p = pending("pixel", "deferred");
        assert_eq!(q.push(&p, QUEUED), Some(true));
        q.low_samples = deferred_pressure(0, Some((16 << 30, 1 << 30)));
        assert_eq!(q.low_samples, 1);
        q.low_samples = deferred_pressure(q.low_samples, Some((1 << 30, 16 << 30)));
        assert_eq!(q.low_samples, 2);
        for _ in 0..3 {
            assert!(q.pop_allowed(0, q.low_samples < 2).is_none());
            assert_eq!(q.push(&p, QUEUED), None);
            assert_eq!(q.queued.len(), 1);
        }
        assert_eq!(q.push(&p, REQUESTED), Some(false));
        assert!(Arc::ptr_eq(&q.pop_allowed(0, false).unwrap(), &p));
        assert!(q.pop_allowed(0, true).is_none());
        assert_eq!(deferred_pressure(2, Some((1600 << 20, 8 << 30))), 2);
        assert_eq!(deferred_pressure(2, Some((1792 << 20, 8 << 30))), 0);
        assert_eq!(deferred_pressure(2, None), 0);
    }

    #[test]
    fn request_worker_does_not_take_background_jobs() {
        let mut q = Queue::new();
        let p = pending("pixel", "cap");
        assert_eq!(q.push(&p, QUEUED), Some(true));
        assert!(q.pop_allowed(2, false).is_none());
        assert_eq!(q.push(&p, REQUESTED), Some(false));
        assert!(Arc::ptr_eq(&q.pop_allowed(2, false).unwrap(), &p));
    }

    #[test]
    fn play_wait_for_a_busy_maker_pauses_only_new_warm_jobs() {
        let queue = Mutex::new(Queue::new());
        let available = Condvar::new();
        let busy = pending("pixel", "busy");
        let promoted = pending("compute", "promoted");
        {
            let mut q = queue.lock().unwrap();
            q.push(&busy, QUEUED);
            assert_eq!(took(&mut q, 0), "busy");
            q.push(&pending("pixel", "warm"), QUEUED);
            q.push(&pending("compute", "cold"), QUEUED);
            q.push(&promoted, QUEUED);
        }
        // The first ask arrives after the worker has already started.
        let (here, full) = claim_in(&queue, &available, &busy, true, true);
        assert!(!here);
        {
            let mut q = queue.lock().unwrap();
            assert!(q.pop(1).is_none());
            assert_eq!(q.push(&promoted, REQUESTED), Some(false));
        }
        let (here, timed) = claim_in(&queue, &available, &promoted, false, true);
        assert!(!here);
        assert_eq!(took(&mut queue.lock().unwrap(), 1), "promoted");
        drop(full);
        assert!(queue.lock().unwrap().pop(0).is_none());
        drop(timed);
        assert_eq!(drained(&mut queue.lock().unwrap()), ["cold", "warm"]);
    }

    #[test]
    fn play_wait_ignores_loading_and_already_published_results() {
        let queue = Mutex::new(Queue::new());
        let available = Condvar::new();
        let p = pending("pixel", "loading");
        queue.lock().unwrap().push(&p, REQUESTED);
        let (here, loading) = claim_in(&queue, &available, &p, true, false);
        assert!(here && loading.is_none());
        assert!(p.made.set(None).is_ok());
        let (here, published) = claim_in(&queue, &available, &p, true, true);
        assert!(!here && published.is_none());
        assert_eq!(queue.lock().unwrap().play_waits, 0);
    }

    #[test]
    fn play_wait_releases_a_sleeping_worker_without_another_enqueue() {
        let queue = Mutex::new(Queue::new());
        let available = Condvar::new();
        let p = pending("pixel", "inline");
        queue.lock().unwrap().push(&p, REQUESTED);
        queue.lock().unwrap().push(&pending("pixel", "warm"), QUEUED);
        let (here, wait) = claim_in(&queue, &available, &p, true, true);
        assert!(here);
        std::thread::scope(|scope| {
            // The lock orders the final release after the worker goes to sleep.
            let mut q = queue.lock().unwrap();
            assert!(q.pop(0).is_none());
            scope.spawn(move || drop(wait));
            while q.play_waits != 0 {
                let (next, timeout) = available.wait_timeout(q, Duration::from_secs(5)).unwrap();
                assert!(!timeout.timed_out(), "lost the final play wait wake");
                q = next;
            }
            assert_eq!(took(&mut q, 0), "warm");
            assert!(q.pop(0).is_none());
        });
    }

    #[test]
    fn compile_worker_scaling_matches_cpu_core_count_including_6c12t() {
        // 6C/12T (e.g. Ryzen 5 5600): strictly 2 background workers in world.
        assert_eq!(in_world_worker_cap_for(12), 2);
        assert_eq!(in_world_requested_cap_for(12, 2), 3);
        // Smaller and larger CPUs.
        assert_eq!(in_world_worker_cap_for(4), 1);
        assert_eq!(in_world_worker_cap_for(6), 1);
        assert_eq!(in_world_worker_cap_for(16), 2);
        assert_eq!(in_world_worker_cap_for(24), 3);
        assert_eq!(in_world_worker_cap_for(32), 3);
        assert_eq!(in_world_requested_cap_for(4, 1), 2);
        assert_eq!(in_world_requested_cap_for(24, 3), 3);
    }

    #[test]
    fn warm_start_workers_budget_and_retire_when_cache_is_cold() {
        assert_eq!(warm_ceiling(12, None, false), Some(12));
        assert_eq!(warm_ceiling(32, None, false), Some(24));
        assert_eq!(warm_ceiling(12, Some(6), false), None);
        assert_eq!(warm_ceiling(12, None, true), None);

        let pool = WarmPool { steady: 9, started: 8, ceiling: Some(12) };
        const GIB: u64 = 1 << 30;
        // Not holding or cold cache -> no expansion.
        assert_eq!(pool.warm_target(false, 0, Some(32 * GIB)), 8);
        assert_eq!(pool.warm_target(true, WARM_UNCACHED_LIMIT + 1, Some(32 * GIB)), 8);
        // Warm cache with ample headroom (8*0.5 + 4 = 8 GiB kept) -> up to ceiling.
        assert_eq!(pool.warm_target(true, 0, Some(8 * GIB)), 8);
        assert_eq!(pool.warm_target(true, 0, Some(9 * GIB)), 10);
        assert_eq!(pool.warm_target(true, 0, Some(32 * GIB)), 12);
        // Synchronization: whichever arrives second fires once.
        let mut ws = WarmStart::new();
        assert_eq!(ws.pool_started(pool), None);
        assert_eq!(ws.manifest_loaded(), Some(pool));
        assert_eq!(ws.manifest_loaded(), None);
        assert_eq!(ws.pool_started(pool), None);
    }

    #[test]
    fn commit_headroom_saturates_at_zero() {
        let commit = SystemCommit {
            used: 60 << 30,
            limit: 64 << 30,
            ceiling: 64 << 30,
        };
        assert_eq!(commit.headroom(), 4 << 30);
        let over_limit = SystemCommit { used: 65 << 30, ..commit };
        assert_eq!(over_limit.headroom(), 0);
    }

    #[test]
    fn headroom_counts_what_the_page_file_can_still_grow() {
        const GIB: u64 = 1 << 30;
        // #2446: 32 GB RAM, page file 8 GB now of 24 GB at most, 37.4 of 40.1 GB committed.
        let pf = PageFile {
            size: 8 * GIB,
            most: 24 * GIB,
            volume_free: 500 * GIB,
        };
        let growable = growth_of(&[(pf, 'C')]);
        assert_eq!(growable, 16 * GIB);
        let commit = SystemCommit {
            used: 37_387 << 20,
            limit: 40_084 << 20,
            ceiling: (40_084 << 20) + growable,
        };
        assert!(commit.headroom() > 18 * GIB);
        assert!(!drawn_commit_headroom_low(commit.headroom()));
        assert_eq!(commit.growable(), 16 * GIB);

        // A fixed page file (maximum = size) adds nothing; a full volume caps the growth.
        assert_eq!(
            growth_of(&[(
                PageFile {
                    most: 8 * GIB,
                    ..pf
                },
                'C'
            )]),
            0
        );
        assert_eq!(
            growth_of(&[(
                PageFile {
                    volume_free: 3 * GIB,
                    ..pf
                },
                'C'
            )]),
            3 * GIB
        );
        // Two files on one volume share its free space; another volume adds its own.
        let d = PageFile {
            size: GIB,
            most: 5 * GIB,
            volume_free: 2 * GIB,
        };
        assert_eq!(
            growth_of(&[
                (
                    PageFile {
                        volume_free: 10 * GIB,
                        ..pf
                    },
                    'C'
                ),
                (d, 'C')
            ]),
            10 * GIB
        );
        assert_eq!(growth_of(&[(pf, 'C'), (d, 'D')]), 18 * GIB);
        // Nothing read: nothing added.
        assert_eq!(growth_of(&[]), 0);
    }

    #[test]
    fn page_file_names_give_their_drive() {
        assert_eq!(page_file_volume("\\??\\C:\\pagefile.sys"), Some('C'));
        assert_eq!(page_file_volume("d:\\pagefile.sys"), Some('D'));
        assert_eq!(
            page_file_volume("\\Device\\HarddiskVolume3\\pagefile.sys"),
            None
        );
        assert_eq!(page_file_volume(""), None);
    }

    #[test]
    fn a_page_file_grown_after_the_reading_is_not_counted_twice() {
        const GIB: u64 = 1 << 30;
        // Read: limit 40 GiB, the page file can grow 16 GiB more.
        let ceiling = 40 * GIB + 16 * GIB;
        // Windows then grows the file by 4 GiB: a fresh limit of 44 GiB,
        // 50 GiB in use. The kept ceiling still holds: 6 GiB left, not 10.
        let grown = SystemCommit {
            used: 50 * GIB,
            limit: 44 * GIB,
            ceiling,
        };
        assert_eq!(grown.headroom(), 6 * GIB);
        assert_eq!(grown.growable(), 12 * GIB);
        // A limit past the kept ceiling (a page file made larger since)
        // counts as it is.
        let raised = SystemCommit {
            used: 50 * GIB,
            limit: 60 * GIB,
            ceiling,
        };
        assert_eq!(raised.headroom(), 10 * GIB);
        assert_eq!(raised.growable(), 0);
    }

    #[test]
    fn the_page_file_list_is_walked_only_over_whole_entries() {
        // Entries of 48 bytes; `next` gives each entry's offset to the next.
        let chain = |nexts: &'static [(usize, u32)]| {
            move |at: usize| nexts.iter().find(|n| n.0 == at).map_or(0, |n| n.1)
        };
        // Nothing written.
        assert_eq!(entry_offsets(0, 48, chain(&[])), Vec::<usize>::new());
        // Less than one entry.
        assert_eq!(entry_offsets(40, 48, chain(&[])), Vec::<usize>::new());
        // One entry, the last.
        assert_eq!(entry_offsets(48, 48, chain(&[(0, 0)])), vec![0]);
        // Three chained.
        assert_eq!(entry_offsets(160, 48, chain(&[(0, 56), (56, 56), (112, 0)])), vec![0, 56, 112]);
        // The second entry is cut off by the end of what was written.
        assert_eq!(entry_offsets(80, 48, chain(&[(0, 56)])), vec![0]);
        // An offset that does not move past its entry (a loop, an overlap).
        assert_eq!(entry_offsets(200, 48, chain(&[(0, 8)])), vec![0]);
        // An offset far past the end.
        assert_eq!(entry_offsets(100, 48, chain(&[(0, u32::MAX)])), vec![0]);
    }

    #[test]
    fn the_page_file_query_reads_on_this_machine() {
        // Whatever the setup, the query answers without fault; a system with
        // a page file below its maximum reports some growth.
        let _ = page_file_growth();
    }

    #[test]
    fn only_disk_warmed_unasked_pipelines_become_eligible_for_recreation() {
        let base = Arc::new(Pending::new(Vec::new(), None));
        let quad = Pending::quad_of(&base);
        for pipeline in [&*base, &quad] {
            pipeline.queue_state.store(MAKING, Ordering::Relaxed);
            assert!(!pipeline.release_if_unasked(true));
            assert!(!pipeline.warmed.load(Ordering::Relaxed));
            assert_eq!(pipeline.queue_state.load(Ordering::Relaxed), MAKING);

            pipeline.asked.store(0, Ordering::Relaxed);
            assert!(!pipeline.release_if_unasked(false));
            assert_eq!(pipeline.queue_state.load(Ordering::Relaxed), MAKING);

            pipeline.asked.store(u64::MAX, Ordering::Relaxed);
            assert!(pipeline.release_if_unasked(false));
            assert!(pipeline.warmed.load(Ordering::Relaxed));
            assert_eq!(pipeline.queue_state.load(Ordering::Relaxed), NOT_QUEUED);
        }
    }

    #[test]
    fn preload_runs_only_when_asked_for() {
        assert!(!preload_asked(None));
        // `set CINDER_PRELOAD=0 && cinder ...` in cmd keeps the space before `&&`.
        for off in ["0", "0 ", " 0", "", " ", "off", "OFF", "false", "no"] {
            assert!(!preload_asked(Some(off)), "{off:?}");
        }
        for on in ["1", " 1 ", "on", "True", "yes"] {
            assert!(preload_asked(Some(on)), "{on:?}");
        }
    }

    #[test]
    fn flush_limit_reads_a_padded_number() {
        assert_eq!(flush_limit_s(None), PRELOAD_FLUSH_S);
        assert_eq!(flush_limit_s(Some("30")), 30);
        assert_eq!(flush_limit_s(Some("30 ")), 30);
        assert_eq!(flush_limit_s(Some("soon")), PRELOAD_FLUSH_S);
    }

    #[test]
    fn parse_wait_budget_handles_opt_in_values() {
        assert_eq!(parse_wait_budget(None), None);
        assert_eq!(parse_wait_budget(Some("")), None);
        assert_eq!(parse_wait_budget(Some("0")), None);
        assert_eq!(parse_wait_budget(Some(" 0 ")), None);
        assert_eq!(parse_wait_budget(Some("-5")), None);
        assert_eq!(parse_wait_budget(Some("invalid")), None);
        assert_eq!(parse_wait_budget(Some("8")), Some(Duration::from_millis(8)));
        assert_eq!(parse_wait_budget(Some(" 12 ")), Some(Duration::from_millis(12)));
    }

    #[test]
    fn parse_quad_prewarm_is_on_only_for_one() {
        assert!(!parse_quad_prewarm(None));
        assert!(!parse_quad_prewarm(Some("")));
        assert!(!parse_quad_prewarm(Some("0")));
        assert!(!parse_quad_prewarm(Some("true")));
        assert!(!parse_quad_prewarm(Some("11")));
        assert!(parse_quad_prewarm(Some("1")));
        assert!(parse_quad_prewarm(Some(" 1 ")));
    }

    #[test]
    fn default_workers_are_capped_by_memory_and_never_exceed_the_processors_share() {
        // 12 threads: 9 by the processors, 8 with 32 GiB (reported as 31).
        assert_eq!(default_workers_for(12, Some(31)), 9);
        assert_eq!(default_workers_for(12, Some(32)), 9);
        assert_eq!(default_workers_for(24, Some(31)), 12);
        assert_eq!(default_workers_for(12, Some(15)), 4);
        assert_eq!(default_workers_for(12, Some(23)), 6);
        assert_eq!(default_workers_for(12, Some(63)), 9);
        assert_eq!(default_workers_for(12, None), 8);
        // A large PC keeps what it had without the cap.
        assert_eq!(default_workers_for(32, Some(63)), 16);
        assert_eq!(default_workers_for(32, Some(127)), 24);
        assert_eq!(default_workers_for(64, Some(255)), 24);
        // Never fewer than 2, and memory never raises the count.
        assert_eq!(default_workers_for(1, Some(7)), 2);
        assert_eq!(default_workers_for(4, Some(127)), 3);
    }

    fn pending(stage: &'static str, name: &str) -> Arc<Pending> {
        let shader = Arc::new(Shader {
            stage,
            hash: name.to_owned(),
            container: Default::default(),
            translated: OnceLock::new(),
            quad: OnceLock::new(),
            unreplaced: OnceLock::new(),
        });
        Arc::new(Pending::new(vec![shader], None))
    }

    #[test]
    fn removal_publishes_failure_and_repeated_refusals_are_safe() {
        let p = pending("compute", "removed");
        assert!(!p.refuse_when(false));
        assert!(p.made.get().is_none());
        assert!(p.refuse_when(true));
        assert!(p.refuse_when(true));
        assert!(matches!(p.made.get(), Some(None)));
    }

    fn drained(queue: &mut Queue) -> Vec<String> {
        std::iter::from_fn(|| queue.pop(0)).map(|p| p.shaders[0].hash.clone()).collect()
    }

    #[test]
    fn queue_makes_asked_first_then_compute_then_graphics() {
        let mut queue = Queue::new();
        let [v1, c1, v2, c2] =
            [pending("vertex", "v1"), pending("compute", "c1"), pending("vertex", "v2"), pending("compute", "c2")];
        for p in [&v1, &c1, &v2, &c2] {
            assert_eq!(queue.push(p, QUEUED), Some(true));
        }
        // Queued again changes nothing; asked for, it goes ahead of all.
        assert_eq!(queue.push(&v1, QUEUED), None);
        assert_eq!(queue.push(&v2, REQUESTED), Some(false));
        assert_eq!(drained(&mut queue), ["v2", "c1", "c2", "v1"]);
        assert_eq!(v1.queue_state.load(Ordering::Relaxed), MAKING);
    }

    fn shader(stage: &'static str, name: &str) -> Arc<Shader> {
        Arc::new(Shader {
            stage,
            hash: name.to_owned(),
            container: Default::default(),
            translated: OnceLock::new(),
            quad: OnceLock::new(),
            unreplaced: OnceLock::new(),
        })
    }

    /// What worker `worker` pops, by its shaders' names.
    fn took(queue: &mut Queue, worker: usize) -> String {
        let p = queue.pop(worker).expect("a pipeline queued");
        p.shaders.iter().map(|s| s.hash.as_str()).collect::<Vec<_>>().join("+")
    }

    #[test]
    fn graphics_lane_passes_over_a_shader_another_worker_compiles_first() {
        let [m1, m2, m3, m4] = ["m1", "m2", "m3", "m4"].map(|n| shader("mesh", n));
        let [pa, pb, pc, pd, pe, pf, pg] = ["pa", "pb", "pc", "pd", "pe", "pf", "pg"].map(|n| shader("pixel", n));
        let of = |m: &Arc<Shader>, p: &Arc<Shader>| Arc::new(Pending::new(vec![m.clone(), p.clone()], None));
        let mut queue = Queue::new();
        let [a1, a2, b1, c1] = [of(&m1, &pa), of(&m1, &pb), of(&m2, &pc), of(&m3, &pd)];
        for p in [&a1, &a2, &b1, &c1] {
            queue.push(p, QUEUED);
        }
        assert_eq!(took(&mut queue, 0), "m1+pa");
        // m1 is being compiled by worker 0: a2 waits, not compiled twice.
        assert_eq!(took(&mut queue, 1), "m2+pc");
        // One asked for by a draw goes first all the same.
        let asked = of(&m1, &pe);
        queue.push(&asked, REQUESTED);
        assert_eq!(took(&mut queue, 2), "m1+pe");
        // Worker 0 made a1: m1 is compiled, a2 is next again, in order.
        assert_eq!(took(&mut queue, 0), "m1+pb");
        assert_eq!(took(&mut queue, 1), "m3+pd");
        // With none to pass to, the front one is made anyway.
        let [e1, e2] = [of(&m4, &pf), of(&m4, &pg)];
        queue.push(&e1, QUEUED);
        queue.push(&e2, QUEUED);
        assert_eq!(took(&mut queue, 0), "m4+pf");
        assert_eq!(took(&mut queue, 1), "m4+pg");
        assert!(queue.pop(2).is_none());
        // A quad mask variant shares its base's mesh program, not its pixel one.
        let quad = Pending::quad_of(&a1);
        let [base, variant] = [a1.stage_keys().collect::<Vec<_>>(), quad.stage_keys().collect::<Vec<_>>()];
        assert_eq!(base[0], variant[0]);
        assert_ne!(base[1], variant[1]);
    }

    #[test]
    fn queue_passes_over_one_a_title_thread_claimed() {
        let mut queue = Queue::new();
        let [a, b] = [pending("compute", "a"), pending("compute", "b")];
        queue.push(&a, QUEUED);
        queue.push(&b, QUEUED);
        a.queue_state.store(MAKING, Ordering::Relaxed);
        assert_eq!(drained(&mut queue), ["b"]);
    }

    #[test]
    fn hold_priority_switch_parses() {
        assert!(parse_raise_in_hold(Some("normal")));
        assert!(parse_raise_in_hold(Some(" 1 ")));
        assert!(!parse_raise_in_hold(Some("Below")));
        assert!(!parse_raise_in_hold(Some(" 0 ")));
        // The default is below normal on every host: `normal` is opt-in only.
        // Literals, not `RAISE_IN_HOLD_DEFAULT`, so flipping the default fails.
        assert!(!parse_raise_in_hold(None));
        assert!(!parse_raise_in_hold(Some("")));
        assert!(!parse_raise_in_hold(Some("other")));
        assert!(!raised_now(true, parse_raise_in_hold(None)));
    }

    #[test]
    fn the_hold_has_a_worker_for_each_processor_within_the_memory_and_the_extra_leave_after() {
        assert_eq!(hold_workers_for(12, Some(31)), 12);
        assert_eq!(hold_workers_for(12, Some(15)), 4);
        assert_eq!(hold_workers_for(12, Some(23)), 6);
        assert_eq!(hold_workers_for(16, Some(31)), 12);
        assert_eq!(hold_workers_for(32, Some(63)), 16);
        assert_eq!(hold_workers_for(64, Some(255)), 24);
        assert_eq!(hold_workers_for(1, None), 2);
        for (logical, ram) in [(1, None), (4, Some(7)), (12, Some(31)), (32, Some(127)), (128, Some(15))] {
            assert!(hold_workers_for(logical, ram) >= default_workers_for(logical, ram), "{logical} {ram:?}");
        }
        // Workers 0..9 stay; 9..12 leave once the hold is over, not before.
        assert!(!leaves(8, 9, false));
        assert!(!leaves(9, 9, true));
        assert!(leaves(9, 9, false));
        assert!(leaves(11, 9, false));
    }

    #[test]
    fn a_preload_run_leaves_when_the_writer_has_none_queued_or_at_its_limit() {
        let s = Duration::from_secs;
        assert!(!flushed(5, s(0), s(120)));
        assert!(!flushed(5, s(119), s(120)));
        assert!(flushed(5, s(120), s(120)));
        // Not in its first second: the last blobs may not be queued yet.
        assert!(!flushed(0, Duration::from_millis(500), s(120)));
        assert!(flushed(0, s(1), s(120)));
        assert!(flushed(0, s(0), s(0)));
    }

    #[test]
    fn a_wait_is_said_only_when_long_and_in_play() {
        assert!(long_in_play(LONG_WAIT, false));
        assert!(long_in_play(Duration::from_secs(5), false));
        assert!(!long_in_play(LONG_WAIT - Duration::from_millis(1), false));
        assert!(!long_in_play(Duration::from_secs(5), true));
    }

    #[test]
    fn workers_are_raised_only_while_the_title_is_held_and_only_if_asked() {
        assert!(raised_now(true, true));
        assert!(!raised_now(false, true));
        assert!(!raised_now(true, false));
        assert!(!raised_now(false, false));
    }

    #[test]
    fn guarded_pipeline_completions_sample_even_with_interleaved_demand_and_honor_a_pause() {
        let builds = AtomicU64::new(0);
        let low = AtomicBool::new(false);
        // Guarded builds take the odd slots, ordinary draws all even slots.
        // The last guarded completion samples low headroom before retaining its PSO.
        for i in 1..=DRAWN_COMMIT_CHECK_STRIDE {
            let keep = retain_built_graphics(true, &builds, &low, || low.store(true, Ordering::Relaxed));
            assert_eq!(keep, i < DRAWN_COMMIT_CHECK_STRIDE);
            assert!(!retain_built_graphics(false, &builds, &low, || panic!("ordinary draw sampled")));
        }
        assert_eq!(builds.load(Ordering::Relaxed), DRAWN_COMMIT_CHECK_STRIDE);

        // A second speculative build already in flight sees the pause at completion.
        let keep = retain_built_graphics(true, &builds, &low, || panic!("already paused"));
        let unasked = pending("pixel", "background");
        assert!(unasked.release_if_unasked(keep));
        let demanded = pending("pixel", "a draw asked during the build");
        demanded.asked.store(1, Ordering::Relaxed);
        assert!(!demanded.release_if_unasked(keep));
    }

    #[test]
    fn drawn_pipeline_residency_defaults_on_with_opt_out_and_commit_guard() {
        assert!(parse_keep_drawn_pipelines(None));
        assert!(parse_keep_drawn_pipelines(Some("")));
        assert!(parse_keep_drawn_pipelines(Some("1")));
        assert!(parse_keep_drawn_pipelines(Some("on")));
        assert!(!parse_keep_drawn_pipelines(Some("0")));
        assert!(!parse_keep_drawn_pipelines(Some("off")));
        assert!(!parse_keep_drawn_pipelines(Some("FALSE")));
        assert!(!parse_keep_drawn_pipelines(Some(" no ")));

        assert!(drawn_commit_headroom_low(DRAWN_LOW_COMMIT_HEADROOM_BYTES - 1));
        assert!(!drawn_commit_headroom_low(DRAWN_LOW_COMMIT_HEADROOM_BYTES));
        assert!(!drawn_commit_headroom_low(16 << 30));
    }

    #[test]
    fn the_commit_pause_ends_once_headroom_is_back_above_the_band() {
        const GIB: u64 = 1 << 30;
        // Running: pauses below 4 GiB only.
        assert!(!drawn_commit_paused(false, 5 * GIB));
        assert!(!drawn_commit_paused(false, 4 * GIB));
        assert!(drawn_commit_paused(false, 4 * GIB - 1));
        // Paused: stays paused inside the band, resumes from 6 GiB.
        assert!(drawn_commit_paused(true, 2 * GIB));
        assert!(drawn_commit_paused(true, 5 * GIB));
        assert!(drawn_commit_paused(true, 6 * GIB - 1));
        assert!(!drawn_commit_paused(true, 6 * GIB));
        assert!(!drawn_commit_paused(true, 16 * GIB));

        // #2446's run: one sample at 2.6 GiB, then the page file grows.
        let mut paused = false;
        let mut seen = Vec::new();
        for headroom_mib in [9000u64, 2696, 3500, 5000, 7000, 7500, 4500, 3000] {
            paused = drawn_commit_paused(paused, headroom_mib << 20);
            seen.push(paused);
        }
        assert_eq!(seen, [false, true, true, true, false, false, false, true]);
    }

    #[test]
    fn amdxc_guard_only_extends_the_low_page_boundary_for_the_exact_write() {
        use windows_sys::Win32::Foundation::EXCEPTION_ACCESS_VIOLATION;
        use windows_sys::Win32::System::Diagnostics::Debug::EXCEPTION_RECORD;
        let mut av = EXCEPTION_RECORD {
            ExceptionCode: EXCEPTION_ACCESS_VIOLATION,
            NumberParameters: 2,
            ..Default::default()
        };
        let base = 0x7ff0_0000_0000;
        let end = base + 0x200_0000;
        let hit = |access, address| {
            let mut record = av;
            record.ExceptionInformation[..2].copy_from_slice(&[access, address]);
            guarded_fault(&record, base, base..end, 0, true, true)
        };
        for access in [0, 1] {
            assert!(hit(access, 0));
            assert!(hit(access, 0xffff));
            assert!(!hit(access, 0x10000));
        }
        for access in [0, 2, 8, usize::MAX] {
            assert!(!hit(access, 0x2000_000c));
        }
        for address in [0x2000_0008, 0x2000_000d, 0x2000_0010, 0x1_2000_000c, usize::MAX] {
            assert!(!hit(1, address));
        }
        av.ExceptionInformation[..2].copy_from_slice(&[1, 0x2000_000c]);
        for rva in [0x12ec216, 0xd5aab0, 0xe8d9e5, 0, end - base - 1] {
            assert!(guarded_fault(&av, base + rva, base..end, MAX_SLOTS - 1, true, true));
        }
        for rip in [0, base - 1, end, end + 1] {
            assert!(!guarded_fault(&av, rip, base..end, 0, true, true));
        }
        for slot in [MAX_SLOTS, usize::MAX] {
            assert!(!guarded_fault(&av, base, base..end, slot, true, true));
        }
        assert!(!guarded_fault(&av, base, base..end, 0, false, true));
        assert!(!guarded_fault(&av, base, base..end, 0, true, false));
        for n in [0, 1] {
            av.NumberParameters = n;
            assert!(!guarded_fault(&av, base, base..end, 0, true, true));
        }
        av.NumberParameters = 2;
        av.ExceptionCode = 0;
        assert!(!guarded_fault(&av, base, base..end, 0, true, true));
    }

    #[test]
    fn guard_replacements_are_bounded_by_crashes_and_slots() {
        assert!(can_replace(5, MAX_SLOTS - 1));
        assert!(can_replace(8, MAX_SLOTS - 1));
        assert!(!can_replace(9, 0));
        assert!(!can_replace(1, MAX_SLOTS));
        assert_eq!(STUCK_AFTER_CRASH, Duration::from_secs(120));
    }

    #[test]
    fn parked_worker_retires_once_and_wakes_all_waiters() {
        // The real queue, counters and guard switch are process globals.
        const CHILD: &str = "TEST_CINDER_PARKED_WORKER";
        if std::env::var_os(CHILD).is_none() {
            let root = std::env::temp_dir().join(format!("cinder-parked-{}", std::process::id()));
            std::fs::create_dir(&root).unwrap();
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["parked_worker_retires_once_and_wakes_all_waiters", "--nocapture"])
                .env(CHILD, &root).env("CINDER_COMPILER_GUARD", "0")
                .env("CINDER_PRECOMPILE_GUARD", "1").output().unwrap();
            std::fs::remove_dir_all(root).unwrap();
            assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
            assert!(String::from_utf8_lossy(&result.stdout).contains("1 passed"));
            return;
        }
        guard_start();
        assert!(!guard_on());
        assert_eq!(CRASH_EVENT.load(Ordering::Acquire), 0);
        let p = pending("compute", "0123456789abcdef");
        let slot = 1;
        {
            let mut queue = QUEUE.lock().unwrap();
            queue.push(&p, QUEUED);
            assert!(Arc::ptr_eq(&queue.pop(slot).unwrap(), &p));
            assert!(!queue.compiling.is_empty());
        }
        *ACTIVE_JOBS.lock().unwrap() = vec![None, Some(ActiveJob { pipeline: p.clone(), journal: None })];
        let root = std::path::PathBuf::from(std::env::var_os(CHILD).unwrap());
        super::super::blobs::use_pipeline_cache(root.clone());
        precompile_guard::set_windows_identity(Some(super::super::blobs::WindowsIdentity {
            adapter: [1; 32], driver: 2, pix: false,
        }));
        COMPILING.set(true);
        WORKER_SLOT.set((slot, 1));
        assert!(track_journal(precompile_guard::Task::begin(&p.key).unwrap()).is_none());
        COMPILING.set(false);
        let marker = std::fs::read_dir(root).unwrap().next().unwrap().unwrap().path().join(format!("active-{}", p.key));
        assert!(marker.is_file());
        for counter in [&BUSY, &WORKERS, &WAITING, &super::super::host::COMPILING] {
            counter.store(2, Ordering::Relaxed);
        }
        FAULT_IN_CREATE[slot].store(true, Ordering::Relaxed);
        std::thread::scope(|scope| {
            let (tx, rx) = std::sync::mpsc::channel();
            for _ in 0..3 {
                let tx = tx.clone();
                let p = &p;
                scope.spawn(move || {
                    let (lock, done) = &DONE;
                    let held = lock.lock().unwrap();
                    tx.send(()).unwrap();
                    let (_held, timeout) = done.wait_timeout_while(held, Duration::from_secs(5),
                        |_| p.made.get().is_none()).unwrap();
                    assert!(!timeout.timed_out());
                    assert_eq!(unavailable(p), "pipeline_unavailable");
                });
            }
            for _ in 0..3 { rx.recv_timeout(Duration::from_secs(5)).unwrap(); }
            drop(DONE.0.lock().unwrap()); // All three waiters have released the predicate lock.
            assert!(settle_parked(slot).is_some());
            assert!(settle_parked(slot).is_none());
        });
        assert!(!marker.exists());
        assert_eq!(p.maker.load(Ordering::Acquire), 0);
        assert!(QUEUE.lock().unwrap().compiling.is_empty());
        assert!(matches!(p.made.get(), Some(None)));
        for counter in [&BUSY, &WORKERS, &WAITING, &FINISHED, &super::super::host::COMPILING] {
            assert_eq!(counter.load(Ordering::Relaxed), 1);
        }
        // A fault outside the driver call must not consume another thread's count.
        ACTIVE_JOBS.lock().unwrap()[slot] = Some(ActiveJob { pipeline: pending("compute", "other"), journal: None });
        assert!(settle_parked(slot).is_some());
        assert_eq!(super::super::host::COMPILING.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn warm_bad_scope_separates_devices_drivers_and_translation_inputs() {
        use super::super::blobs::WindowsIdentity;
        let device = WindowsIdentity { adapter: [1; 32], driver: 7, pix: false };
        let fp = scoped_fingerprint(device, "rev", &[2; 32], &[3; 32]);
        let key = "0123456789abcdef0123456789abcdef";
        let listed = format!("{}\n{}", strike_line(key, &fp, ""), format_bad_entry(key, &fp, ""));
        assert!(has_strike(&listed, key, &fp));
        assert!(parse_bad_keys(&listed, &fp).contains(key));
        for other in [
            scoped_fingerprint(WindowsIdentity { adapter: [9; 32], ..device }, "rev", &[2; 32], &[3; 32]),
            scoped_fingerprint(WindowsIdentity { driver: 8, ..device }, "rev", &[2; 32], &[3; 32]),
            scoped_fingerprint(WindowsIdentity { pix: true, ..device }, "rev", &[2; 32], &[3; 32]),
            scoped_fingerprint(device, "new", &[2; 32], &[3; 32]),
            scoped_fingerprint(device, "rev", &[4; 32], &[3; 32]),
            scoped_fingerprint(device, "rev", &[2; 32], &[4; 32]),
            String::new(),
        ] {
            assert!(!has_strike(&listed, key, &other));
            assert!(parse_bad_keys(&listed, &other).is_empty());
        }
    }

    #[test]
    fn warm_bad_list_expires_with_fingerprint_and_skips_comments() {
        let k_stale = "a".repeat(32);
        let k_warm = "b".repeat(32);
        let k_no_reason = "c".repeat(32);
        let k_tab = "d".repeat(32);
        let k_fp_first = "e".repeat(32);
        let k_legacy = "f".repeat(32);
        let k_bare = "1".repeat(32);
        let k_bad_tag = "2".repeat(32);

        let warm_line = format_bad_entry(&k_warm, "8899aabbccddeeff", "hung for 180 s");
        assert_eq!(warm_line.split(' ').next(), Some(k_warm.as_str()));
        let stale_line = format_bad_entry(&k_stale, "0011223344556677", "exit code: 0xc0000005");
        let no_reason_line = format_bad_entry(&k_no_reason, "8899aabbccddeeff", "");
        assert_eq!(no_reason_line, format!("{k_no_reason} fp=8899aabbccddeeff"));

        let text = format!(
            "\n   \n# comment\n   # indented comment\n\
             {stale_line}\n\
             {warm_line}\n\
             {no_reason_line}\n\
             \t{k_tab}\tfp=8899aabbccddeeff\tended the compiler\n\
             8899aabbccddeeff {k_fp_first} legacy fp-first\n\
             {k_legacy} legacy crash\n\
             {k_bare}\n\
             manual-skip-key reason\n\
             {k_bad_tag} fp=nothex reason\n"
        );

        assert_eq!(
            parse_bad_keys(&text, "8899aabbccddeeff"),
            HashSet::from([
                k_warm,
                k_no_reason,
                k_tab,
                k_fp_first,
                k_legacy.clone(),
                k_bare.clone(),
                "manual-skip-key".to_owned(),
                k_bad_tag.clone(),
            ])
        );
        assert_eq!(
            parse_bad_keys(&text, "0011223344556677"),
            HashSet::from([
                k_stale,
                k_legacy.clone(),
                k_bare.clone(),
                "manual-skip-key".to_owned(),
                k_bad_tag.clone(),
            ])
        );
        assert_eq!(
            parse_bad_keys(&text, "ffffffffffffffff"),
            HashSet::from([k_legacy, k_bare, "manual-skip-key".to_owned(), k_bad_tag,])
        );
    }

    #[test]
    fn warm_fingerprint_is_stable_and_versioned() {
        let a = warm_fingerprint();
        let b = warm_fingerprint();
        assert_eq!(a.len(), 16);
        assert!(is_hex(&a, 16));
        assert_eq!(a, b);
    }

    #[test]
    fn a_first_compiler_crash_is_a_strike_that_leaves_nothing_out() {
        let key = "0123456789abcdef0123456789abcdef";
        let fp = "8899aabbccddeeff";
        let strike = strike_line(key, fp, "[\"aa\", \"bb\"]");
        // A strike alone quarantines nothing, for this reader and older ones.
        assert!(parse_bad_keys(&strike, fp).is_empty());
        assert!(has_strike(&strike, key, fp));
        // Another fingerprint or key: not the same strike.
        assert!(!has_strike(&strike, key, "0011223344556677"));
        assert!(!has_strike(&strike, "ffffffffffffffffffffffffffffffff", fp));
        // The second crash's entry, with the strike before it, lists the key.
        let both = format!("{strike}\n{}\n", format_bad_entry(key, fp, "ended the compiler in two runs"));
        assert_eq!(parse_bad_keys(&both, fp), HashSet::from([key.to_owned()]));
    }

    #[test]
    fn repeat_wait_only_yields_to_nonlasting_ready_base() {
        let budget = Some(Duration::from_millis(8));
        for (lasting, ready, expected) in [
            (true, true, BudgetedWait::DefaultPath),
            (true, false, BudgetedWait::DefaultPath),
            (false, false, BudgetedWait::DefaultPath),
            (false, true, BudgetedWait::SkipQuadVariant),
        ] {
            assert_eq!(budgeted_wait(lasting, ready, true, budget, false), expected);
        }
    }

    #[test]
    fn quad_mask_variants_skip_wait_budget_while_normal_pipelines_keep_dropped_once_guard() {
        let b = Some(Duration::from_millis(8));
        // With CINDER_QUAD_VARIANT_WAIT=1, an unset budget keeps the default path.
        for lasting in [false, true] {
            for is_quad in [false, true] {
                for dropped_once in [false, true] {
                    assert_eq!(budgeted_wait(lasting, is_quad, dropped_once, None, true), BudgetedWait::DefaultPath);
                }
            }
        }
        // Lasting pipelines keep the default wait path.
        assert_eq!(budgeted_wait(true, false, false, b, true), BudgetedWait::DefaultPath);
        assert_eq!(budgeted_wait(true, true, false, b, true), BudgetedWait::DefaultPath);
        // Non-lasting quad_mask variants skip spending wait budget (base fallback).
        assert_eq!(budgeted_wait(false, true, false, b, true), BudgetedWait::SkipQuadVariant);
        assert_eq!(budgeted_wait(false, true, true, b, true), BudgetedWait::SkipQuadVariant);
        // Normal non-lasting pipelines spend budget once, then fall back to DefaultPath.
        assert_eq!(
            budgeted_wait(false, false, false, b, true),
            BudgetedWait::Wait(Duration::from_millis(8))
        );
        assert_eq!(budgeted_wait(false, false, true, b, true), BudgetedWait::DefaultPath);
    }

    #[test]
    fn quad_mask_variants_stay_resident_only_while_commit_headroom_holds() {
        assert!(keeps_quad_variant(true, false));
        // Low Windows commit headroom pauses their retention, as the drawn pipelines'.
        assert!(!keeps_quad_variant(true, true));
        assert!(!keeps_quad_variant(false, false));
        assert!(!keeps_quad_variant(false, true));
    }

    #[test]
    fn quad_mask_variants_are_not_waited_for_by_default() {
        let b = Some(Duration::from_millis(8));
        for budget in [None, b] {
            for dropped_once in [false, true] {
                assert_eq!(budgeted_wait(false, true, dropped_once, budget, false), BudgetedWait::SkipQuadVariant);
                // A lasting variant (a bake target) keeps the default wait.
                assert_eq!(budgeted_wait(true, true, dropped_once, budget, false), BudgetedWait::DefaultPath);
            }
        }
        // Other pipelines are unchanged by it.
        assert_eq!(budgeted_wait(false, false, false, None, false), BudgetedWait::DefaultPath);
        assert_eq!(budgeted_wait(true, false, false, None, false), BudgetedWait::DefaultPath);
        assert_eq!(
            budgeted_wait(false, false, false, b, false),
            BudgetedWait::Wait(Duration::from_millis(8))
        );
    }

    #[test]
    fn blocked_time_counts_the_whole_wait_past_the_frame_budget() {
        // A title thread making a pipeline itself does not stop at `left`:
        // the counter keeps the compile past the budget, which the clamped
        // value used for the give-back would drop.
        static SPENT: Mutex<(u64, Duration)> = Mutex::new((u64::MAX, Duration::ZERO));
        let before = BLOCKED_US.load(Ordering::Relaxed);
        run_with_frame_budget(&SPENT, Duration::from_millis(2), 42, |left| {
            assert!(left <= Duration::from_millis(2));
            std::thread::sleep(Duration::from_millis(20));
        });
        let added = BLOCKED_US.load(Ordering::Relaxed).saturating_sub(before);
        assert!(added >= 10_000, "only {added} us of a >=20 ms wait counted");
    }

    #[test]
    fn boost_targets_only_a_worker_making_a_pipeline_not_yet_made() {
        // No worker (queued, or a title thread makes it).
        assert_eq!(boost_target(0, false), None);
        assert_eq!(boost_target(1, false), Some(0));
        assert_eq!(boost_target(BOOSTABLE as u32, false), Some(BOOSTABLE - 1));
        // Made already: nothing to wait for.
        assert_eq!(boost_target(3, true), None);
        // Past the handles kept: left at its own priority.
        assert_eq!(boost_target(BOOSTABLE as u32 + 1, false), None);
        assert_eq!(boost_target(u32::MAX, false), None);
    }

    /// One worker's lock and mark ([`PRIORITY_LOCKS`], [`BOOSTED`]).
    fn priority_slot() -> (Mutex<()>, AtomicU8) {
        (Mutex::new(()), AtomicU8::new(BOOST_NONE))
    }

    /// Runs `f` on another thread while `lock` is held here: what it
    /// returned, or `None` if it waited for the lock (5 s).
    fn without_lock<T: Send>(lock: &Mutex<()>, f: impl FnOnce() -> T + Send) -> Option<T> {
        let held = lock.lock().unwrap();
        std::thread::scope(|s| {
            let (sent, got) = std::sync::mpsc::channel();
            s.spawn(move || {
                let _ = sent.send(f());
            });
            let got = got.recv_timeout(Duration::from_secs(5)).ok();
            drop(held);
            got
        })
    }

    #[test]
    fn boost_is_raised_once_and_only_the_worker_sets_itself_back() {
        let (lock, mark) = priority_slot();
        // Not raised, and at the priority it knows: the worker keeps it,
        // without taking its lock.
        assert_eq!(without_lock(&lock, || after_made(&lock, &mark, Some(false))), Some(Some(false)));
        let kept = without_lock(&lock, || set_own_priority(&lock, &mark, Some(false), false, |_| panic!("kept")));
        assert_eq!(kept, Some(Some(false)));
        // The first waiter raises it; later ones find it marked, and leave
        // it without taking the lock.
        let mut raises = 0;
        assert!(raise_marked(&lock, &mark, || true, || {
            raises += 1;
            true
        }));
        assert_eq!(raises, 1);
        let later = without_lock(&lock, || raise_marked(&lock, &mark, || true, || panic!("raised already")));
        assert_eq!(later, Some(false));
        // Raised: the worker does not set itself back over it...
        assert_eq!(set_own_priority(&lock, &mark, None, false, |_| panic!("raised by a waiter")), None);
        // ...until done with the pipeline: forgotten, so set again before
        // the next, and only once.
        assert_eq!(after_made(&lock, &mark, Some(false)), None);
        assert_eq!(mark.load(Ordering::SeqCst), BOOST_NONE);
        assert_eq!(after_made(&lock, &mark, Some(false)), Some(false));
        let mut set = Vec::new();
        assert_eq!(set_own_priority(&lock, &mark, None, false, |normal| set.push(normal)), Some(false));
        assert_eq!(set, [false]);
        // A raise that fails (the thread is gone) leaves it unmarked.
        assert!(!raise_marked(&lock, &mark, || true, || false));
        assert_eq!(mark.load(Ordering::SeqCst), BOOST_NONE);
    }

    /// Each place the worker's finishing can fall around a waiter's raise:
    /// the raise is made at most once (`raise` is `FnOnce`), never retried,
    /// and never left on a worker that no longer knows it is raised.
    #[test]
    fn a_raise_never_retries_or_outlasts_the_pipeline_it_was_for() {
        let id = worker_id(0);
        let still = |maker: &AtomicU32| boost_target(maker.load(Ordering::SeqCst), false) == Some(0);

        // Finished before the waiter took the lock: no raise, no mark.
        let (lock, mark) = priority_slot();
        let maker = AtomicU32::new(id);
        drop(Making::new(&maker, id));
        assert!(!raise_marked(&lock, &mark, || still(&maker), || panic!("no raise for a pipeline given up")));
        assert_eq!(mark.load(Ordering::SeqCst), BOOST_NONE);

        // Finished between the waiter's mark and its look: the worker sees
        // the mark and waits for the lock; the look sees the pipeline given
        // up, so no raise, and the mark is taken back before the worker
        // gets the lock. The worker keeps the priority it knows.
        let (lock, mark) = priority_slot();
        let maker = AtomicU32::new(id);
        let (did, after) = std::thread::scope(|s| {
            let mut worker = None;
            let did = raise_marked(
                &lock,
                &mark,
                || {
                    assert_eq!(mark.load(Ordering::SeqCst), BOOST_CHECKING, "checking before the look");
                    assert!(lock.try_lock().is_err(), "looked at under the lock");
                    drop(Making::new(&maker, id));
                    worker = Some(s.spawn(|| after_made(&lock, &mark, Some(false))));
                    still(&maker)
                },
                || panic!("no raise for a pipeline given up"),
            );
            (did, worker.unwrap().join().unwrap())
        });
        assert_eq!((did, after), (false, Some(false)));
        assert_eq!(mark.load(Ordering::SeqCst), BOOST_NONE);

        // Finished during the raise: the worker waits for the lock, then
        // clears the mark and forgets its priority, so it sets itself back
        // before its next pipeline. Raised once.
        let (lock, mark) = priority_slot();
        let maker = AtomicU32::new(id);
        let mut raises = 0;
        let (did, after) = std::thread::scope(|s| {
            let mut worker = None;
            let did = raise_marked(&lock, &mark, || still(&maker), || {
                raises += 1;
                drop(Making::new(&maker, id));
                worker = Some(s.spawn(|| after_made(&lock, &mark, Some(false))));
                true
            });
            (did, worker.unwrap().join().unwrap())
        });
        assert_eq!((did, after, raises), (true, None, 1));
        assert_eq!(mark.load(Ordering::SeqCst), BOOST_NONE);

        // The worker setting itself below normal for a pipeline while a
        // waiter raises it for that pipeline: whichever takes the lock
        // first, it ends raised and marked.
        for worker_first in [true, false] {
            let (lock, mark) = priority_slot();
            let normal = AtomicBool::new(true);
            let set = |n: bool| normal.store(n, Ordering::SeqCst);
            let raise = || {
                normal.store(true, Ordering::SeqCst);
                true
            };
            let raised = if worker_first {
                let raised = set_own_priority(&lock, &mark, None, false, set);
                assert!(raise_marked(&lock, &mark, || true, raise));
                raised
            } else {
                assert!(raise_marked(&lock, &mark, || true, raise));
                set_own_priority(&lock, &mark, None, false, set)
            };
            assert!(
                normal.load(Ordering::SeqCst) && mark.load(Ordering::SeqCst) == BOOST_RAISED,
                "worker_first={worker_first}"
            );
            // Set back after that pipeline.
            assert_eq!(after_made(&lock, &mark, raised), None);
            assert_eq!(set_own_priority(&lock, &mark, None, false, set), Some(false));
            assert!(!normal.load(Ordering::SeqCst));
        }
    }

    /// A stale waiter provisionally checking a finished pipeline must not make
    /// a concurrent live waiter (or `boost_on_pop`) skip raising the worker for
    /// its new pipeline on the lock-free fast path.
    #[test]
    fn a_stale_waiter_checking_does_not_skip_a_live_waiter() {
        let (lock, mark) = priority_slot();
        let raises = AtomicU64::new(0);
        let (in_check_tx, in_check_rx) = std::sync::mpsc::channel();
        let (live_entered_tx, live_entered_rx) = std::sync::mpsc::channel();
        let (live_done_tx, live_done_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let (stale_did, live_did) = std::thread::scope(|s| {
            let (lock, mark, raises) = (&lock, &mark, &raises);
            let stale = s.spawn(move || {
                raise_marked(
                    lock,
                    mark,
                    || {
                        in_check_tx.send(()).unwrap();
                        let _ = release_rx.recv_timeout(Duration::from_secs(5));
                        false
                    },
                    || panic!("stale waiter must not raise"),
                )
            });
            in_check_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(mark.load(Ordering::SeqCst), BOOST_CHECKING);
            let live = s.spawn(move || {
                live_entered_tx.send(()).unwrap();
                let did = raise_marked(
                    lock,
                    mark,
                    || true,
                    || {
                        raises.fetch_add(1, Ordering::SeqCst);
                        true
                    },
                );
                let _ = live_done_tx.send(did);
                did
            });
            live_entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            // While `stale` holds `lock` with `mark == BOOST_CHECKING`, `live` must wait on
            // `lock` rather than returning `false` on the lock-free fast path.
            assert_eq!(
                live_done_rx.recv_timeout(Duration::from_millis(30)),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout),
                "live waiter returned early while stale waiter held BOOST_CHECKING"
            );
            release_tx.send(()).unwrap();
            let live_did = live_done_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(live.join().unwrap(), live_did);
            (stale.join().unwrap(), live_did)
        });
        assert!(!stale_did);
        assert!(live_did, "live waiter must raise once stale waiter rolls back");
        assert_eq!(raises.load(Ordering::SeqCst), 1);
    }

    /// A worker making pipelines one after another against a waiter that
    /// raises it all the time: while it makes one, it is marked or at the
    /// priority it knows (a raise it does not know of would be kept for
    /// good); and once nothing raises it, it is back below normal.
    #[test]
    fn raises_and_set_backs_on_one_worker_never_leave_it_raised() {
        let (lock, mark) = priority_slot();
        let maker = AtomicU32::new(0);
        let normal = AtomicBool::new(false);
        let stop = AtomicBool::new(false);
        let raises = AtomicU64::new(0);
        let started = std::sync::Barrier::new(2);
        let id = worker_id(0);
        let raised = std::thread::scope(|s| {
            let waiter = s.spawn(|| {
                started.wait();
                while !stop.load(Ordering::SeqCst) {
                    let target = || boost_target(maker.load(Ordering::SeqCst), false);
                    if target() == Some(0)
                        && raise_marked(&lock, &mark, || target() == Some(0), || {
                            normal.store(true, Ordering::SeqCst);
                            true
                        })
                    {
                        raises.fetch_add(1, Ordering::Relaxed);
                    }
                }
            });
            started.wait();
            let mut raised = None;
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut iter = 0u32;
            while iter < 20_000 || (raises.load(Ordering::Relaxed) == 0 && Instant::now() < deadline) {
                maker.store(id, Ordering::Release);
                raised = set_own_priority(&lock, &mark, raised, false, |n| normal.store(n, Ordering::SeqCst));
                {
                    let _making = Making::new(&maker, id);
                    if iter >= 20_000 && raises.load(Ordering::Relaxed) == 0 {
                        std::thread::yield_now();
                    }
                    let _held = lock.lock().unwrap();
                    assert!(
                        mark.load(Ordering::SeqCst) == BOOST_RAISED || raised == Some(normal.load(Ordering::SeqCst)),
                        "raised without the worker knowing it"
                    );
                }
                raised = after_made(&lock, &mark, raised);
                iter += 1;
            }
            stop.store(true, Ordering::SeqCst);
            waiter.join().unwrap();
            assert!(raises.load(Ordering::Relaxed) > 0, "the waiter raised it at least once");
            raised
        });
        assert_eq!(mark.load(Ordering::SeqCst), BOOST_NONE, "no mark outlasts the last pipeline");
        set_own_priority(&lock, &mark, raised, false, |n| normal.store(n, Ordering::SeqCst));
        assert!(!normal.load(Ordering::SeqCst), "back below normal");
    }

    /// A waiter that looked at the maker of the pipeline it waits for, but
    /// takes the worker's lock only after that worker finished it or gave
    /// it up to another: it leaves the worker as it is.
    #[test]
    fn a_waiter_leaves_a_worker_that_finished_or_gave_up_its_pipeline() {
        let locks = [const { Mutex::new(()) }; 4];
        let marks = [const { AtomicU8::new(BOOST_NONE) }; 4];
        for switched in [false, true] {
            let p = pending("pixel", "awaited");
            p.maker.store(worker_id(2), Ordering::Release);
            let raised = Mutex::new(Vec::new());
            let did = std::thread::scope(|s| {
                let held = locks[2].lock().unwrap();
                let waiter = s.spawn(|| {
                    boost_maker_in(&p, &locks, &marks, |i| {
                        raised.lock().unwrap().push(i);
                        true
                    })
                });
                // Time for the waiter to look and wait for the lock; one that
                // looks later finds the same and leaves worker 2 as well.
                std::thread::sleep(Duration::from_millis(20));
                if switched {
                    // Released unasked, asked for and taken by worker 3
                    // before worker 2's guard drops.
                    let _making = Making::new(&p.maker, worker_id(2));
                    p.maker.store(worker_id(3), Ordering::Release);
                } else {
                    let _ = p.made.set(None);
                    drop(Making::new(&p.maker, worker_id(2)));
                }
                drop(held);
                waiter.join().unwrap()
            });
            let raised = raised.into_inner().unwrap();
            assert_eq!(marks[2].load(Ordering::SeqCst), BOOST_NONE, "switched={switched}: worker 2 not raised");
            // A waiter that looked after the switch raises worker 3, which makes `p` now.
            assert!(raised.iter().all(|&i| switched && i == 3), "switched={switched}: {raised:?}");
            assert_eq!(did, !raised.is_empty());
            assert_eq!(p.maker.load(Ordering::Acquire), if switched { worker_id(3) } else { 0 });
            marks.iter().for_each(|m| m.store(BOOST_NONE, Ordering::SeqCst));
        }
        // Made before the first look: nothing to raise.
        let p = pending("pixel", "made");
        p.maker.store(worker_id(1), Ordering::Release);
        let _ = p.made.set(None);
        assert!(!boost_maker_in(&p, &locks, &marks, |_| panic!("made already")));
        // Past the slots: never raised.
        let past = pending("pixel", "past the slots");
        past.maker.store(worker_id(9), Ordering::Release);
        assert!(!boost_maker_in(&past, &locks, &marks, |_| panic!("no slot, no raise")));
    }

    /// A pipeline a draw asked for while it was still queued: a thread that
    /// waited for it from then (`wait_budgeted`, [`until_made`]) found no
    /// maker to raise, and might not wake again before it is made. The
    /// worker that takes it raises itself, once; the waiter then leaves it.
    #[test]
    fn a_worker_raises_itself_for_a_pipeline_asked_for_before_it_took_it() {
        let locks = [const { Mutex::new(()) }; 4];
        let boosted = [const { AtomicU8::new(BOOST_NONE) }; 4];
        let mut queue = Queue::new();
        let [asked, unasked] = [pending("pixel", "asked"), pending("vertex", "unasked")];
        // As `ready` does: the ask is marked, then the pipeline queued.
        asked.asked.store(7, Ordering::Relaxed);
        assert_eq!(queue.push(&unasked, QUEUED), Some(true));
        assert_eq!(queue.push(&asked, REQUESTED), Some(true));
        // A waiter now finds no maker.
        assert_eq!(boost_target(asked.maker.load(Ordering::Acquire), false), None);

        let first = queue.pop(2).unwrap();
        assert!(Arc::ptr_eq(&first, &asked));
        let mut raises = 0;
        assert!(
            boost_on_pop(&locks[2], &boosted[2], &first, || {
                raises += 1;
                true
            }),
            "raised at the pop"
        );
        assert_eq!(raises, 1);
        assert_eq!(boosted[2].load(Ordering::SeqCst), BOOST_RAISED);
        // The waiter's next look finds it raised already, and leaves it.
        assert_eq!(boost_target(first.maker.load(Ordering::Acquire), false), Some(2));
        assert!(!boost_maker_in(&first, &locks, &boosted, |_| panic!("raised already")));
        // Set back after it, as after a waiter's raise.
        assert_eq!(after_made(&locks[2], &boosted[2], Some(false)), None);
        assert_eq!(boosted[2].load(Ordering::SeqCst), BOOST_NONE);

        // One nothing asked for keeps the worker where it is.
        let second = queue.pop(1).unwrap();
        assert!(Arc::ptr_eq(&second, &unasked));
        assert!(!boost_on_pop(&locks[1], &boosted[1], &second, || panic!("not asked for")));
        assert_eq!(boosted[1].load(Ordering::SeqCst), BOOST_NONE);
    }

    /// The warm manifest passes a pipeline over for its blob (`warming`
    /// decided while nothing had asked for it); a draw that asks before it is
    /// released makes the release refuse, and the pipeline is made, not left
    /// unmade for the draw waiting for it.
    #[test]
    fn a_pipeline_the_manifest_passes_over_is_made_if_a_draw_asks_meanwhile() {
        let p = pending("pixel", "warm");
        let warming = p.needs_blob_only(false);
        assert!(warming);
        let skip = super::super::manifest::warm_decision(super::super::manifest::Mode::On, warming, true, true)
            == super::super::manifest::Warm::Skip;
        assert!(skip);
        // A draw asks after the decision ([`ready`]).
        p.asked.store(3, Ordering::Relaxed);
        let made = warm_or_make(
            skip,
            || panic!("passed over undescribed"),
            || p.release_if_unasked(false),
            || Some("host pipeline"),
        );
        assert_eq!(made, Some(Some("host pipeline")));
        assert!(!p.warmed.load(Ordering::Relaxed), "not released");

        // Nothing asked: released, nothing made.
        let q = pending("pixel", "warm unasked");
        let made = warm_or_make(true, || panic!("undescribed"), || q.release_if_unasked(false), || -> Option<&str> {
            panic!("not made")
        });
        assert_eq!(made, None);
        assert!(q.warmed.load(Ordering::Relaxed));
        assert_eq!(q.queue_state.load(Ordering::Relaxed), NOT_QUEUED);

        // Passed over for its blob on disk without the manifest: the same.
        let r = pending("pixel", "on disk");
        let made = warm_or_make(
            false,
            || {
                r.asked.store(4, Ordering::Relaxed);
                (None, true)
            },
            || r.release_if_unasked(false),
            || Some("host pipeline"),
        );
        assert_eq!(made, Some(Some("host pipeline")));
        // Made or refused without being passed over: as described.
        assert_eq!(warm_or_make(false, || (Some(1), false), || panic!("no release"), || panic!("no remake")), Some(Some(1)));
        assert_eq!(warm_or_make(false, || (None::<u8>, false), || panic!("no release"), || panic!("no remake")), Some(None));
    }

    #[test]
    fn a_guard_deferred_pipeline_can_be_requested_without_a_published_result() {
        let mut queue = Queue::new();
        let pipeline = pending("pixel", "interrupted speculative build");
        let warm = pending("pixel", "ordinary warm build");
        assert_eq!(queue.push(&pipeline, QUEUED), Some(true));
        assert!(Arc::ptr_eq(&queue.pop(0).unwrap(), &pipeline));
        assert!(pipeline.release_if_unasked(false));
        assert!(pipeline.made.get().is_none());
        assert!(queue_skips_warmed(pipeline.warmed.load(Ordering::Relaxed), false));

        assert_eq!(queue.push(&warm, QUEUED), Some(true));
        assert!(pipeline.first_ask(3));
        assert_eq!(queue.push(&pipeline, REQUESTED), Some(true));
        assert!(Arc::ptr_eq(&queue.pop(1).unwrap(), &pipeline));
        assert!(!pipeline.needs_blob_only(false));
        assert!(!pipeline.release_if_unasked(false));
    }

    /// A pipeline passed over counts as passed over (and as skipped by the
    /// manifest, if it was) only once released: refused because a draw asked
    /// meanwhile, it is made after all and counted by neither.
    #[test]
    fn a_pipeline_passed_over_is_counted_only_once_released() {
        for (skip, released, expected) in [
            (true, true, (true, true)),
            (false, true, (true, false)),
            (true, false, (false, false)),
            (false, false, (false, false)),
        ] {
            assert_eq!(passed_over_counted(skip, released), expected, "skip={skip} released={released}");
        }
        // Refused, then made: `warm_or_make` returns what it made, so
        // `Pending::make` never reaches the count.
        let p = pending("pixel", "refused then made");
        p.asked.store(1, Ordering::Relaxed);
        assert_eq!(warm_or_make(true, || panic!("undescribed"), || p.release_if_unasked(false), || Some(1)), Some(Some(1)));
    }

    /// One kept resident (the world's load, `CINDER_KEEP_WORLD_LOAD`, or any
    /// other reason) is not made only for its blob, so the manifest never
    /// passes it over unless the commit guard clears retention.
    #[test]
    fn a_kept_pipeline_is_never_passed_over_by_the_manifest() {
        use super::super::manifest::{Mode, Warm, warm_decision};
        let p = pending("pixel", "world load");
        p.world.store(true, Ordering::Relaxed);
        let kept = kept_under_commit_guard(p.world.load(Ordering::Relaxed), false);
        assert!(!p.needs_blob_only(kept));
        for mode in [Mode::Off, Mode::On, Mode::Verify] {
            assert_eq!(warm_decision(mode, p.needs_blob_only(kept), true, true), Warm::Normal, "{mode:?}");
        }
        let under_pressure = kept_under_commit_guard(p.world.load(Ordering::Relaxed), true);
        assert!(p.needs_blob_only(under_pressure));
        assert_eq!(warm_decision(Mode::On, p.needs_blob_only(under_pressure), true, true), Warm::Skip);
    }

    #[test]
    fn a_popped_pipeline_names_its_worker_until_it_is_done() {
        let mut queue = Queue::new();
        let [v, c] = [pending("vertex", "v"), pending("compute", "c")];
        for p in [&v, &c] {
            assert_eq!(queue.push(p, QUEUED), Some(true));
        }
        assert_eq!(v.maker.load(Ordering::Acquire), 0);
        let first = queue.pop(3).unwrap();
        assert!(Arc::ptr_eq(&first, &c));
        assert_eq!(c.maker.load(Ordering::Acquire), 4);
        assert_eq!(boost_target(c.maker.load(Ordering::Acquire), false), Some(3));
        {
            let _making = Making::new(&c.maker, worker_id(3));
        }
        assert_eq!(c.maker.load(Ordering::Acquire), 0);
        // Cleared on a panic out of `make` too.
        let second = queue.pop(0).unwrap();
        assert_eq!(second.maker.load(Ordering::Acquire), worker_id(0));
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _making = Making::new(&second.maker, worker_id(0));
            panic!("make failed");
        }));
        assert!(unwound.is_err());
        assert_eq!(v.maker.load(Ordering::Acquire), 0);
    }

    /// A worker that released its pipeline unasked ([`Pending::release_if_unasked`])
    /// can see it asked for, queued and taken by another worker before its
    /// own guard drops: the guard leaves the new worker's id, so a thread
    /// waiting for the pipeline raises the worker that makes it.
    #[test]
    fn a_departing_worker_clears_only_its_own_maker() {
        let mut queue = Queue::new();
        let p = pending("pixel", "released and taken again");
        assert_eq!(queue.push(&p, QUEUED), Some(true));
        let taken = queue.pop(2).unwrap();
        {
            let _making = Making::new(&taken.maker, worker_id(2));
            assert!(taken.release_if_unasked(false));
            taken.asked.store(5, Ordering::Relaxed);
            assert_eq!(queue.push(&taken, REQUESTED), Some(true));
            let again = queue.pop(5).unwrap();
            assert!(Arc::ptr_eq(&again, &taken));
        }
        assert_eq!(taken.maker.load(Ordering::Acquire), worker_id(5), "the successor's id is kept");
        assert_eq!(boost_target(taken.maker.load(Ordering::Acquire), false), Some(5));
        // The successor's own guard clears it.
        drop(Making::new(&taken.maker, worker_id(5)));
        assert_eq!(taken.maker.load(Ordering::Acquire), 0);
    }
}

#[cfg(test)]
mod leave_out_tests {
    use super::{
        BULK_MEM_LOW_BYTES, BULK_MEM_RESUME_BYTES, BulkMemState, parse_hide_pipeline_banner,
        parse_leave_out, should_throttle_memory, update_bulk_mem_state,
    };
    use std::time::{Duration, Instant};

    #[test]
    fn parses_prefixed_and_unprefixed_hashes_case_insensitively() {
        let (hashes, invalid) = parse_leave_out(Some(
            " 0xC10E7D95D8266D2A, 0X43FC2AF1F70920F1, c10e7d95d8266d2a, ",
        ));
        assert_eq!(hashes, [
            "c10e7d95d8266d2a",
            "43fc2af1f70920f1",
        ]);
        assert!(invalid.is_empty());
    }

    #[test]
    fn reports_non_hash_tokens_and_ignores_empty_entries() {
        let (hashes, invalid) = parse_leave_out(Some(" , all,not-a-hash,0x,1234, "));
        assert!(hashes.is_empty());
        assert_eq!(invalid, ["all", "not-a-hash", "0x", "1234"]);
        assert_eq!(parse_leave_out(None), (Vec::new(), Vec::new()));
        assert_eq!(parse_leave_out(Some(" , ")), (Vec::new(), Vec::new()));
    }

    #[test]
    fn bulk_memory_guard_uses_hysteresis_on_both_commit_and_physical_ram() {
        let low = BULK_MEM_LOW_BYTES - 1;
        let mid = BULK_MEM_LOW_BYTES;
        let ok = BULK_MEM_RESUME_BYTES;
        assert!(!should_throttle_memory(false, mid, mid));
        assert!(should_throttle_memory(false, low, ok));
        assert!(should_throttle_memory(false, ok, low));
        assert!(should_throttle_memory(true, mid, ok));
        assert!(should_throttle_memory(true, ok, mid));
        assert!(!should_throttle_memory(true, ok, ok));
    }

    #[test]
    fn hide_pipeline_banner_parses_truthy_values() {
        assert!(!parse_hide_pipeline_banner(None));
        assert!(!parse_hide_pipeline_banner(Some("0")));
        assert!(!parse_hide_pipeline_banner(Some("off")));
        assert!(parse_hide_pipeline_banner(Some("1")));
        assert!(parse_hide_pipeline_banner(Some(" ON ")));
        assert!(parse_hide_pipeline_banner(Some("true")));
        assert!(parse_hide_pipeline_banner(Some("yes")));
    }

    #[test]
    fn bulk_mem_state_preserves_hysteresis_and_resets_when_bulk_ends() {
        let low = BULK_MEM_LOW_BYTES - 1;
        let mid = BULK_MEM_LOW_BYTES;
        let ok = BULK_MEM_RESUME_BYTES;
        let t0 = Instant::now();
        let mut s = BulkMemState::new();

        // First check samples (check 0 % 8 == 0) and trips throttle below 2 GiB.
        assert_eq!(update_bulk_mem_state(&mut s, true, t0, || Some((low, ok))), (true, Some((low, ok))));
        assert!(s.throttled);

        // Rapid concurrent poll (< 100 ms) reuses throttled state without calling OS or clearing.
        let mut sampled = false;
        assert_eq!(
            update_bulk_mem_state(&mut s, true, t0 + Duration::from_millis(20), || {
                sampled = true;
                Some((ok, ok))
            }),
            (true, None)
        );
        assert!(!sampled);
        assert!(s.throttled);

        // Transient query failure (>= 100 ms) lets worker proceed without clobbering `throttled`.
        let t1 = t0 + Duration::from_millis(120);
        assert_eq!(update_bulk_mem_state(&mut s, true, t1, || None), (false, None));
        assert!(s.throttled);

        // In hysteresis band (2.0 GiB) keeps throttling and does not re-warn.
        let t2 = t1 + Duration::from_millis(120);
        assert_eq!(update_bulk_mem_state(&mut s, true, t2, || Some((mid, ok))), (true, None));

        // Ends when `bulk == false` and clears `throttled`.
        assert_eq!(update_bulk_mem_state(&mut s, false, t2, || Some((low, low))), (false, None));
        assert!(!s.throttled);
    }
}

// Called by the first removal reporter, which must never wait for a
// compiler lock. Waiters also check the latch before each bounded wait.
pub(super) fn wake_after_removal() {
    DONE.1.notify_all();
    AVAILABLE.notify_all();
    REQUEST_AVAILABLE.notify_all();
}
