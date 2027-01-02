//! The warm manifest: for each title pipeline made in an earlier run of the
//! same build, the name of its blob on disk (`super::blobs::name`), so that a
//! start after the first passes over a pipeline made only for its blob
//! (`super::make`, `Pending::make`) without translating its shaders or
//! describing its host pipeline (`HostPipeline::new`) to learn that name.
//!
//! A blob's name is a hash of the host description, which follows from the
//! title pipeline's key only for one build of everything between them: the
//! executable (translator, root signatures, the host's description of the
//! state), the translation's settings ([`translation_settings`]), the
//! shader replacements, the driver, the static samplers' places
//! (`super::samplers`), the host's D3D12 runtime and the environment's
//! switches. The file holds a hash of all of them ([`Parts`]); a file of
//! another identity is never used. Two slots let a settings A/B/A cycle
//! return to the original manifest without trusting a different build. A name
//! with this run's own sampler places is never kept ([`note`]). A pipeline
//! passed over by the manifest still has its blob checked on disk
//! (`super::blobs::on_disk`), so a missing or deleted blob is made as before.
//!
//! The file, `warm-manifest-v1.bin` beside the blobs: [`MAGIC`], the
//! identity (32 bytes), then records of 32 bytes: the title pipeline's key
//! and its blob's name, 16 bytes each (both are 32 hex digits). A torn last
//! record is ignored; of two records of one key the later wins. It is written
//! whole, to a temporary name renamed over it, by whoever saves the list of
//! creations (`super::blobs::save_created`), when something changed.
//!
//! `CINDER_WARM_MANIFEST` (read as `cinder_core::switch::word_in` reads a word):
//! unset, empty, `1`, `on`, `true` or `yes` on; `0`, `off`, `false` or `no`
//! off; `verify` makes each pipeline the manifest would pass over anyway and
//! warns of an entry whose name differs. Any other value warns and is on. Off
//! with the blobs off (`CINDER_PIPELINE_BLOBS=0`) or kept in process.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

pub mod summary;

const FILE: &str = "warm-manifest-v1.bin";
const ALTERNATE: &str = "warm-manifest-v1-alt.bin";
const MAGIC: &[u8; 8] = b"VICMAN01";
/// The first of the identity's parts: a change of the format or of what a
/// name follows from changes it.
const VERSION: &[u8] = b"warm-manifest-v1";
const IDENTITY: usize = 32;
const HEADER: usize = MAGIC.len() + IDENTITY;
const RECORD: usize = 32;
/// [`load`]'s word for a manifest of another identity.
const STALE: &str = "incompatible";

/// Variables of these names change nothing a blob's name follows from:
/// runtime knobs, logging, stall and crash diagnostics, and this switch
/// itself.
const RUNTIME_ONLY: &[&str] = &[
    "CINDER_WATER_CLOCK",
    "CINDER_WHEEL_GUARD",
    "CINDER_DIRT_GUARD",
    "CINDER_NULL_RCX_GUARD",
    "CINDER_D3D12_BIT35_GUARD",
    "CINDER_AMDX64_BIT35_GUARD",
    "CINDER_AUDIO_RING_BLOCKS",
    "CINDER_JOB_WORKER_CAP",
    "CINDER_POOL_FLOOR_TRIM_MB",
    "CINDER_BACKGROUND_FPS",
    "CINDER_NODE_WAIT_S",
    "CINDER_CAR_LISTENER",
    "CINDER_LAMP_DISPATCH_PARTS",
    "CINDER_BOUND_TABLE_ROWS",
    "CINDER_COPY_SIGNAL_RETRY",
    "CINDER_TEXTURE_OVERLAPS",
    "CINDER_COMPUTE_PAGES",
    "CINDER_POOL_MARKS",
    // Input mapping, prompt art, the progress overlay and wait scheduling
    // never participate in a title pipeline's host description.
    "CINDER_CONTROLS",
    "CINDER_PROMPTS",
    "CINDER_MAP_MOUSE",
    "CINDER_HIDE_PIPELINE_BANNER",
    // Readback telemetry and the session-only title settings selector. Actual
    // translation switches are still hashed separately, as is the executable.
    "CINDER_LIGHT_TRACE",
    "CINDER_LIGHT_TEST",
    "CINDER_PED_DENSITY",
    "CINDER_TRAFFIC_DENSITY",
    "CINDER_PARKED_DENSITY",
    "CINDER_WAIT_SPIN_US",
    "CINDER_ONE_QUEUE",
    "CINDER_PACK_COPIES",
    "CINDER_PRELOAD",
    "CINDER_KEEP_GRAPHICS_PIPELINES",
    "CINDER_KEEP_DRAWN_PIPELINES",
    "CINDER_KEEP_WORLD_LOAD",
    "CINDER_QUAD_PREWARM",
    "CINDER_QUAD_VARIANT_WAIT",
    "CINDER_PIPELINE_WAIT_MS",
    "CINDER_PIPELINE_HOLD_PRIORITY",
    "CINDER_PIPELINE_BLOBS_MEMORY_MB",
    "CINDER_WORKER_STACK_MB",
    "CINDER_LOG",
    "CINDER_SPARSE_RETAIN",
    "CINDER_RESIDENCY_PRIORITY",
    "CINDER_RESIDENCY_ALIAS_POOL",
    "CINDER_XMA_SIMD",
    "CINDER_KEY_PEDALS",
    "CINDER_PAD_AWAKE",
    "CINDER_DROP_PAUSE",
    "CINDER_PAD_DISCONNECT",
    "CINDER_PAD_AUTO_SWITCH",
    "CINDER_PAD_TAPS",
    "CINDER_PAD_RECONNECT_GRACE_MS",
    "CINDER_DS_BT_HAPTICS_BUFFER",
    "CINDER_PS_MUTE_MENU",
    "CINDER_PHOTO_HDR_COPY",
    "CINDER_AIM_ASSIST",
    "CINDER_AUTO_VRR",
    "CINDER_FG_CAP_LOW_LATENCY",
    "CINDER_EXTERNAL_PACING",
    "CINDER_UAV_CLEAR",
    "CINDER_BACKGROUND_QUIET",
    "CINDER_HEAP_NOT_ZEROED",
    "CINDER_LIGHTING_DIAG",
    "CINDER_JITTER_DIAG",
    "CINDER_TEXEVENTS_SOFT_MB",
    "CINDER_FSR_DISABLE_CUSTOM",
    "CINDER_FG_CAR_FIX",
    "CINDER_FG_CAR_POSTS",
    "CINDER_FG_CAR_BOB",
    "CINDER_MESH_COUNT_BOUND",
    "CINDER_CLIP_JITTER",
    "CINDER_FG_EDGE_FIX",
    "CINDER_FSR_PROXY",
    "CINDER_RETAIL_GUARDS",
    "CINDER_JOB_WAKE_REPAIR",
    "CINDER_SPATIAL_FORM_FACTOR",
    "CINDER_TEXTURE_ROOM",
    "CINDER_NEAR_TEXTURE_PROTECT",
    "CINDER_EMPTY_READS",
    "CINDER_FG_EVEN_STEPS",
    "CINDER_STREAM_OUTPUT_DETAIL",
    "CINDER_NO_MODS",
    "CINDER_TRAINER",
    "CINDER_CARD_TIMES",
    "CINDER_TRACY_FINE",
    "CINDER_TRACY_WAIT",
    "CINDER_WARM_MANIFEST",
    "CINDER_STALL_S",
    "CINDER_STACKS",
    "CINDER_STACKS_AT_KILL",
    "CINDER_TITLE_WATCHDOG",
    "CINDER_OPT_SUBRENDER_TLS_CACHE",
    "CINDER_OPT_RECORD_PRIORITY",
    "CINDER_RECORD_PRIORITY_LEVEL",
    "CINDER_COPY_ENHANCED_BARRIER",
    // Queue timing, upload intervals and title readback transitions only.
    "CINDER_COPIES_APART",
    "CINDER_COPY_LINGER",
    "CINDER_PHOTO_COPY_BRACKET",
    "CINDER_OPT_RT_UPDATE_CACHE",
    "CINDER_STAGING_GPU_UPLOAD",
    // DualSense USB speaker, police radio, haptics fusion/lowpass, speed limiter,
    // and Enhanced adaptive triggers (pure HLE/HID/WASAPI, zero shader impact).
    "CINDER_DUALSENSE",
    "CINDER_DS_TRIGGERS",
    "CINDER_DS_BLUETOOTH",
    "CINDER_DS_TRIGGER_STRENGTH",
    "CINDER_DS_TRIGGER_RUMBLE",
    "CINDER_DS_TRIGGER_STYLE",
    "CINDER_DS_TRIGGER_LOG",
    "CINDER_DS_HAPTICS",
    "CINDER_DS_LIGHTBAR",
    "CINDER_DS_TOUCHPAD",
    "CINDER_DS_SPEAKER",
    "CINDER_DS_SPEAKER_GAIN_DB",
    "CINDER_DS_POLICE_RADIO",
    "CINDER_DS_FULL_POWER",
    "CINDER_DS_RUMBLE_V2",
    "CINDER_DS_SPEED_LIMITER",
    "CINDER_HAPTICS_GAIN_DB",
    "CINDER_HAPTICS_LOG",
    "CINDER_HAPTICS_LEVEL_DB",
    "CINDER_HAPTICS_PS5_LAYERS",
    "CINDER_HAPTICS_RUMBLE_MIX",
    "CINDER_HAPTICS_LOWPASS",
    // PR 2 runtime-only AF, HDR metadata, per-side DualSense trigger strength,
    // and map cursor projection knobs (zero shader cache impact).
    "CINDER_ANISOTROPY",
    "CINDER_ANISO",
    "CINDER_HDR_MIN_NITS",
    "CINDER_HDR_MAX_FULL_NITS",
    "CINDER_DS_TRIGGER_STRENGTH_L2",
    "CINDER_DS_TRIGGER_STRENGTH_R2",
    "CINDER_DS_TRIGGER_STRENGTH_LEFT",
    "CINDER_DS_TRIGGER_STRENGTH_RIGHT",
    "CINDER_MAP_CURSOR_STAGE",
    // Step 2 runtime, scheduling, I/O, barrier, and AMD stability knobs (zero
    // effect on any pipeline's translated bytecode or host blob name).
    "CINDER_SUBRENDER_ORDER",
    "CINDER_SUBRENDER_BOOST",
    "CINDER_DSTORAGE_PRIORITY",
    "CINDER_DSTORAGE_FIFO",
    "CINDER_DSP_DIAG",
    "CINDER_DSP_REVERB",
    "CINDER_DSP_FMA",
    "CINDER_VEHICLE_SEARCH_GUARD",
    "CINDER_DSP_SANITIZE",
    "CINDER_DSP_BYPASS_GAIN",
    "CINDER_ASYNC_GAMESAVE",
    "CINDER_HEAP_PASS_HELPERS",
    "CINDER_GUARD_MESH_INDIRECT",
    "CINDER_UPSCALER_PAUSE_RESET",
    "CINDER_FG_RESET_KEPT",
    "CINDER_WINDOW_CULL_BARRIER",
    "CINDER_CULL_FIRST",
    "CINDER_SHADOW_WAIT",
    "CINDER_WARM_COMPUTE",
    "CINDER_AMD_GLASS_PREPASS",
    "CINDER_AMD_SKIP_LENS_PREPASS",
    "CINDER_RETIRE_HOLD_HEAPS",
    "CINDER_RETIRE_HOLD",
    "CINDER_SCRIPT_FAULT",
    "CINDER_ENTITY_FAULT",
    // Experimental diagnostics and handoff telemetry. These do not alter
    // translated shaders or host pipeline descriptions.
    "CINDER_TREE_TRACE",
    "CINDER_TREE_HANDOFF",
    "CINDER_TREE_LOD_SCALE",
    "CINDER_TREE_REQUEST_MARGIN",
    "CINDER_GPU_PROGRESS",
    "CINDER_D3D12_DRED",
    "CINDER_LARGE_PAGES",
    "CINDER_PAUSE_MENU",
    "CINDER_PHYSICAL_KEYS",
    "CINDER_STREAM_TRACE",
    "CINDER_PRECOMPILE_GUARD",
    "CINDER_DSTORAGE_BUDGET",
    "CINDER_STAGING_POOL_MB",
    "CINDER_STAGING_THRESHOLD_MB",
    // Wave 1B Part 4 runtime-only switches (do not alter shaders or PSOs).
    "CINDER_IN_WORLD_PIPELINE_WORKERS",
    "CINDER_TITLE_PRIORITY_MAX",
    "CINDER_REFUSAL_PARK",
    "CINDER_FRAME_CATCH_UP",
    "CINDER_FLIP_REBASE",
    // PR 1 runtime-only switches (zero effect on translated shaders or PSO blobs;
    // CINDER_D16_DEPTH_BIAS is intentionally omitted because disabling it changes
    // RasterizerState.DepthBias, while remaining unset by default for Cache: NONE).
    "CINDER_FRAME_PACING",
    "CINDER_SWAPCHAIN_BUFFERS",
    "CINDER_SWAP_BUFFERS",
    "CINDER_PRESENT_MAX_INFLIGHT",
    "CINDER_VSYNC",
    "CINDER_RT_ORDER_POSITION_COPIES",
    "CINDER_RT_MAX_BATCH",
    "CINDER_RT_STAGE_POST_BUILD",
    "CINDER_RT_HOLD_FRAMES",
    // Memory reservations and native split distances leave DXIL and PSOs unchanged.
    "CINDER_GPU_POOLS",
    "CINDER_SUN_ATLAS",
    // rt_parts changes only the TLAS addresses bound at dispatch.
    "CINDER_RT_REFLECTIONS",
    "CINDER_RT_LIGHTING",
    "CINDER_RT_SHADOWS",
    "CINDER_ALIAS_HEAP_MAX_MB",
    "CINDER_PLACED_UNMAP_EVICT",
    "CINDER_TEXTURE_AT_CACHE",
    "CINDER_COMMIT_PRESSURE",
    "CINDER_RECORD_POOL",
    "CINDER_WINDOW_FENCE",
    "CINDER_MESH_FENCE",
    "CINDER_MVFG_INTERFACE",
    "CINDER_XEFG_UNLOCK",
    "CINDER_XEFG_MULT",
    "CINDER_XEFG_PACING",
    "CINDER_FSR_VERSION",
    "CINDER_DRIVER_CACHE_WARM",
    "CINDER_CRASH_DUMP",
    "CINDER_CRASH_DUMP_INSIDE",
    // Wave 5 PortWatch Top-5 + CNF/LarpCity runtime-only switches (do not alter shaders or PSOs).
    "CINDER_CONSOLE_PRESET",
    "CINDER_RAIN_FIX",
    "CINDER_GI_DOWNGRADE_FIX",
    "CINDER_WATER_DISTURBER_ORDER",
    "CINDER_HEAT_HAZE",
    "CINDER_REDUCED_FOG_RESOLUTION",
    "CINDER_OPT_OCCLUSION",
    "CINDER_SOUND_THREADS",
    "CINDER_MIP_BIAS",
    "CINDER_XESS_JITTER",
    "CINDER_DLSS_PRESET",
    "CINDER_DLSS_BIAS_MASK",
    "CINDER_NEURAL_RENDERING",
    "CINDER_NR_SCALE",
    "CINDER_NR_REUSE",
    "CINDER_FG_CAMERA_MODE",
    "CINDER_MANIFEST_SYNC_MIDPLAY",
    "CINDER_PAGER_DECOMMIT",
    "CINDER_TEX_KEEP_HOT",
    "CINDER_VRAM_RESERVE",
    "CINDER_SWAPCHAIN_RETRY_MAX",
    "CINDER_MFG_UNLOCKER",
    "CINDER_FG_BACKEND",
    "CINDER_FRAME_LATENCY",
    "CINDER_CLEAN_SHADOWS",
    // Top 10 Stage 1 runtime-only switches (zero effect on translated shaders or PSO blobs).
    "CINDER_XMEM_REJECT_SMALL_2M",
    "CINDER_REMAP_READ_BACKOFF",
    "CINDER_RECORD_GUARD",
    "CINDER_TEX_BLOCK_MB",
    "CINDER_RT_COMPACT_PREBUILT",
    "CINDER_ALIAS_TILED_AMD",
    "CINDER_ALIAS_OVERLAP_LIMIT",
];
/// Nor do those with these prefixes.
const RUNTIME_ONLY_PREFIXES: [&str; 2] = ["CINDER_PRELOAD_", "CINDER_LOG_"];
/// Nor do these folders and files, which say where cinder keeps or finds
/// things outside the title's pipelines: its data, the blobs' folder (which
/// is in the identity as the folder itself), captures, the input script,
/// controls, and the upscaler, frame generation and pad libraries. Moving
/// one, or only quoting it differently, changed the hash and kept no
/// manifest before (the paths themselves are still read by their own code,
/// with its own rules). Not
/// `CINDER_SHADER_REPLACE`, whose replacements a description is made from, nor
/// `CINDER_GAME_DIR`, the title itself.
const PLACES: [&str; 15] = [
    // Parts::dir already binds the actual, fully scoped blob directory.
    "CINDER_PIPELINE_CACHE_DIR",
    "CINDER_DATA_DIR",
    "CINDER_CACHE_DIR",
    "CINDER_CAPTURE",
    "CINDER_INPUT_SCRIPT",
    "CINDER_CONTROLS_INI",
    "CINDER_DLSS_PATH",
    "CINDER_FSR_PATH",
    "CINDER_FSR_CUSTOM_PATH",
    "CINDER_DITTOSR_PATH",
    "CINDER_XESS_PATH",
    "CINDER_NR_PATH",
    "CINDER_STREAMLINE_DIR",
    "CINDER_SDL_PATH",
    "CINDER_MFG_UNLOCKER_DLL",
];

/// `CINDER_WARM_MANIFEST`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Off,
    On,
    Verify,
}

/// The words `CINDER_WARM_MANIFEST` takes.
const WORDS: [&str; 9] = ["0", "off", "false", "no", "1", "on", "true", "yes", "verify"];

/// `CINDER_WARM_MANIFEST`'s mode: on unless an off word or `verify`; a value
/// that is none of [`WORDS`] warns (`cinder_core::switch::word_in`) and is on.
fn parse_mode(value: Option<&OsStr>) -> Mode {
    match cinder_core::switch::word_in("CINDER_WARM_MANIFEST", value, &WORDS) {
        Some("0" | "off" | "false" | "no") => Mode::Off,
        Some("verify") => Mode::Verify,
        _ => Mode::On,
    }
}

/// What `Pending::make` does with a pipeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Warm {
    /// Describes and makes it as without a manifest (`blobs::unless_on_disk`).
    Normal,
    /// Passes it over: its blob is on disk under the name the manifest has.
    Skip,
    /// Describes it as without a manifest and checks the name against it.
    Verify,
}

/// What `Pending::make` does with a pipeline made only for its blob
/// (`warming`), given whether the manifest has a name for it (`listed`) and
/// whether a blob of that name is on disk.
pub(crate) fn warm_decision(mode: Mode, warming: bool, listed: bool, on_disk: bool) -> Warm {
    if !warming || !listed || !on_disk {
        return Warm::Normal;
    }
    match mode {
        Mode::Off => Warm::Normal,
        Mode::On => Warm::Skip,
        Mode::Verify => Warm::Verify,
    }
}

/// Pipelines passed over by the manifest, and entries `verify` found wrong.
pub(crate) static SKIPPED: AtomicU64 = AtomicU64::new(0);
pub(crate) static MISMATCHED: AtomicU64 = AtomicU64::new(0);

type Entries = HashMap<[u8; 16], [u8; 16]>;

struct Loaded {
    mode: Mode,
    path: PathBuf,
    summary: summary::WarmManifest,
    state: Mutex<State>,
}

struct State {
    entries: Entries,
    /// Changed since the file was read or written.
    dirty: bool,
}

static MANIFEST: OnceLock<Loaded> = OnceLock::new();
/// One save at a time, in the order their contents were taken.
static FLUSHING: Mutex<()> = Mutex::new(());

fn state(loaded: &Loaded) -> std::sync::MutexGuard<'_, State> {
    loaded.state.lock().unwrap_or_else(|e| e.into_inner())
}

/// Inspect headers only. Prefer an exact match, then an empty/invalid slot,
/// then the older save. The full read below checks the identity again in case
/// another process replaced that file between selection and decoding.
fn select_slot(dir: &Path, identity: &[u8; IDENTITY]) -> PathBuf {
    let first = dir.join(FILE);
    let a = summary::inspect_manifest(&first).ok();
    if a.is_some_and(|h| h.identity == *identity) {
        return first;
    }
    let second = dir.join(ALTERNATE);
    let b = summary::inspect_manifest(&second).ok();
    if b.is_some_and(|h| h.identity == *identity) {
        return second;
    }
    if a.is_none() {
        return first;
    }
    let modified = |path: &Path| path.metadata().and_then(|m| m.modified()).ok();
    if b.is_none() || modified(&second) <= modified(&first) { second } else { first }
}

/// Reads the manifest of this build, if it is on (`make::listed`, before
/// the listed pipelines are queued; until then every pipeline is made as
/// without one). Hashes the executable, on the calling thread.
pub(crate) fn load() {
    if MANIFEST.get().is_some() {
        return;
    }
    let mode = parse_mode(std::env::var_os("CINDER_WARM_MANIFEST").as_deref());
    if mode == Mode::Off {
        tracing::info!("pipeline warm manifest: off (CINDER_WARM_MANIFEST)");
        return;
    }
    let Some(dir) = super::blobs::entries_dir() else {
        tracing::debug!("pipeline warm manifest: off, the pipelines' blobs are not kept on disk");
        return;
    };
    let began = std::time::Instant::now();
    let Some(parts) = parts_now(dir) else { return };
    let identity = parts.identity();
    let path = select_slot(dir, &identity);
    tracing::info!(slot = if path.ends_with(ALTERNATE) { 2 } else { 1 }, "pipeline warm manifest: selected slot");
    let (entries, found) = match std::fs::read(&path) {
        Ok(bytes) => match decode(&bytes, &identity) {
            Some(entries) => (entries, "matched"),
            None => (Entries::new(), STALE),
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => (Entries::new(), "missing"),
        Err(e) => {
            tracing::warn!(error = %e, path = %path.display(), "pipeline warm manifest: not read, written anew");
            (Entries::new(), "unreadable")
        }
    };
    let count = entries.len();
    let summary = summary::WarmManifest {
        identity,
        executable: parts.exe,
        translation_settings: parts.translation,
        replacements: parts.replacements,
        nvidia_driver: parts.driver,
        verify: mode == Mode::Verify,
        loaded_entries: count,
        status: found,
    };
    let loaded = Loaded { mode, path, summary, state: Mutex::new(State { entries, dirty: false }) };
    if MANIFEST.set(loaded).is_err() {
        return;
    }
    let ms = began.elapsed().as_millis() as u64;
    summary::log_identity(&summary);
    if count > 0 {
        tracing::info!(entries = count, ?mode, ms, "pipeline warm manifest: loaded, pipelines with a blob on disk are passed over undescribed");
        super::make::warm_manifest_loaded();
    } else if found == STALE {
        // Every pipeline is then described again (a minute or more): say
        // so where a release build's log shows it.
        tracing::info!(
            ?mode,
            ms,
            "pipeline warm manifest: made under another build, driver or another setting a pipeline depends on; not used, written anew"
        );
    } else {
        tracing::debug!(file = found, ?mode, ms, "pipeline warm manifest: no entries");
    }
}

/// The mode of a loaded manifest; [`Mode::Off`] without one.
pub(crate) fn mode() -> Mode {
    MANIFEST.get().map_or(Mode::Off, |loaded| loaded.mode)
}

/// The blob's name the manifest has for the title pipeline with `key`.
pub(crate) fn expected(key: &str) -> Option<String> {
    let loaded = MANIFEST.get()?;
    let key = hex16(key)?;
    let name = *state(loaded).entries.get(&key)?;
    Some(to_hex(&name))
}

/// The title pipeline with `key` was made, loaded or passed over under the
/// blob's name `name` (`blobs::take_last_name`). A key or name that is not
/// 32 lower-case hex digits is not kept. A name that holds this run's own
/// static sampler places (`run_own`, `super::samplers::take_run_own`) is not
/// kept either, and drops the key's entry: a later run never reads that blob,
/// and would pass the pipeline over for an older one of another name.
pub(crate) fn note(key: &str, name: Option<String>, run_own: bool) {
    let Some(loaded) = MANIFEST.get() else { return };
    let mut state = state(loaded);
    if described_into(&mut state.entries, key, name.as_deref(), run_own) {
        state.dirty = true;
    }
}

/// [`note`] in `entries`; whether that changed them.
fn described_into(entries: &mut Entries, key: &str, name: Option<&str>, run_own: bool) -> bool {
    if run_own {
        return hex16(key).is_some_and(|key| entries.remove(&key).is_some());
    }
    name.is_some_and(|name| note_into(entries, key, name))
}

/// Puts `key`'s `name` in `entries`; whether that changed them.
fn note_into(entries: &mut Entries, key: &str, name: &str) -> bool {
    let (Some(key), Some(name)) = (hex16(key), hex16(name)) else { return false };
    entries.insert(key, name) != Some(name)
}

/// Drops the entry of the title pipeline with `key`.
pub(crate) fn forget(key: &str) {
    let (Some(loaded), Some(key)) = (MANIFEST.get(), hex16(key)) else { return };
    let mut state = state(loaded);
    if state.entries.remove(&key).is_some() {
        state.dirty = true;
    }
}

/// `verify`: whether the name the pipeline with `key` was described under
/// (`actual`) is the one the manifest has; a mismatch is counted and said.
pub(crate) fn verified(key: &str, expected: &str, actual: Option<&str>) -> bool {
    if actual == Some(expected) {
        return true;
    }
    let n = MISMATCHED.fetch_add(1, Ordering::Relaxed);
    if n < 16 {
        tracing::warn!(
            pipeline = key,
            expected,
            actual = actual.unwrap_or("none"),
            "pipeline warm manifest: an entry names another blob than the pipeline's (CINDER_WARM_MANIFEST=verify), it is replaced"
        );
    }
    false
}

/// A late worker may finish after the writer already saved the recipe
/// and its blob. A manifest-only change (including a failed flush) must
/// still schedule the next periodic save.
pub(super) fn waiting() -> bool {
    MANIFEST.get().is_some_and(|loaded| state(loaded).dirty)
}

/// Writes the manifest if it changed (`blobs::save_created`): the number of
/// entries written, `None` without a manifest or a change. A failed write
/// is tried again at the next save.
pub(crate) fn flush() -> Option<io::Result<usize>> {
    let loaded = MANIFEST.get()?;
    let _one = FLUSHING.lock().unwrap_or_else(|e| e.into_inner());
    let entries: Vec<([u8; 16], [u8; 16])> = {
        let mut state = state(loaded);
        if !state.dirty {
            return None;
        }
        state.dirty = false;
        state.entries.iter().map(|(k, v)| (*k, *v)).collect()
    };
    let count = entries.len();
    let bytes = encode(&loaded.summary.identity, entries);
    match write_whole(&loaded.path, &bytes) {
        Ok(()) => {
            tracing::debug!(
                entries = count,
                skipped = SKIPPED.load(Ordering::Relaxed),
                mismatched = MISMATCHED.load(Ordering::Relaxed),
                "pipeline warm manifest: written"
            );
            Some(Ok(count))
        }
        Err(e) => {
            state(loaded).dirty = true;
            Some(Err(e))
        }
    }
}

fn header_identity(bytes: &[u8]) -> Option<[u8; IDENTITY]> {
    bytes.strip_prefix(MAGIC)?.get(..IDENTITY)?.try_into().ok()
}

/// The file's entries, if it is a manifest of `identity`.
fn decode(bytes: &[u8], identity: &[u8; IDENTITY]) -> Option<Entries> {
    if header_identity(bytes).as_ref() != Some(identity) {
        return None;
    }
    let mut entries = Entries::new();
    // `chunks_exact` leaves a torn last record out.
    for record in bytes[HEADER..].chunks_exact(RECORD) {
        let (key, name) = record.split_at(16);
        if let (Ok(key), Ok(name)) = (key.try_into(), name.try_into()) {
            entries.insert(key, name);
        }
    }
    Some(entries)
}

/// The file of `entries` (in sorted order, so that one content is one file).
fn encode(identity: &[u8; IDENTITY], mut entries: Vec<([u8; 16], [u8; 16])>) -> Vec<u8> {
    entries.sort_unstable();
    let mut bytes = Vec::with_capacity(HEADER + entries.len() * RECORD);
    bytes.extend_from_slice(MAGIC);
    bytes.extend_from_slice(identity);
    for (key, name) in entries {
        bytes.extend_from_slice(&key);
        bytes.extend_from_slice(&name);
    }
    bytes
}

/// Writes `bytes` to a temporary name beside `path`, renamed over it when
/// whole: the file under `path` is always a whole one. Mid-play flushes skip
/// `sync_data()` by default to avoid multi-second NVMe hitches while driving
/// (VODKA #4993); set `CINDER_MANIFEST_SYNC_MIDPLAY=1` to force fsync.
fn write_whole(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let sync = cinder_core::switch::on("CINDER_MANIFEST_SYNC_MIDPLAY");
    let tmp = path.with_file_name(format!("warm-manifest-v1.{}.tmp", std::process::id()));
    let written = File::create(&tmp)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            if sync { file.sync_data()?; }
            Ok(())
        })
        .and_then(|()| std::fs::rename(&tmp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

/// 32 lower-case hex digits as 16 bytes; `None` for anything else.
fn hex16(text: &str) -> Option<[u8; 16]> {
    let digits = text.as_bytes();
    if digits.len() != 32 {
        return None;
    }
    let nibble = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    };
    let mut bytes = [0u8; 16];
    for (byte, pair) in bytes.iter_mut().zip(digits.chunks_exact(2)) {
        *byte = (nibble(pair[0])? << 4) | nibble(pair[1])?;
    }
    Some(bytes)
}

fn to_hex(bytes: &[u8; 16]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::with_capacity(32), |mut text, b| {
        let _ = write!(text, "{b:02x}");
        text
    })
}

/// What a blob's name follows from, beyond the title pipeline's key.
#[derive(Clone)]
struct Parts {
    /// The blobs' folder (adapter, driver and PIX mode, or vkd3d-proton's host).
    dir: Vec<u8>,
    /// The executable's hash: the translator, the host's description of a
    /// pipeline and every other compiled part.
    exe: [u8; 32],
    /// The translation's settings ([`translation_settings`]); its sources
    /// are in [`Parts::exe`].
    translation: [u8; 32],
    diagnostics: bool,
    /// The shader replacements (`crate::shader_replace::identity`).
    replacements: [u8; 32],
    /// The NVIDIA driver's version and whether the GPU is a Blackwell
    /// (they choose a replacement's variant), and whether it is RDNA 3
    /// (which gates `CINDER_RDNA3_WIRE_NO_CONSERVATIVE=rdna3|auto`).
    driver: Option<u32>,
    blackwell: bool,
    rdna3: bool,
    /// What the static samplers' places in a name are this run
    /// (`super::samplers::identity`): the list's, none, or this run's own.
    samplers: &'static [u8],
    /// The loaded D3D12 runtime's modules: path, size and time.
    modules: [Vec<u8>; 2],
    /// The `CINDER_` and `VKD3D_` variables that may change a description.
    env: Vec<(Vec<u8>, Vec<u8>)>,
}

impl Parts {
    fn identity(&self) -> [u8; IDENTITY] {
        let mut hash = blake3::Hasher::new();
        let mut part = |bytes: &[u8]| {
            hash.update(&(bytes.len() as u64).to_le_bytes());
            hash.update(bytes);
        };
        part(VERSION);
        part(&self.dir);
        part(&self.exe);
        part(&self.translation);
        part(&[u8::from(self.diagnostics)]);
        part(&self.replacements);
        let mut driver = vec![u8::from(self.driver.is_some())];
        driver.extend_from_slice(&self.driver.unwrap_or(0).to_le_bytes());
        driver.push(u8::from(self.blackwell));
        driver.push(u8::from(self.rdna3));
        part(&driver);
        part(self.samplers);
        for module in &self.modules {
            part(module);
        }
        part(&(self.env.len() as u64).to_le_bytes());
        for (key, value) in &self.env {
            part(key);
            part(value);
        }
        *hash.finalize().as_bytes()
    }
}

/// This run's identity, `None` (no manifest) if the executable cannot be read.
fn parts_now(dir: &Path) -> Option<Parts> {
    let exe = match exe_hash() {
        Ok(exe) => exe,
        Err(e) => {
            tracing::warn!(error = %e, "pipeline warm manifest: off, the executable cannot be read");
            return None;
        }
    };
    let host = crate::host::host();
    Some(Parts {
        dir: dir.as_os_str().as_encoded_bytes().to_vec(),
        exe,
        translation: translation_settings(),
        diagnostics: cfg!(feature = "diagnostics"),
        replacements: crate::shader_replace::identity(),
        driver: host.and_then(|h| h.nvidia_driver_version()),
        blackwell: host.is_some_and(|h| h.is_nvidia_blackwell()),
        rdna3: cinder_shader::emit::host_is_rdna3(),
        // After the host is made: its device primes the samplers.
        samplers: super::samplers::identity(),
        modules: [module("d3d12.dll"), module("D3D12Core.dll")],
        env: blob_env(std::env::vars_os()),
    })
}

/// The settings a translation runs with, delegated directly to
/// [`crate::shader_cache::hash_translation_settings`] so the warm manifest and
/// shader cache keys can never drift apart. The translator's sources and
/// `shader_cache.rs` itself are already covered by [`Parts::exe`].
fn translation_settings() -> [u8; 32] {
    translation_settings_for(cinder_shader::emit::host_float_bits())
}

/// [`translation_settings`], with the host's float bits given so a test can
/// prove they change the identity and match `shader_cache` byte-for-byte.
fn translation_settings_for(float_bits: u32) -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    crate::shader_cache::hash_translation_settings(&mut hash, float_bits);
    *hash.finalize().as_bytes()
}

fn exe_hash() -> io::Result<[u8; 32]> {
    let file = File::open(std::env::current_exe()?)?;
    let mut hash = blake3::Hasher::new();
    hash.update_reader(file)?;
    Ok(*hash.finalize().as_bytes())
}

/// The loaded module `name`: its path and the bytes of its file, or that it
/// is not loaded.
fn module(name: &str) -> Vec<u8> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW};
    const ROOM: usize = 32_768;
    let mut out = name.as_bytes().to_vec();
    let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    // SAFETY: a terminated name; no reference is taken.
    let handle = unsafe { GetModuleHandleW(wide.as_ptr()) };
    if handle.is_null() {
        out.extend_from_slice(b": not loaded");
        return out;
    }
    let mut path = vec![0u16; ROOM];
    // SAFETY: a module's handle and a buffer of the length given.
    let length = unsafe { GetModuleFileNameW(handle, path.as_mut_ptr(), ROOM as u32) } as usize;
    // The whole buffer: a path cut short.
    let Some(path) = path.get(..length).filter(|p| !p.is_empty() && p.len() < ROOM) else {
        out.extend_from_slice(b": no path");
        return out;
    };
    let path = PathBuf::from(OsString::from_wide(path));
    out.extend_from_slice(b": ");
    out.extend_from_slice(path.as_os_str().as_encoded_bytes());
    match module_bytes(&path) {
        Ok(identity) => {
            out.push(1);
            out.extend_from_slice(&identity);
        }
        Err(e) => {
            out.push(0);
            out.extend_from_slice(format!(" unreadable {:?}", e.kind()).as_bytes());
        }
    }
    out
}

/// The bytes of the file at `path`, hashed: a replaced module changes this
/// even when its size and modification time are put back.
fn module_bytes(path: &Path) -> std::io::Result<[u8; 32]> {
    let mut file = File::open(path)?;
    let mut hash = blake3::Hasher::new();
    hash.update_reader(&mut file)?;
    Ok(*hash.finalize().as_bytes())
}

/// Whether the variable `key` may change what a pipeline is described as.
fn affects_blobs(key: &OsStr) -> bool {
    let key = key.to_string_lossy().to_ascii_uppercase();
    (key.starts_with("CINDER_") || key.starts_with("VKD3D_") || key == "LARP_MESH_LINK")
        && !RUNTIME_ONLY.contains(&key.as_str())
        && !PLACES.contains(&key.as_str())
        && !RUNTIME_ONLY_PREFIXES.iter().any(|prefix| key.starts_with(prefix))
}

/// Match shader_cache's effective process layout in both places where the
/// manifest records it. Preserve the default (absent) and canonical "1"
/// encodings. All other translator switches still hash their original bytes.
fn switch_value(name: &str, (dense, words): (bool, bool), raw: Option<OsString>) -> Option<OsString> {
    match name {
        // Replacement selection affects warm descriptions. Off and
        // unspecified retain their previous absent encoding.
        "CINDER_GATHER_ADDRESS" | "CINDER_CHROMATIC_ABERRATION" =>
            (!cinder_shader::emit::default_on_translation(name, raw.as_deref())).then(|| "0".into()),
        "CINDER_PLACE_VALUES" => cinder_shader::emit::placement_requested(raw.as_deref()).then(|| "1".into()),
        "CINDER_MESH_ONCE" | "CINDER_ROW_GROUPS" | "CINDER_COALESCE_RAW_STORES"
        | "CINDER_SMH_OPT" | "CINDER_RDNA_OPT" =>
            (cinder_core::switch::asked_in(name, raw.as_deref()) == Some(true)).then(|| "1".into()),
        "CINDER_USER_DATA_DENSE" => dense.then(|| "1".into()),
        "CINDER_USER_TABLE_WORDS" => words.then(|| "1".into()),
        _ => raw,
    }
}

/// Those of `vars` that [`affects_blobs`], sorted by name and value.
fn blob_env(vars: impl Iterator<Item = (OsString, OsString)>) -> Vec<(Vec<u8>, Vec<u8>)> {
    blob_env_for(vars, cinder_shader::emit::user_data_layout())
}

fn blob_env_for(
    vars: impl Iterator<Item = (OsString, OsString)>,
    layout: (bool, bool),
) -> Vec<(Vec<u8>, Vec<u8>)> {
    let mut env: Vec<_> = vars
        .filter(|(key, _)| affects_blobs(key))
        .filter_map(|(key, value)| {
            let name = key.to_string_lossy().to_ascii_uppercase();
            let value = switch_value(&name, layout, Some(value))?;
            let value = match (name.as_str(), value.to_str()) {
                ("CINDER_NATIVE_SHADERS", Some(list)) => {
                    crate::shader_replace::native_hashes(list).join(" ").into_bytes()
                }
                _ => value.as_encoded_bytes().to_vec(),
            };
            Some((key.as_encoded_bytes().to_vec(), value))
        })
        .collect();
    env.sort();
    env
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts() -> Parts {
        Parts {
            dir: b"C:/cache/pipelines/blobs-windows-v1-x".to_vec(),
            exe: [1; 32],
            translation: [2; 32],
            diagnostics: false,
            replacements: [3; 32],
            driver: Some(61664),
            blackwell: false,
            rdna3: false,
            samplers: b"title places",
            modules: [b"d3d12.dll: C:/w/d3d12.dll".to_vec(), b"D3D12Core.dll: not loaded".to_vec()],
            env: vec![(b"CINDER_X".to_vec(), b"1".to_vec())],
        }
    }

    #[test]
    fn a_host_float_mode_changes_the_translation_identity() {
        // `shader_cache::build` hashes the same bits; a warm entry made under
        // one mode must not be reused under another.
        assert_ne!(translation_settings_for(0), translation_settings_for(1));
        assert_ne!(translation_settings_for(1), translation_settings_for(0b111));
        assert_eq!(translation_settings_for(0b101), translation_settings_for(0b101));
    }

    #[test]
    fn translation_settings_matches_shader_cache_byte_for_byte() {
        for float_bits in [0u32, 1, 0b101] {
            let mut expected = blake3::Hasher::new();
            crate::shader_cache::hash_translation_settings(&mut expected, float_bits);
            assert_eq!(
                translation_settings_for(float_bits),
                *expected.finalize().as_bytes(),
                "float_bits={float_bits:#x}"
            );
        }
    }

    #[test]
    fn a_module_is_identified_by_its_bytes() {
        // A replaced module with the same size and time must change this.
        let dir = std::env::temp_dir().join(format!("cinder-module-bytes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("module.dll");
        std::fs::write(&path, b"abcd").unwrap();
        let first = module_bytes(&path).unwrap();
        let before = std::fs::metadata(&path).unwrap();
        std::fs::write(&path, b"abce").unwrap();
        // The point of the test: the bytes change, the size and the time do
        // not, so the old path/size/mtime identity would not see it.
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(before.modified().unwrap())
            .unwrap();
        let after = std::fs::metadata(&path).unwrap();
        assert_eq!(after.len(), before.len());
        assert_eq!(after.modified().unwrap(), before.modified().unwrap());
        let second = module_bytes(&path).unwrap();
        assert_ne!(first, second);
        std::fs::write(&path, b"abcd").unwrap();
        assert_eq!(first, module_bytes(&path).unwrap());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn every_part_changes_the_identity() {
        type Flip = fn(&mut Parts);
        let flips: [(&str, Flip); 15] = [
            ("dir", |p| p.dir.push(b'2')),
            ("exe", |p| p.exe[31] ^= 1),
            ("translation settings", |p| p.translation[0] ^= 1),
            ("diagnostics", |p| p.diagnostics = true),
            ("replacements", |p| p.replacements[5] ^= 1),
            ("driver version", |p| p.driver = Some(61665)),
            ("driver unknown", |p| p.driver = None),
            ("blackwell", |p| p.blackwell = true),
            // The static samplers' places: a refused list, or no order kept.
            ("samplers refused", |p| p.samplers = b"this run's places"),
            ("samplers unordered", |p| p.samplers = b"unordered"),
            ("d3d12", |p| p.modules[0].push(b'!')),
            ("d3d12core", |p| p.modules[1] = b"D3D12Core.dll: C:/w/D3D12Core.dll".to_vec()),
            ("env value", |p| p.env[0].1 = b"2".to_vec()),
            ("env added", |p| p.env.push((b"VKD3D_CONFIG".to_vec(), b"fault".to_vec()))),
            // Length prefixes: moving a byte between parts is a change.
            ("env split", |p| p.env[0] = (b"CINDER_X1".to_vec(), Vec::new())),
        ];
        let base = parts().identity();
        assert_eq!(base, parts().identity(), "deterministic");
        let mut seen = std::collections::HashSet::from([base]);
        for (name, flip) in flips {
            let mut p = parts();
            flip(&mut p);
            assert!(seen.insert(p.identity()), "{name} did not change the identity");
        }
    }

    /// The switch changes the linked stage code a blob is named by, and a manifest
    /// entry passes a pipeline over before that name is computed again (`vodka-rdna #501`).
    #[test]
    fn switching_the_mesh_link_rejects_a_stale_warm_manifest() {
        for key in ["CINDER_MESH_LINK", "LARP_MESH_LINK"] {
            let identity = |value: Option<&str>| {
                let mut p = parts();
                p.env = blob_env(
                    value
                        .map(|v| (OsString::from(key), OsString::from(v)))
                        .into_iter(),
                );
                p.identity()
            };
            let linked = encode(&identity(None), vec![(name(1), name(2))]);
            assert!(decode(&linked, &identity(None)).is_some());
            assert!(decode(&linked, &identity(Some("0"))).is_none());
            let unlinked = encode(&identity(Some("0")), vec![(name(1), name(2))]);
            assert!(decode(&unlinked, &identity(None)).is_none());
        }
    }

    #[test]
    fn world_residency_cap_does_not_truncate_late_manifest_entries() {
        let identity = parts().identity();
        let mut entries = Entries::new();
        for n in 0..1100u128 {
            assert!(described_into(&mut entries, &format!("{n:032x}"), Some(&format!("{:032x}", n+1)), false));
        }
        let bytes = encode(&identity, entries.iter().map(|(&k, &v)| (k, v)).collect());
        assert_eq!(decode(&bytes, &identity).unwrap(), entries);
        assert!(!affects_blobs(OsStr::new("CINDER_DSP_DIAG")));
    }

    #[test]
    fn retail_runtime_switches_reuse_existing_manifest_entries() {
        let base = parts();
        let bytes = encode(&base.identity(), vec![(name(1), name(2))]);
        for key in [
            "CINDER_FG_CAR_POSTS",
            "CINDER_FG_CAR_BOB",
            "CINDER_MESH_COUNT_BOUND",
            "CINDER_CLIP_JITTER",
            "CINDER_WATER_CLOCK",
            "CINDER_WHEEL_GUARD",
            "CINDER_DIRT_GUARD",
            "CINDER_NULL_RCX_GUARD",
            "CINDER_D3D12_BIT35_GUARD",
            "CINDER_AMDX64_BIT35_GUARD",
            "CINDER_AUDIO_RING_BLOCKS",
            "CINDER_JOB_WORKER_CAP",
            "CINDER_POOL_FLOOR_TRIM_MB",
            "CINDER_BACKGROUND_FPS",
            "CINDER_NODE_WAIT_S",
            "CINDER_CAR_LISTENER",
        ] {
            assert!(RUNTIME_ONLY.contains(&key));
            assert!(affects_blobs(OsStr::new(&format!("{key}_OTHER"))));
            for value in ["0", "1", "auto", "4", "8", "12", "4+2", "30", "60", "640", "invalid"] {
                let mut play = base.clone();
                play.env.extend(blob_env([(OsString::from(key), OsString::from(value))].into_iter()));
                let entries = decode(&bytes, &play.identity()).expect("runtime change invalidated manifest");
                assert_eq!(entries.get(&name(1)), Some(&name(2)), "{key}={value}");
            }
        }
    }

    #[test]
    fn near_protection_and_worker_limits_do_not_change_preload_identity() {
        let base = parts();
        let bytes = encode(&base.identity(), vec![(name(1), name(2))]);
        assert!(RUNTIME_ONLY.contains(&"CINDER_NEAR_TEXTURE_PROTECT"));
        for key in ["CINDER_NEAR_TEXTURE_PROTECT", "CINDER_PRELOAD_THREADS"] {
            for value in ["0", "1", "3", "8", "invalid"] {
                let mut play = base.clone();
                play.env.extend(blob_env([(OsString::from(key), OsString::from(value))].into_iter()));
                let entries = decode(&bytes, &play.identity()).expect("runtime change invalidated manifest");
                assert_eq!(entries.get(&name(1)), Some(&name(2)));
            }
        }
    }

    #[test]
    fn item29_runtime_switches_reuse_existing_manifest_entries() {
        let base = parts();
        let bytes = encode(&base.identity(), vec![(name(1), name(2))]);
        for key in ["CINDER_TEXTURE_ROOM", "CINDER_EMPTY_READS", "CINDER_FG_EVEN_STEPS", "CINDER_STREAM_OUTPUT_DETAIL"] {
            assert!(RUNTIME_ONLY.contains(&key));
            for value in ["0", "1", "auto"] {
                let mut play = base.clone();
                play.env.extend(blob_env([(OsString::from(key), OsString::from(value))].into_iter()));
                let entries = decode(&bytes, &play.identity()).expect("runtime change invalidated manifest");
                assert_eq!(entries.get(&name(1)), Some(&name(2)), "{key}={value}");
            }
        }
    }

    #[test]
    fn runtime_repairs_leave_warm_entries_intact_by_exact_name() {
        for key in [
            "CINDER_LAMP_DISPATCH_PARTS",
            "CINDER_BOUND_TABLE_ROWS",
            "CINDER_COPY_SIGNAL_RETRY",
            "CINDER_TEXTURE_OVERLAPS",
            "CINDER_COMPUTE_PAGES",
            "CINDER_POOL_MARKS",
            "CINDER_SPATIAL_FORM_FACTOR",
            "CINDER_JOB_WAKE_REPAIR",
            "CINDER_COPIES_APART",
            "CINDER_COPY_LINGER",
            "CINDER_PHOTO_COPY_BRACKET",
        ] {
            assert!(RUNTIME_ONLY.contains(&key));
            assert!(!affects_blobs(OsStr::new(key)));
            assert!(affects_blobs(OsStr::new(&format!("{key}_OTHER"))));
        }
    }

    #[test]
    fn the_environment_leaves_out_runtime_knobs() {
        let vars = [
            "CINDER_PRELOAD", "CINDER_PRELOAD_FLUSH_S", "CINDER_KEEP_GRAPHICS_PIPELINES", "CINDER_KEEP_DRAWN_PIPELINES",
            "CINDER_KEEP_WORLD_LOAD", "CINDER_QUAD_PREWARM", "CINDER_QUAD_VARIANT_WAIT", "CINDER_PIPELINE_BLOBS_MEMORY_MB",
            "CINDER_PIPELINE_WAIT_MS", "CINDER_PIPELINE_HOLD_PRIORITY", "CINDER_WORKER_STACK_MB", "CINDER_LOG",
            "CINDER_LOG_FILE", "CINDER_CARD_TIMES", "CINDER_WARM_MANIFEST", "cinder_log", "PATH", "CINDERX",
            "CINDER_SHADER_REPLACE", "VKD3D_CONFIG", "CINDER_PRELOADX", "Cinder_Pipeline_Blobs",
        ];
        let env = blob_env(vars.iter().rev().map(|k| (OsString::from(k), OsString::from("v"))));
        let names: Vec<&[u8]> = env.iter().map(|(k, _)| k.as_slice()).collect();
        assert_eq!(names, [&b"CINDER_PRELOADX"[..], b"CINDER_SHADER_REPLACE", b"Cinder_Pipeline_Blobs", b"VKD3D_CONFIG"]);
    }

    #[test]
    fn fog_size_and_stick_guard_do_not_split_the_warm_manifest() {
        let base = parts();
        for (key, value) in [
            ("CINDER_REDUCED_FOG_RESOLUTION", "1"),
            ("cinder_reduced_fog_resolution", "0"),
            ("CINDER_DS_TOUCHPAD", "guarded"),
        ] {
            let mut play = base.clone();
            play.env.extend(blob_env([(key.into(), value.into())].into_iter()));
            assert_eq!(play.identity(), base.identity());
        }
        assert!(affects_blobs(OsStr::new("CINDER_REDUCED_FOG_RESOLUTION_EXTRA")));
    }

    #[test]
    fn changing_tracy_settings_reuses_the_warm_manifest() {
        let base = parts();
        let bytes = encode(&base.identity(), vec![(name(1), name(2))]);
        for (key, value) in [("CINDER_TRACY_FINE", "1"), ("CINDER_TRACY_WAIT", "10")] {
            let mut recording = base.clone();
            recording.env.extend(blob_env([(OsString::from(key), OsString::from(value))].into_iter()));
            let entries = decode(&bytes, &recording.identity())
                .unwrap_or_else(|| panic!("{key} invalidated the manifest"));
            assert_eq!(entries.get(&name(1)), Some(&name(2)));
        }
    }

    #[test]
    fn launcher_runtime_changes_keep_entries_but_description_inputs_do_not() {
        let base = parts();
        let bytes = encode(&base.identity(), vec![(name(1), name(2))]);
        let mut play = base.clone();
        play.env.extend(blob_env(
            [
                ("CINDER_CONTROLS", "mnk"),
                ("CINDER_PROMPTS", "keys"),
                ("CINDER_MAP_MOUSE", "wheel"),
                ("CINDER_HIDE_PIPELINE_BANNER", "1"),
                ("CINDER_WAIT_SPIN_US", "50"),
                ("CINDER_ONE_QUEUE", "1"),
                ("CINDER_PACK_COPIES", "0"),
                ("CINDER_PIPELINE_CACHE_DIR", "C:/cache/pipelines"),
            ]
            .into_iter()
            .map(|(k, v)| (k.into(), v.into())),
        ));
        assert_eq!(decode(&bytes, &play.identity()).unwrap()[&name(1)], name(2));
        // An actual move still changes Parts::dir, including the driver scope.
        play.dir.push(b'2');
        assert!(decode(&bytes, &play.identity()).is_none());
        for key in [
            "CINDER_NATIVE_SHADERS", "CINDER_VIEW_HEAP", "CINDER_D16_DEPTH_BIAS",
            "CINDER_HOST_FLOAT", "CINDER_NO_LIVE_QUADS", "CINDER_CONTROLS_NEW",
            "CINDER_PIPELINE_CACHE_DIR_EXTRA", "VKD3D_CONFIG",
        ] {
            let mut changed = base.clone();
            changed.env.extend(blob_env([(key.into(), "1".into())].into_iter()));
            assert!(decode(&bytes, &changed.identity()).is_none(), "{key}");
        }
    }

    #[test]
    fn warm_layout_matches_the_shader_cache_effective_switches() {
        let inputs = |dense: Option<&str>, words: Option<&str>| {
            let layout = cinder_shader::emit::user_data_layout_in(dense.map(OsStr::new), words.map(OsStr::new));
            let raw = [("CINDER_USER_DATA_DENSE", dense), ("CINDER_USER_TABLE_WORDS", words)];
            let switches = raw.map(|(k, v)| switch_value(k, layout, v.map(OsString::from)));
            let vars = raw.into_iter().filter_map(|(k, v)| Some((k.into(), v?.into())));
            (switches, blob_env_for(vars, layout))
        };
        let default = inputs(None, None);
        let dense = inputs(Some("1"), None);
        let words = inputs(Some("1"), Some("1"));
        assert_eq!(default, inputs(Some("off"), Some("1")));
        assert_eq!(dense, inputs(Some("yes"), Some("0")));
        assert_eq!(words, inputs(Some("true"), Some("on")));
        assert_ne!(dense, default);
        assert_ne!(words, dense);
        assert_ne!(words, default);
    }

    #[test]
    fn native_exclusions_are_a_case_sensitive_set_in_both_manifest_inputs() {
        let identity = |list: &str| {
            let mut p = parts();
            p.env = blob_env([("CINDER_NATIVE_SHADERS".into(), list.into())].into_iter());
            p.identity()
        };
        let base = identity("0123456789abcdef aabbccddeeff0011");
        assert_eq!(base, identity(" aabbccddeeff0011\t0123456789abcdef  aabbccddeeff0011 "));
        assert_ne!(base, identity("0123456789abcdef"));
        assert_ne!(base, identity("0123456789abcdef AABBCCDDEEFF0011"));
        assert_ne!(base, identity("0123456789abcdefaabbccddeeff0011"));
    }

    #[test]
    fn a_pack_change_rechecks_descriptions_but_only_changed_code_renames_a_blob() {
        let old = parts();
        let mut new = old.clone();
        new.replacements[0] ^= 1;
        let blob = |code: &[u8]| super::super::blobs::name("graphics", b"root", &[b"vs", code], "state");
        let original = blob(b"ps");
        let bytes = encode(&old.identity(), vec![(name(1), hex16(&original).unwrap())]);
        assert!(decode(&bytes, &new.identity()).is_none());
        assert_eq!(warm_decision(Mode::On, true, false, true), Warm::Normal);
        assert_eq!(blob(b"ps"), original);
        assert_ne!(blob(b"replacement"), original);
    }

    #[test]
    fn launcher_preload_and_play_share_priority_independent_identity() {
        let identity = |env: &[(&str, &str)]| {
            let mut p = parts();
            p.env = blob_env(env.iter().map(|&(k, v)| (OsString::from(k), OsString::from(v))));
            p.identity()
        };
        let preload = identity(&[("CINDER_PRELOAD", "1")]);
        assert_eq!(preload, identity(&[]));
        for mode in ["on", "off", "ab"] {
            for level in ["1", "2"] {
                assert_eq!(preload, identity(&[
                    ("CINDER_PRELOAD_SAFE_ENTRY", "1"),
                    ("CINDER_OPT_RECORD_PRIORITY", mode),
                    ("CINDER_RECORD_PRIORITY_LEVEL", level),
                ]));
            }
        }
        assert_ne!(preload, identity(&[("CINDER_SHADER_REPLACE", "1")]));
    }

    /// The stall, stack-dump and watchdog switches only change what a run
    /// reports or whether the title's watchdog may end it, so turning one on
    /// for a diagnostic run keeps the normal run's manifest, and the other
    /// way round. A description input still changes the identity.
    #[test]
    fn diagnostic_switches_keep_the_warm_manifest() {
        let with = |extra: Option<(&str, &str)>| {
            let mut p = parts();
            let vars = [("CINDER_SHADER_REPLACE", "1")].into_iter().chain(extra);
            p.env = blob_env(vars.map(|(k, v)| (OsString::from(k), OsString::from(v))));
            p.identity()
        };
        let base = with(None);
        for (key, value) in [
            ("CINDER_STALL_S", "20"),
            ("CINDER_D3D12_DRED", "1"),
            ("CINDER_LARGE_PAGES", "1"),
            ("CINDER_PAUSE_MENU", "1"),
            ("CINDER_PHYSICAL_KEYS", "1"),
            ("CINDER_STALL_S", "0"),
            ("CINDER_STACKS", "10,60"),
            ("CINDER_STACKS_AT_KILL", "1"),
            ("CINDER_TITLE_WATCHDOG", "0"),
            ("CINDER_OPT_SUBRENDER_TLS_CACHE", "0"),
            ("CINDER_OPT_SUBRENDER_TLS_CACHE", "1"),
            ("CINDER_RECORD_PRIORITY_LEVEL", "1"),
            ("CINDER_RECORD_PRIORITY_LEVEL", "2"),
            ("CINDER_COPY_ENHANCED_BARRIER", "0"),
            ("CINDER_COPY_ENHANCED_BARRIER", "1"),
            ("CINDER_OPT_RT_UPDATE_CACHE", "0"),
            ("CINDER_OPT_RT_UPDATE_CACHE", "1"),
            ("CINDER_STAGING_GPU_UPLOAD", "0"),
            ("CINDER_STAGING_GPU_UPLOAD", "1"),
            ("CINDER_XMEM_REJECT_SMALL_2M", "1"),
            ("CINDER_REMAP_READ_BACKOFF", "1"),
            ("CINDER_RECORD_GUARD", "1"),
            ("CINDER_TEX_BLOCK_MB", "32"),
            ("CINDER_RT_COMPACT_PREBUILT", "1"),
            ("CINDER_GPU_POOLS", "auto"),
            ("CINDER_SUN_ATLAS", "1"),
            ("CINDER_RT_REFLECTIONS", "0"),
            ("CINDER_RT_LIGHTING", "0"),
            ("CINDER_RT_SHADOWS", "0"),
            ("CINDER_ALIAS_TILED_AMD", "1"),
            ("CINDER_ALIAS_OVERLAP_LIMIT", "4"),
            ("CINDER_LIGHT_TRACE", "1"),
            ("CINDER_LIGHT_TEST", "bvh-high"),
            ("CINDER_MESH_FENCE", "0"),
            ("CINDER_DSP_FMA", "0"),
            ("CINDER_VEHICLE_SEARCH_GUARD", "0"),
            ("CINDER_PAD_TAPS", "0"),
            ("CINDER_PAD_RECONNECT_GRACE_MS", "20000"),
            ("CINDER_DS_BT_HAPTICS_BUFFER", "64"),
        ] {
            assert_eq!(with(Some((key, value))), base, "{key}={value} changed the identity");
        }
        assert_ne!(with(Some(("CINDER_RESOLUTION", "3840x2160"))), base);
        assert_ne!(with(Some(("CINDER_RDNA3_WIRE_NO_CONSERVATIVE", "rdna3"))), base);
        assert_ne!(with(Some(("CINDER_RDNA3_LOD_CROSSFADE", "dissolve"))), base);
        assert!(affects_blobs(OsStr::new("CINDER_RDNA3_WIRE_NO_CONSERVATIVE")));
        assert!(affects_blobs(OsStr::new("CINDER_RDNA3_LOD_CROSSFADE")));
        assert!(affects_blobs(OsStr::new("CINDER_CABLE_AA")));
        let mut rdna3_parts = parts();
        rdna3_parts.rdna3 = true;
        assert_ne!(rdna3_parts.identity(), parts().identity());
    }

    #[test]
    fn translation_passes_invalidate_both_process_keys() {
        const CHILD: &str = "TEST_CINDER_TRANSLATION_PASSES";
        const NAMES: [&str; 3] = ["CINDER_MESH_ONCE", "CINDER_ROW_GROUPS", "CINDER_COALESCE_RAW_STORES"];
        if let Ok(mode) = std::env::var(CHILD) {
            use cinder_shader::emit;
            emit::set_host_amd(true);
            let decisions = [emit::mesh_outputs_once(), emit::row_groups(), emit::coalesce_raw_stores()];
            assert_eq!(decisions, NAMES.map(|name| mode == name));
            let mut p = parts();
            p.translation = translation_settings();
            p.env = blob_env(std::env::vars_os().filter(|(k, _)| NAMES.iter().any(|&n| k == n)));
            println!("pass-keys {:?} | {:?}", crate::shader_cache::test_build_identity(), p.identity());
            return;
        }
        let run = |mode: &str, setting: &str| {
            let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
            cmd.args(["translation_passes_invalidate_both_process_keys", "--nocapture"]).env(CHILD, mode);
            for name in NAMES {
                cmd.env_remove(name);
                if name == mode || mode == "off" {
                    cmd.env(name, setting);
                }
            }
            let out = cmd.output().unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            let log = String::from_utf8(out.stdout).unwrap();
            let keys = log.lines().find_map(|l| l.strip_prefix("pass-keys ")).unwrap();
            let (shader, warm) = keys.split_once(" | ").unwrap();
            (shader.to_owned(), warm.to_owned())
        };
        let default = run("unset", "");
        assert_eq!(default, run("off", "0"));
        for name in NAMES {
            assert!(cinder_shader::SWITCHES.contains(&name));
            assert!(affects_blobs(OsStr::new(name)));
            let enabled = run(name, "1");
            assert_ne!(enabled.0, default.0);
            assert_ne!(enabled.1, default.1);
            assert_eq!(enabled, run(name, "on"));
        }
    }

    #[test]
    fn default_on_translations_invalidate_both_process_keys() {
        const CHILD: &str = "TEST_CINDER_DEFAULT_ON_TRANSLATIONS";
        const NAMES: [&str; 2] = ["CINDER_GATHER_ADDRESS", "CINDER_CHROMATIC_ABERRATION"];
        if let Ok(disabled) = std::env::var(CHILD) {
            use cinder_shader::emit;
            let decisions = [emit::gather_address(), emit::chromatic_aberration()];
            assert_eq!(decisions, NAMES.map(|name| name != disabled));
            let mut p = parts();
            p.translation = translation_settings();
            p.env = blob_env(std::env::vars_os().filter(|(k, _)| NAMES.iter().any(|&n| k == n)));
            println!("default-keys {:?} | {:?}", crate::shader_cache::test_build_identity(), p.identity());
            return;
        }
        let run = |disabled: &str, setting: &str| {
            let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
            cmd.args(["default_on_translations_invalidate_both_process_keys", "--nocapture"])
                .env(CHILD, disabled);
            for name in NAMES {
                cmd.env_remove(name);
                if name == disabled || disabled == "none" {
                    cmd.env(name, setting);
                }
            }
            let out = cmd.output().unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            let log = String::from_utf8(out.stdout).unwrap();
            let keys = log.lines().find_map(|l| l.strip_prefix("default-keys ")).unwrap();
            let (shader, warm) = keys.split_once(" | ").unwrap();
            (shader.to_owned(), warm.to_owned())
        };
        let default = run("unset", "");
        for setting in ["1", "on", "invalid"] {
            assert_eq!(default, run("none", setting));
        }
        let mut seen = vec![default];
        for name in NAMES {
            assert!(cinder_shader::SWITCHES.contains(&name));
            assert!(affects_blobs(OsStr::new(name)));
            let off = run(name, "0");
            assert_eq!(off, run(name, " OFF "));
            for other in &seen {
                assert_ne!(off.0, other.0);
                assert_ne!(off.1, other.1);
            }
            seen.push(off);
        }
    }

    #[test]
    fn place_values_process_keys_match_the_effective_amd_decision() {
        const CHILD: &str = "TEST_CINDER_PLACEMENT_CACHE";
        if let Ok(mode) = std::env::var(CHILD) {
            use cinder_shader::emit;
            crate::descriptor::host::probe_view_limit();
            emit::set_host_amd(true);
            let enabled = emit::shader_opt() & emit::OPT_PLACE_VALUES != 0;
            assert_eq!(enabled, mode == "on");
            let mut p = parts();
            p.translation = translation_settings();
            p.env = blob_env(std::env::vars_os().filter(|(k, _)| k == "CINDER_PLACE_VALUES"));
            let mut cache = blake3::Hasher::new();
            crate::shader_cache::hash_translation_settings(&mut cache, emit::host_float_bits());
            assert_eq!(cache.finalize().as_bytes(), &p.translation);
            let hex = |v: &[u8]| v.iter().map(|b| format!("{b:02x}")).collect::<String>();
            println!(
                "placement-keys {} {}",
                hex(&crate::shader_cache::test_build_identity()),
                hex(&p.identity())
            );
            return;
        }
        let run = |mode: &str, setting: Option<&str>| {
            let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
            cmd.args([
                "place_values_process_keys_match_the_effective_amd_decision",
                "--nocapture",
            ])
            .env(CHILD, mode)
            .env_remove("CINDER_PLACE_VALUES")
            .env_remove("CINDER_SHADER_OPT")
            .env("LARP_PLACE_VALUES", "1");
            if let Some(value) = setting {
                cmd.env("CINDER_PLACE_VALUES", value);
            }
            let out = cmd.output().unwrap();
            let log = String::from_utf8(out.stdout).unwrap();
            assert!(
                out.status.success(),
                "{log} {}",
                String::from_utf8_lossy(&out.stderr)
            );
            let keys = log
                .lines()
                .find(|l| l.starts_with("placement-keys "))
                .unwrap();
            println!("{mode} {keys}");
            let (translation, warm) = keys
                .trim_start_matches("placement-keys ")
                .split_once(' ')
                .unwrap();
            (translation.to_owned(), warm.to_owned())
        };
        let a = run("default", None);
        let b = run("on", Some("1"));
        assert_ne!(a.0, b.0);
        assert_ne!(a.1, b.1);
        assert_eq!(a, run("off", Some("0")));
    }

    #[test]
    fn place_values_splits_warm_identity_and_round_trips() {
        let key = |value: Option<&str>| {
            let mut p = parts();
            p.env = blob_env_for(
                value
                    .into_iter()
                    .map(|v| ("CINDER_PLACE_VALUES".into(), v.into())),
                (false, false),
            );
            p.identity()
        };
        assert!(cinder_shader::SWITCHES.contains(&"CINDER_PLACE_VALUES"));
        assert!(!RUNTIME_ONLY.contains(&"CINDER_PLACE_VALUES"));
        let a = key(None);
        let b = key(Some("on"));
        assert_ne!(a, b);
        assert_eq!(b, key(Some("1")));
        assert_eq!(a, key(Some("0")));
        assert_eq!(a, key(Some("off")));
    }

    #[test]
    fn amd_pack_switches_canonicalize_off_and_split_warm_identity() {
        let env = |name: &str, value: &str| blob_env_for(std::iter::once((name.into(), value.into())), (false, false));
        for name in ["CINDER_SMH_OPT", "CINDER_RDNA_OPT"] {
            assert!(affects_blobs(OsStr::new(name)));
            assert!(!RUNTIME_ONLY.contains(&name));
            for v in ["0", "off", "false", ""] {
                assert!(env(name, v).is_empty());
            }
            assert_eq!(env(name, "on"), env(name, "1"));
            assert!(!env(name, "1").is_empty());
        }
        assert_ne!(env("CINDER_SMH_OPT", "1"), env("CINDER_RDNA_OPT", "1"));
    }

    /// No runtime knob, by name or prefix, leaves out of the identity a
    /// variable a blob's name follows from: the translator's switches, the
    /// shader replacements, or the blobs' own switch.
    #[test]
    fn runtime_knobs_never_name_a_description_input() {
        let inputs = cinder_shader::SWITCHES.iter().copied().chain(["CINDER_SHADER_REPLACE", "CINDER_PIPELINE_BLOBS", "CINDER_SMH_OPT", "CINDER_RDNA_OPT"]);
        for input in inputs {
            assert!(affects_blobs(OsStr::new(input)), "{input} is left out of the identity");
            assert!(!RUNTIME_ONLY.contains(&input), "{input} is listed as runtime-only");
        }
        for knob in RUNTIME_ONLY {
            assert!(!affects_blobs(OsStr::new(knob)), "{knob}");
        }
        for place in PLACES {
            assert!(!affects_blobs(OsStr::new(place)), "{place}");
        }
        // Whole names only: a longer name that starts with one still counts.
        assert!(affects_blobs(OsStr::new("CINDER_INPUT_SCRIPT_2")));
        assert!(affects_blobs(OsStr::new("CINDER_CAPTURE_WORLD")));
    }

    /// A run with its data, captures and input script somewhere else (as a
    /// test harness or a second install does) keeps the manifest.
    #[test]
    fn moving_cinders_own_folders_reuses_the_warm_manifest() {
        let base = parts();
        let bytes = encode(&base.identity(), vec![(name(1), name(2))]);
        let mut moved = base.clone();
        moved.env.extend(blob_env(
            [
                ("CINDER_DATA_DIR", "D:\\runs\\a\\data"),
                ("CINDER_CAPTURE", "\"D:\\runs\\a\\cap\""),
                ("CINDER_INPUT_SCRIPT", "0:A;3:A"),
                ("CINDER_DLSS_PATH", "D:\\dlss"),
            ]
            .into_iter()
            .map(|(k, v)| (OsString::from(k), OsString::from(v))),
        ));
        let entries = decode(&bytes, &moved.identity()).expect("a folder invalidated the manifest");
        assert_eq!(entries.get(&name(1)), Some(&name(2)));
        // A shader replacement folder still does.
        let mut replaced = base.clone();
        replaced.env.extend(blob_env([(OsString::from("CINDER_SHADER_REPLACE"), OsString::from("D:\\r"))].into_iter()));
        assert!(decode(&bytes, &replaced.identity()).is_none());
    }

    fn name(n: u8) -> [u8; 16] {
        [n; 16]
    }

    #[test]
    fn the_file_round_trips_and_reads_safely() {
        let identity = [7u8; IDENTITY];
        let entries = vec![(name(1), name(2)), (name(3), name(4)), (name(5), name(6))];
        let bytes = encode(&identity, entries.clone());
        assert_eq!(bytes.len(), HEADER + 3 * RECORD);
        let expected: Entries = entries.iter().copied().collect();
        assert_eq!(decode(&bytes, &identity), Some(expected.clone()));
        // Sorted: one content is one file.
        assert_eq!(bytes, encode(&identity, entries.iter().rev().copied().collect()));

        // A torn last record is left out.
        let mut torn = bytes.clone();
        torn.extend_from_slice(&[9; RECORD - 1]);
        assert_eq!(decode(&torn, &identity), Some(expected.clone()));

        // Another build's, another format's, or no manifest at all.
        assert_eq!(decode(&bytes, &[8u8; IDENTITY]), None);
        let mut magic = bytes.clone();
        magic[0] ^= 1;
        assert_eq!(decode(&magic, &identity), None);
        assert_eq!(decode(&bytes[..HEADER - 1], &identity), None);
        assert_eq!(decode(&bytes[..HEADER], &identity), Some(Entries::new()));

        // Of two records of one key, the later wins.
        let mut twice = bytes.clone();
        twice.extend_from_slice(&name(3));
        twice.extend_from_slice(&name(9));
        assert_eq!(decode(&twice, &identity).unwrap().get(&name(3)), Some(&name(9)));

        // Written whole and read back.
        let nonce = std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_nanos();
        let dir = std::env::temp_dir().join(format!("cinder-manifest-test-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE);
        write_whole(&path, &bytes).unwrap();
        write_whole(&path, &twice).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), twice);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "no temporary file left");
        // A/B/A keeps both identities, never authorizing a cross-build skip.
        let other = identity.map(|x| x ^ 1);
        let second = select_slot(&dir, &other);
        assert_eq!(second, dir.join(ALTERNATE));
        write_whole(&second, &encode(&other, vec![(name(2), name(8))])).unwrap();
        assert_eq!(select_slot(&dir, &identity), path);
        assert_eq!(select_slot(&dir, &other), second);
        assert!(decode(&std::fs::read(&second).unwrap(), &identity).is_none());
        std::fs::write(&path, b"truncated").unwrap();
        assert_eq!(select_slot(&dir, &other), second);
        assert_eq!(select_slot(&dir, &identity), path);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_32_hex_digit_keys_and_names_are_kept() {
        let key = "0123456789abcdef0123456789abcdef";
        let name = "fedcba9876543210fedcba9876543210";
        assert_eq!(hex16(key).map(|b| to_hex(&b)).as_deref(), Some(key));
        let mut entries = Entries::new();
        assert!(note_into(&mut entries, key, name));
        assert!(!note_into(&mut entries, key, name), "the same entry is no change");
        for bad in [
            "",
            "abc",
            "0123456789abcdef0123456789abcde",
            "0123456789abcdef0123456789abcdef0",
            "0123456789ABCDEF0123456789abcdef",
            "0123456789abcdef0123456789abcdeg",
            "0123456789abcdef0123456789abcdé",
        ] {
            assert_eq!(hex16(bad), None, "{bad:?}");
            assert!(!note_into(&mut entries, bad, name));
            assert!(!note_into(&mut entries, key, bad));
        }
        assert_eq!(entries.len(), 1);
        assert_eq!(entries.get(&hex16(key).unwrap()).map(to_hex).as_deref(), Some(name));
    }

    /// A name with this run's own static sampler places (`super::samplers`)
    /// is never kept: the next run would find this run's blob on disk under
    /// it and pass over a pipeline whose name by then is another.
    #[test]
    fn a_name_of_this_runs_own_is_never_kept_and_drops_the_entry() {
        let key = "0123456789abcdef0123456789abcdef";
        let name = "fedcba9876543210fedcba9876543210";
        let later = "00112233445566778899aabbccddeeff";
        let mut entries = Entries::new();
        assert!(!described_into(&mut entries, key, Some(name), true), "nothing to drop");
        assert!(entries.is_empty());
        assert!(described_into(&mut entries, key, Some(name), false));
        assert!(!described_into(&mut entries, key, None, false), "no name leaves the entry");
        assert_eq!(entries.get(&hex16(key).unwrap()).map(to_hex).as_deref(), Some(name));
        // Described again under this run's own name: the older entry goes.
        assert!(described_into(&mut entries, key, Some(later), true));
        assert!(entries.is_empty());
        assert!(!described_into(&mut entries, key, None, true));
        assert!(!described_into(&mut entries, "not a key", Some(name), true));
    }

    #[test]
    fn the_decision_passes_over_only_a_listed_blob_only_pipeline_on_disk() {
        for mode in [Mode::Off, Mode::On, Mode::Verify] {
            for warming in [false, true] {
                for listed in [false, true] {
                    for on_disk in [false, true] {
                        let expected = match (mode, warming && listed && on_disk) {
                            (Mode::On, true) => Warm::Skip,
                            (Mode::Verify, true) => Warm::Verify,
                            _ => Warm::Normal,
                        };
                        assert_eq!(
                            warm_decision(mode, warming, listed, on_disk),
                            expected,
                            "{mode:?} warming={warming} listed={listed} on_disk={on_disk}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn the_switch_reads_off_verify_and_on() {
        let mode = |value: Option<&str>| parse_mode(value.map(OsStr::new));
        for off in ["0", "off", "OFF", " false ", "no", "No", "0\r"] {
            assert_eq!(mode(Some(off)), Mode::Off, "{off:?}");
        }
        assert_eq!(mode(Some("verify")), Mode::Verify);
        assert_eq!(mode(Some(" Verify")), Mode::Verify);
        for on in [None, Some("1"), Some(""), Some(" "), Some("on"), Some("TRUE"), Some("yes")] {
            assert_eq!(mode(on), Mode::On, "{on:?}");
        }
        // Not one of the words: warned of, and on.
        for bogus in ["2", "disabled", "verify-all", "\"0\""] {
            assert_eq!(mode(Some(bogus)), Mode::On, "{bogus:?}");
        }
    }
}
