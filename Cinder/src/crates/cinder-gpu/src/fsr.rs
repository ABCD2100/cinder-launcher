//! AMD FSR in place of the title's FidelityFX upscaler: the second answer
//! of [`crate::dlss`], whose four entry points pass a context made for FSR
//! here. The title's descriptions are FidelityFX's public API, the same
//! structures AMD's PC runtime takes ([`crate::ffx`]), so FSR is the title's
//! own calls passed on with what names the console replaced by the host's:
//! the backend description, the command list and the resources.
//!
//! The runtime picks the newest upscaler the card has (FSR 4 on the AMD
//! cards that have it, else FSR 3.1); [`version`] says which.
//!
//! The third answer of [`crate::dlss`], DittoSR, is the same path on its
//! own runtime ([`ffx::Library::Ditto`]): a context remembers the runtime
//! that made it, and its queries and dispatches go to that one.
//!
//! AMD's documents ask that every input be readable by a compute shader
//! when the dispatch is recorded, and the output writable
//! (`super-resolution-upscaler.md`, "Input resources"). A title texture's
//! host texture is driven by enhanced barriers alone (`crate::barriers`),
//! and is in the layout the title's barriers leave it in: the state the
//! title states in the description. So each resource is stated as the
//! title states it where that holds the read or unordered access the
//! runtime needs; one stated without (the title's reactive and
//! transparency masks, left as its mask pass wrote them,
//! `gctx_ffx_dispatch_pass_q`) is moved for the
//! dispatch and back by a transition of the title's kind
//! ([`crate::barriers::title_transition`]). Not known, the SDK having no
//! backend source: whether the runtime records barriers of its own on what
//! it is handed.

pub(crate) mod light;

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use windows::core::Interface;

use crate::ffx::{self, Header};
use crate::object::This;

/// `ffxCreateContextDescUpscale`.
#[repr(C)]
#[derive(Clone, Copy)]
struct CreateUpscale {
    header: Header,
    flags: u32,
    max_render: [u32; 2],
    max_upscale: [u32; 2],
    message: Option<Message>,
}

/// `ffxCreateContextDescUpscaleVersion`: the version of the headers the
/// descriptions' layout is from.
#[repr(C)]
struct UpscaleVersion {
    header: Header,
    version: u32,
}

/// `ffxApiMessage`.
type Message = unsafe extern "C" fn(kind: u32, text: *const u16);

/// `ffxDispatchDescUpscale` (its booleans as bytes, as the title writes
/// them).
#[repr(C)]
#[derive(Clone, Copy)]
struct DispatchUpscale {
    header: Header,
    command_list: *mut c_void,
    /// Colour, depth, motion vectors, exposure, reactive, transparency and
    /// composition, output.
    resources: [ffx::Resource; 7],
    jitter: [f32; 2],
    vectors_scale: [f32; 2],
    render: [u32; 2],
    upscale: [u32; 2],
    sharpen: u8,
    sharpness: f32,
    frame_ms: f32,
    pre_exposure: f32,
    reset: u8,
    planes: [f32; 2],
    fov: f32,
    meters: f32,
    flags: u32,
}

const _: () = {
    assert!(std::mem::size_of::<ffx::Resource>() == 0x30);
    assert!(std::mem::size_of::<CreateUpscale>() == 0x30);
    assert!(std::mem::offset_of!(DispatchUpscale, jitter) == 0x168);
    assert!(std::mem::offset_of!(DispatchUpscale, sharpness) == 0x18C);
    assert!(std::mem::offset_of!(DispatchUpscale, reset) == 0x198);
    assert!(std::mem::size_of::<DispatchUpscale>() == 0x1B0);
};

const OUTPUT: usize = 6;
/// The inputs the dispatch cannot do without: colour, depth, motion
/// vectors.
const REQUIRED: [usize; 3] = [0, 1, 2];

/// `FFX_UPSCALE_ENABLE_*` create flags the frame generation is told.
const DISPLAY_RESOLUTION_MV: u32 = 1 << 1;
const MV_JITTERED: u32 = 1 << 2;
const DEPTH_INVERTED: u32 = 1 << 3;
/// FSR's optional automatic exposure adjustment (`FFX_UPSCALE_ENABLE_AUTO_EXPOSURE`, 0x20).
const AUTO_EXPOSURE: u32 = 1 << 5;

static WITHOUT_AUTO_EXPOSURE: OnceLock<bool> = OnceLock::new();
static PRE_EXPOSURE: OnceLock<Option<f32>> = OnceLock::new();

fn parse_without_auto_exposure(value: Option<&str>) -> bool {
    value.is_some_and(|value| {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "0" | "off" | "false" | "no"
        )
    })
}

fn without_auto_exposure() -> bool {
    *WITHOUT_AUTO_EXPOSURE.get_or_init(|| {
        parse_without_auto_exposure(std::env::var("CINDER_FSR_AUTO_EXPOSURE").ok().as_deref())
    })
}

fn parse_pre_exposure(value: Option<&str>) -> Option<f32> {
    value?
        .trim()
        .parse::<f32>()
        .ok()
        .filter(|value| value.is_finite() && *value > 0.0)
}

fn pre_exposure_override() -> Option<f32> {
    *PRE_EXPOSURE
        .get_or_init(|| parse_pre_exposure(std::env::var("CINDER_FSR_PRE_EXPOSURE").ok().as_deref()))
}

/// Each runtime's answer ([`ffx::Library`]), at the first ask.
static PREPARED: [OnceLock<Result<String, String>>; 2] = [const { OnceLock::new() }; 2];

/// Makes a runtime ready ([`crate::ffx::prepare`]) and checks that it
/// offers an upscaler on the host device. Ok: the line to print; Err: why
/// it is not used.
pub fn prepare(library: ffx::Library) -> Result<String, String> {
    PREPARED[library as usize]
        .get_or_init(|| {
            let line = ffx::prepare(library)?;
            if ffx::versions(library, ffx::CREATE_UPSCALE).is_empty() {
                return Err(format!("the FidelityFX runtime offers no upscaler on this device ({line})"));
            }
            Ok(line)
        })
        .clone()
}

/// The runtime can answer: [`prepare`] found it and an upscaler.
pub fn ready(library: ffx::Library) -> bool {
    PREPARED[library as usize].get().is_some_and(Result::is_ok)
}

/// The version the last context made runs, as the runtime names it.
static RUNNING: [Mutex<Option<String>>; 2] = [const { Mutex::new(None) }; 2];

/// The version that answers: the one the last context made runs, else the
/// newest the runtime offers (the one it picks).
pub fn version(library: ffx::Library) -> Option<String> {
    let running = RUNNING[library as usize].lock().unwrap_or_else(|e| e.into_inner()).clone();
    running.or_else(|| {
        if ready(library) { ffx::versions(library, ffx::CREATE_UPSCALE).into_iter().next().map(|v| v.1) } else { None }
    })
}

/// Motion vectors span one frame. A missed recording or a pause longer than
/// one second (`crate::dlss::LastRun`) breaks this context's history.
#[derive(Default)]
struct History {
    pending: AtomicBool,
    last: crate::dlss::LastRun,
}

impl History {
    // Called under the context lock. Consume even when the title also resets.
    fn take_reset(&self, title: u8, now_us: u64) -> (u8, bool) {
        let missed = self.pending.swap(false, Relaxed);
        let paused = !missed && self.last.stale(now_us);
        let reset = if (missed || paused) && title == 0 { 1 } else { title };
        (reset, paused && title == 0)
    }

    // Skips can arrive without the context lock. A successful call must not
    // clear a skip recorded after it took its reset.
    fn finish(&self, library: ffx::Library, result: u32, now_us: u64) {
        if result == ffx::OK {
            self.last.ran(now_us);
        } else if library == ffx::Library::Amd {
            self.pending.store(true, Relaxed);
        }
    }
}

/// The runtime's context. Destroyed when the last share goes: the title's
/// context's, and each host list's that recorded a dispatch of it
/// ([`crate::host::HostList::hold`]), let go once it has run: the runtime
/// releases its resources at once.
struct Runtime {
    /// The runtime that made it.
    library: ffx::Library,
    /// One caller at a time (`crate::ffx::Api`).
    context: Mutex<ffx::Context>,
    history: History,
}

// SAFETY: the runtime's handle, used under its lock.
unsafe impl Send for Runtime {}
// SAFETY: as above.
unsafe impl Sync for Runtime {}

impl Drop for Runtime {
    fn drop(&mut self) {
        // During removal leave SDK handles to process teardown.
        if crate::host::device_lost() { return; }
        let Some(api) = ffx::api(self.library) else { return };
        let context = self.context.get_mut().unwrap_or_else(|e| e.into_inner());
        // SAFETY: a context the runtime made, used by nothing still to run.
        let Some(result) = ffx::if_device_alive(|| unsafe { (api.destroy)(context, std::ptr::null()) }) else { return };
        if result != ffx::OK {
            tracing::warn!(result, upscaler = self.library.name(), "upscaler: a FidelityFX context could not be destroyed");
        }
        DESTROYED.fetch_add(1, Relaxed);
    }
}

/// The FSR side of a context the title made: the runtime's, if it made one.
pub(crate) struct Context {
    runtime: Option<Arc<Runtime>>,
}

/// Since the start: contexts made and destroyed, and refused.
static CREATED: AtomicU64 = AtomicU64::new(0);
static DESTROYED: AtomicU64 = AtomicU64::new(0);
static REFUSED: AtomicU64 = AtomicU64::new(0);
/// Since the last report: dispatches recorded, failed, and with nothing
/// recorded (no host list, resource or context).
static EVALUATED: AtomicU64 = AtomicU64::new(0);
static FAILED: AtomicU64 = AtomicU64::new(0);
static SKIPPED: AtomicU64 = AtomicU64::new(0);

/// The runtime's messages, the first 50.
unsafe extern "C" fn message(kind: u32, text: *const u16) {
    static SAID: AtomicU64 = AtomicU64::new(0);
    if text.is_null() || SAID.fetch_add(1, Relaxed) >= 50 {
        return;
    }
    let mut len = 0;
    // SAFETY: the runtime passes a terminated string, valid for the call.
    while unsafe { text.add(len).read() } != 0 {
        len += 1;
    }
    // SAFETY: `len` characters, read above.
    let text = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, len) });
    let kind = if kind == 0 { "error" } else { "warning" };
    tracing::warn!(kind, "upscaler: the FidelityFX runtime says: {}", text.trim_end());
}

/// The version description in the chain of the title's creation, if it has
/// one.
fn title_version(desc: *const u8) -> Option<u32> {
    // SAFETY: the title's description, its header first.
    let mut next = unsafe { desc.cast::<Header>().read_unaligned() }.next;
    // (The title chains two: its console backend's and the version.)
    for _ in 0..8 {
        if next.is_null() {
            return None;
        }
        // SAFETY: a description of the title's chain.
        let header = unsafe { next.read_unaligned() };
        if header.kind == ffx::CREATE_UPSCALE_VERSION {
            // SAFETY: `ffxCreateContextDescUpscaleVersion`.
            return Some(unsafe { next.cast::<UpscaleVersion>().read_unaligned() }.version);
        }
        next = header.next;
    }
    None
}

/// The title's `ffxCreateContextDescUpscale` made on the PC runtime: its
/// flags and sizes, its version description, the host device's backend in
/// place of its console's, and a message callback of ours (the title gives
/// none). Returns the context and the runtime's result; a refused context
/// has no runtime, and its dispatches record nothing.
pub(crate) fn create(library: ffx::Library, desc: *const u8) -> (Context, u32) {
    if crate::host::device_lost() { return (Context { runtime: None }, ffx::ERROR); }
    let _zone = cinder_tracy::zone!("upscaler: FidelityFX context");
    let name = library.name();
    // SAFETY: the title's description of this type.
    let title = unsafe { desc.cast::<CreateUpscale>().read_unaligned() };
    let refused = |why: &str, result: u32| {
        REFUSED.fetch_add(1, Relaxed);
        tracing::error!(
            result,
            "{name}: the title's upscaler context was not made: {why}; its dispatches record nothing and the output \
             keeps what it had"
        );
        (Context { runtime: None }, if result == ffx::OK { ffx::ERROR } else { result })
    };
    let Some(api) = ffx::api(library) else { return refused("no FidelityFX runtime", ffx::ERROR) };
    let Some(mut backend) = ffx::backend() else { return refused("no host device", ffx::ERROR) };
    let version = title_version(desc);
    let mut version_desc = UpscaleVersion { header: Header::new(ffx::CREATE_UPSCALE_VERSION), version: version.unwrap_or(0) };
    let mut override_desc = {
        let raw = std::env::var("CINDER_FSR_VERSION")
            .or_else(|_| std::env::var("LARP_FSR_VERSION"))
            .ok();
        let explicit = raw
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("auto"));
        let default_major = if library == ffx::Library::Amd && explicit.is_none() {
            crate::host::host_if_initialized().and_then(|h| {
                if !h.is_amd() {
                    None
                } else if h.is_rdna4() {
                    Some("4")
                } else {
                    Some("3")
                }
            })
        } else {
            None
        };
        explicit.or(default_major).and_then(|want| {
            let offered = ffx::versions(library, ffx::CREATE_UPSCALE);
            offered
                .into_iter()
                .find(|(_, name)| name == want || name.starts_with(&format!("{want}.")))
                .map(|(id, name)| {
                    tracing::info!(
                        requested = %want,
                        selected = %name,
                        by = if explicit.is_some() { "CINDER_FSR_VERSION" } else { "AMD generation default" },
                        id = format_args!("{id:#x}"),
                        "FSR: selecting upscaler version"
                    );
                    ffx::OverrideVersion {
                        header: Header::new(ffx::OVERRIDE_VERSION),
                        version_id: id,
                    }
                })
        })
    };
    if version.is_some() {
        if let Some(ref mut ov) = override_desc {
            version_desc.header.next = &mut ov.header;
        }
        backend.header.next = &mut version_desc.header;
    } else if let Some(ref mut ov) = override_desc {
        backend.header.next = &mut ov.header;
    }
    let mut create = CreateUpscale {
        header: Header { kind: ffx::CREATE_UPSCALE, next: &mut backend.header },
        flags: if library == ffx::Library::Amd && without_auto_exposure() {
            title.flags & !AUTO_EXPOSURE
        } else {
            title.flags
        },
        max_render: title.max_render,
        max_upscale: title.max_upscale,
        message: Some(message as Message),
    };
    let mut context: ffx::Context = std::ptr::null_mut();
    // (What the context takes of the card is in no pool of the account:
    // the system's figures around its making say it.)
    let memory = |when| {
        if let Some(host) = crate::host::host() {
            host.log_video_memory(when);
        }
    };
    memory("right before the upscaler's FidelityFX context is made");
    // SAFETY: the runtime's call with a chain of our descriptions, alive
    // for the call.
    let result = ffx::if_device_alive(|| unsafe {
        (api.create)(&mut context, &mut create.header, std::ptr::null())
    }).unwrap_or(ffx::ERROR);
    if crate::host::device_lost() { return (Context { runtime: None }, ffx::ERROR); }
    memory("right after the upscaler's FidelityFX context is made");
    if result != ffx::OK || context.is_null() {
        return refused("the runtime refused it", result);
    }
    // This provider sharpens its own output. A previous XeSS/DLSS pass
    // may still own the full-size scratch texture after a backend switch.
    if library == ffx::Library::Amd { crate::sharpen::request_trim(); }
    CREATED.fetch_add(1, Relaxed);
    let running = ffx::provider(library, &mut context);
    tracing::info!(
        flags = format_args!("{:#x}", create.flags),
        title_flags = format_args!("{:#x}", title.flags),
        auto_exposure = create.flags & AUTO_EXPOSURE != 0,
        pre_exposure = if library == ffx::Library::Amd {
            pre_exposure_override()
        } else {
            None
        },
        max_render = format_args!("{}x{}", title.max_render[0], title.max_render[1]),
        max_upscale = format_args!("{}x{}", title.max_upscale[0], title.max_upscale[1]),
        headers = version.map_or("none".to_owned(), |v| format!("{}.{}.{}", v >> 22, (v >> 12) & 0x3FF, v & 0xFFF)),
        runs = running.as_deref().unwrap_or("?"),
        "{name}: the title's upscaler context made"
    );
    *RUNNING[library as usize].lock().unwrap_or_else(|e| e.into_inner()) = running;
    let runtime = Runtime { library, context: Mutex::new(context), history: History::default() };
    (Context { runtime: Some(Arc::new(runtime)) }, ffx::OK)
}

/// `ffxQuery` on an FSR context: the jitter phase count, jitter offset and
/// memory queries passed to the runtime on its context, with no chain (each
/// is a header, plain values and out pointers into the title's memory).
/// None: not passed (no runtime context, or another query), for
/// [`crate::dlss::query`] to answer.
pub(crate) fn query(ctx: &Context, desc: *mut u8) -> Option<u32> {
    if crate::host::device_lost() { return Some(ffx::ERROR); }
    let runtime = ctx.runtime.as_ref()?;
    let api = ffx::api(runtime.library)?;
    // SAFETY: the title's description, its header first.
    let kind = unsafe { desc.cast::<Header>().read_unaligned() }.kind;
    let size = match kind {
        ffx::QUERY_UPSCALE_JITTER_PHASE_COUNT => 0x20,
        ffx::QUERY_UPSCALE_JITTER_OFFSET => 0x28,
        ffx::QUERY_UPSCALE_GPU_MEMORY => 0x18,
        _ => return None,
    };
    let mut copy = [0u64; 5];
    // SAFETY: the title's description of `size` bytes, into ours of 40.
    unsafe { std::ptr::copy_nonoverlapping(desc.cast_const(), copy.as_mut_ptr().cast::<u8>(), size) };
    copy[1] = 0;
    let mut context = runtime.context.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: the runtime's context and a description of the type it names.
    Some(ffx::if_device_alive(|| unsafe { (api.query)(&mut *context, copy.as_mut_ptr().cast()) }).unwrap_or(ffx::ERROR))
}

/// `FfxApiResourceState` bits as the legacy D3D12 states the runtime's
/// barriers give them (`ffxGetDX12StateFromResourceState`).
pub(crate) fn legacy_state(state: u32) -> u32 {
    const MAP: [(u32, u32); 9] = [
        (ffx::STATE_UNORDERED_ACCESS, 0x8),
        (ffx::STATE_COMPUTE_READ, 0x40),
        (1 << 3, 0x80),   // pixel read
        (1 << 4, 0x800),  // copy source
        (1 << 5, 0x400),  // copy destination
        (1 << 6, 0x200),  // indirect argument
        (1 << 8, 0x4),    // render target
        (1 << 9, 0x10),   // depth attachment
        (1 << 0, 0),      // common
    ];
    MAP.iter().filter(|(bit, _)| state & bit != 0).fold(0, |s, (_, legacy)| s | legacy)
}

/// Converts a FidelityFX resource state to the legacy D3D12 state expected by
/// [`crate::nr::Named`] and [`crate::barriers::title_transition`].
fn nr_named(resource: This, ffx_state: u32) -> crate::nr::Named {
    crate::nr::Named { resource, state: legacy_state(ffx_state) }
}

// One texture cannot simultaneously be a UAV and a shader resource.
// Do not guess a before-layout. FFX accepts missing optional mask inputs.
fn checked_masks(mut resources: [ffx::Resource; 7]) -> [ffx::Resource; 7] {
    let (a, b) = (resources[4], resources[5]);
    if !a.resource.is_null() && a.resource == b.resource && a.state != b.state
        && a.state & b.state & ffx::STATE_COMPUTE_READ == 0
    {
        resources[4] = ffx::Resource::NONE;
        resources[5] = ffx::Resource::NONE;
    }
    resources
}

// Format-view ordering and stale-input handling informed by JaxeMaster/Jaxe
// PR 514. A placed texture can survive a failed copy with last frame's data.
// Return masks of copied and rejected slots for ordering and diagnostics.
fn prepare_views(
    inputs: &mut [ffx::Resource; 7],
    mut copy: impl FnMut(This) -> Option<bool>,
) -> (u8, u8) {
    let names = inputs.map(|r| r.resource);
    let (mut copied, mut rejected) = (0u8, 0u8);
    for i in 0..OUTPUT {
        let name = names[i];
        if name.is_null() {
            continue;
        }
        let status = if name == names[OUTPUT] {
            Some(false)
        } else if let Some(j) = names[..i].iter().position(|&r| r == name) {
            if rejected & (1 << j) != 0 { Some(false) }
            else if copied & (1 << j) != 0 { Some(true) }
            else { None }
        } else {
            copy(name as This)
        };
        match status {
            None => {}
            Some(true) => {
                copied |= 1 << i;
                // A separate view rests in COMMON. Do not transition it
                // from the producer's layout.
                inputs[i].state = ffx::STATE_COMPUTE_READ;
            }
            Some(false) => {
                rejected |= 1 << i;
                inputs[i] = ffx::Resource::NONE;
            }
        }
    }
    (copied, rejected)
}

/// The two masks may name one texture. Both slots must advertise compute
/// read, but a single texture can leave (and return to) its UAV layout only once.
fn plan_transitions(
    resources: &[ffx::Resource; 7],
    has_host: impl Fn(This) -> bool,
) -> ([u32; 7], Vec<(usize, u32, u32)>) {
    let mut stated = [0; 7];
    let mut moved = Vec::new();
    for (i, r) in resources.iter().enumerate() {
        stated[i] = r.state;
        let need = if i == OUTPUT { ffx::STATE_UNORDERED_ACCESS } else { ffx::STATE_COMPUTE_READ };
        if r.resource.is_null() || !has_host(r.resource as This) || r.state & need != 0 {
            continue;
        }
        stated[i] = need;
        if i == 5 && r.resource == resources[4].resource && r.state == resources[4].state && stated[4] == need {
            continue;
        }
        moved.push((i, legacy_state(r.state), legacy_state(need)));
    }
    (stated, moved)
}

fn once_failed(what: &str, result: u32) {
    FAILED.fetch_add(1, Relaxed);
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Relaxed) {
        tracing::error!(
            what,
            result,
            "upscaler (FidelityFX): a call failed; the title's upscaled picture is not written (said once; counted)"
        );
    }
}

/// What the card's time in a dispatch of `library`'s upscaler goes under
/// (`crate::cardzones`).
pub(crate) fn card_name(library: ffx::Library) -> &'static str {
    match library {
        ffx::Library::Amd => "layer: FSR upscaling",
        ffx::Library::Ditto => "layer: DittoSR upscaling",
    }
}

/// `ffxDispatch` on an FSR context: the title's description recorded by the
/// runtime into the title's host list where the dispatch stands, with the
/// host list and host resources in place of the title's (each described as
/// the host texture is, the runtime's views being made of it), and the
/// layer's sharpening ([`crate::sharpen`]; the title asks none).
pub(crate) fn dispatch(ctx: &Context, ctx_flags: u32, desc: *const u8, title_list: This) -> u32 {
    if crate::host::device_lost() { return ffx::ERROR; }
    let _zone = cinder_tracy::zone!("upscaler: FSR dispatch");
    // SAFETY: the title's description of this type.
    let title = unsafe { desc.cast::<DispatchUpscale>().read_unaligned() };
    let Some(runtime) = ctx.runtime.clone() else {
        SKIPPED.fetch_add(1, Relaxed);
        return ffx::ERROR;
    };
    let Some(api) = ffx::api(runtime.library) else {
        runtime.history.finish(runtime.library, ffx::ERROR, crate::host::now_us());
        return ffx::ERROR;
    };
    let mut code = ffx::ERROR;
    let mut ran = false;
    let mut effective_reset = title.reset;
    let visual = runtime.library == ffx::Library::Amd && crate::next::visual();
    crate::list::with_state(title_list, |list, state| {
        ran = true;
        // Time the dispatch as its own zone in the `CINDER_CARD_TIMES` sums.
        crate::cardzones::own(list, "layer: upscaler (FSR)");
        let mut inputs = checked_masks(title.resources);
        let (copied, rejected) = prepare_views(&mut inputs, |view| {
            crate::resource::alias_of(view).map(|src| crate::texture::alias(list, view, src))
        });
        if copied != 0 {
            crate::barriers::fsr_copy_to_compute(list);
        }
        if rejected != 0 {
            static FAILURES: AtomicU64 = AtomicU64::new(0);
            let count = FAILURES.fetch_add(1, Relaxed) + 1;
            if count.is_power_of_two() {
                tracing::warn!(frame = crate::frame::current(), rejected, count, "FSR: rejected stale or overlapping inputs");
            }
        }
        let named = inputs.map(|r| r.resource as This);
        let (stated, moved) = plan_transitions(&inputs, |r| crate::resource::host_side(r).is_some());
        for &(i, from, to) in &moved {
            crate::barriers::title_transition(list, named[i] as usize, u32::MAX, from, to);
        }
        let host: [_; 7] = std::array::from_fn(|i| match i {
            OUTPUT => crate::dlss::output_resource(list, named[i]),
            _ if named[i].is_null() => None,
            _ => crate::dlss::prepared_input(list, named[i], copied & (1 << i) != 0),
        });
        let missing: Vec<usize> = REQUIRED.into_iter().chain([OUTPUT]).filter(|&i| host[i].is_none()).collect();
        let mut result = None;
        if missing.is_empty() {
            let mut d = title;
            d.header.next = std::ptr::null_mut();
            d.command_list = list.list.as_raw();
            for (i, resource) in d.resources.iter_mut().enumerate() {
                *resource = match host[i] {
                    Some(h) => ffx::resource(h, stated[i]),
                    None => ffx::Resource::NONE,
                };
            }
            crate::cardzones::own(list, card_name(runtime.library));
            let sharpness = crate::sharpen::strength();
            d.sharpen = u8::from(sharpness > 0.0);
            d.sharpness = sharpness;
            if runtime.library == ffx::Library::Amd {
                if let Some(pre_exposure) = pre_exposure_override() {
                    d.pre_exposure = pre_exposure;
                }
            }
            #[cfg(any(feature = "diagnostics", feature = "visual-probe"))]
            let pair = if visual {
                crate::passrec::visual::before_fsr(list, &named, &d.resources, d.render, d.jitter)
            } else {
                None
            };
            let frame = crate::frame::current();
            if runtime.library == ffx::Library::Amd && copied & 1 == 0 && let Some(color) = host[0] {
                light::scene(list, named[0], color, d.render, "in", frame);
            }
            let mut context = runtime.context.lock().unwrap_or_else(|e| e.into_inner());
            let now_us = crate::host::now_us();
            let (reset, paused) = runtime.history.take_reset(title.reset, now_us);
            if runtime.library == ffx::Library::Amd || paused {
                d.reset = reset;
                effective_reset = d.reset;
                if paused {
                    static SAID: AtomicU64 = AtomicU64::new(0);
                    if SAID.fetch_add(1, Relaxed) < 3 {
                        tracing::info!(
                            upscaler = runtime.library.name(),
                            "upscaler (FidelityFX): history restarted after more than a second unused (said 3 times at most)"
                        );
                    }
                }
            }
            crate::dlss::jitter_diag::submit(runtime.library.name(), d.jitter, ctx_flags & MV_JITTERED != 0, d.reset != 0);
            crate::dlss::submitted_jitter(d.jitter);
            // SAFETY: the runtime's context, an open host list and live
            // host resources.
            let status = ffx::if_device_alive(|| unsafe { (api.dispatch)(&mut *context, &d.header) }).unwrap_or(ffx::ERROR);
            runtime.history.finish(runtime.library, status, now_us);
            drop(context);
            if runtime.library == ffx::Library::Amd {
                light::metadata(frame, &d, copied, rejected, status);
                if status == ffx::OK && let Some(out) = host[OUTPUT] {
                    let size = if d.upscale.contains(&0) {
                        [d.resources[OUTPUT].description.width, d.resources[OUTPUT].description.height]
                    } else { d.upscale };
                    light::scene(list, named[OUTPUT], out, size, "out", frame);
                }
            }
            if status == ffx::OK
                && runtime.library == ffx::Library::Amd
                && (crate::nr::asked() || crate::nr::holds())
                && let (Some(out_res), Some(depth_res), Some(mv_res)) = (host[OUTPUT], host[1], host[2])
            {
                let nr_inputs = crate::nr::Inputs {
                    output: out_res.as_raw(),
                    depth: depth_res.as_raw(),
                    vectors: mv_res.as_raw(),
                    exposure: host[3].map_or(std::ptr::null_mut(), |r| r.as_raw()),
                    render: d.render,
                    upscale: d.upscale,
                    vectors_scale: d.vectors_scale,
                    pre_exposure: d.pre_exposure,
                    reset: effective_reset != 0,
                    hdr: ctx_flags & (1 << 0) != 0,
                    auto_exposure: ctx_flags & AUTO_EXPOSURE != 0,
                    depth_inverted: ctx_flags & DEPTH_INVERTED != 0,
                    vectors_at_output: ctx_flags & DISPLAY_RESOLUTION_MV != 0,
                };
                let out_named = nr_named(named[OUTPUT], stated[OUTPUT]);
                let exp_named = nr_named(named[3], stated[3]);
                if crate::nr::after_upscaler(list, out_named, exp_named, nr_inputs) {
                    state.after_foreign(list);
                }
            }
            if runtime.library == ffx::Library::Amd {
                let seq = if status == ffx::OK {
                    crate::next::dispatched(title.render, effective_reset != 0, [host[4].is_none(), host[5].is_none()])
                } else {
                    0
                };
                if visual {
                    #[cfg(any(feature = "diagnostics", feature = "visual-probe"))]
                    if seq > 0 {
                        crate::passrec::visual::upscaled();
                    }
                    #[cfg(any(feature = "diagnostics", feature = "visual-probe"))]
                    if let Some(pair) = pair {
                        pair.finish(list, named[OUTPUT], d.resources[OUTPUT].resource, seq, status);
                    }
                    visual_dispatch(&title, &d, ctx_flags, status, seq);
                }
            }
            result = Some(status);
        } else {
            runtime.history.finish(runtime.library, ffx::ERROR, crate::host::now_us());
            if visual {
                tracing::info!("r4 skip: frame={} reason=resources slots={missing:?}", crate::frame::current());
            }
            SKIPPED.fetch_add(1, Relaxed);
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Relaxed) {
                tracing::warn!(
                    missing = ?missing,
                    "upscaler (FidelityFX): a dispatch recorded nothing; a resource the title named (by its place: colour 0, depth 1, \
                     motion vectors 2, output 6) has no host copy, and the output keeps what it had (said once; counted)"
                );
            }
        }
        for &(i, from, to) in &moved {
            crate::barriers::title_transition(list, named[i] as usize, u32::MAX, to, from);
        }
        let Some(result) = result else { return };
        // The runtime left the list in a state of its own.
        state.after_foreign(list);
        // The list's run needs the context: destroyed only after it.
        list.hold(Box::new(runtime.clone()));
        if result != ffx::OK {
            once_failed("dispatching", result);
            crate::cardzones::own(list, crate::cardzones::AFTER_UPSCALER);
            return;
        }
        EVALUATED.fetch_add(1, Relaxed);
        code = ffx::OK;
        // The frame's depth, motion vectors and camera, for the frame
        // generated at its present.
        crate::dlssfg::dispatched(
            list,
            title_list,
            &crate::dlssfg::Dispatched {
                depth: named[1],
                vectors: named[2],
                render: title.render,
                upscale: title.upscale,
                vectors_scale: title.vectors_scale,
                jitter: title.jitter,
                reset: effective_reset != 0,
                planes: title.planes,
                fov: title.fov,
                depth_inverted: ctx_flags & DEPTH_INVERTED != 0,
                vectors_jittered: ctx_flags & MV_JITTERED != 0,
                vectors_at_output: ctx_flags & DISPLAY_RESOLUTION_MV != 0,
            },
        );
        crate::cardzones::own(list, crate::cardzones::AFTER_UPSCALER);
    });
    if !ran {
        runtime.history.finish(runtime.library, ffx::ERROR, 0);
        if visual {
            tracing::info!("r4 skip: frame={} reason=list", crate::frame::current());
        }
        SKIPPED.fetch_add(1, Relaxed);
    }
    code
}

// CPU recording time. The sums describe activity since the last AMD call,
// not the set of objects contributing to this picture or completed GPU work.
fn visual_dispatch(title: &DispatchUpscale, d: &DispatchUpscale, flags: u32, status: u32, seq: u64) {
    let mask = |i: usize| {
        if !title.resources[i].resource.is_null() && checked_masks(title.resources)[i].resource.is_null() { "conflict" }
        else if title.resources[i].resource.is_null() { "absent" }
        else if d.resources[i].resource.is_null() { "unresolved" }
        else { "bound" }
    };
    let [tree, imp, tree_drop, imp_drop, partial, no_src, stale, fallback] = crate::next::VISUAL.take();
    let [w, h] = d.render;
    let [mx, my] = d.vectors_scale;
    let [jx, jy] = d.jitter;
    let mv = &d.resources[2].description;
    let depth = &d.resources[1].description;
    let shared = !d.resources[4].resource.is_null() && d.resources[4].resource == d.resources[5].resource;
    tracing::info!(
        "r4 visual: seq={seq} frame={} us={} status={status} render={w}x{h} flags={flags} reset={} effective={} \
         reactive={} transparency={} shared={} depth={}x{}/{} mv={}x{}/{} scale={mx},{my} jitter={jx},{jy} \
         tree={tree} imp={imp} tree_drop={tree_drop} imp_drop={imp_drop} partial={partial} no_src={no_src} \
         stale={stale} none_drawn={fallback}",
        crate::frame::current(), crate::host::now_us(), title.reset, d.reset,
        mask(4), mask(5), u8::from(shared), depth.width, depth.height, depth.format, mv.width, mv.height, mv.format
    );
}

/// The FSR part of the upscaler's report line (diagnostics builds).
#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) -> String {
    let per = |v: &AtomicU64| v.swap(0, Relaxed) as f64 / frames;
    format!(
        "FidelityFX (FSR, DittoSR) {:.2} dispatched, {:.2} failed, {:.2} with nothing recorded (no host list, resource or context); since \
         the start {} contexts made, {} destroyed, {} refused",
        per(&EVALUATED),
        per(&FAILED),
        per(&SKIPPED),
        CREATED.load(Relaxed),
        DESTROYED.load(Relaxed),
        REFUSED.load(Relaxed),
    )
}


#[cfg(test)]
mod tests {
    use super::{History, ffx, parse_pre_exposure, parse_without_auto_exposure, plan_transitions};
    use crate::ffx::Library::{Amd, Ditto};

    #[test]
    fn a_missed_dispatch_resets_only_its_own_history_once() {
        let a = History::default();
        let b = History::default();
        assert_eq!(a.take_reset(0, 0).0, 0);
        a.finish(Amd, ffx::OK, 0);
        assert_eq!(a.take_reset(0, 0).0, 0);
        a.finish(Amd, ffx::OK, 0);
        // No host list or required input: no call to take_reset.
        a.finish(Amd, ffx::ERROR, 0);
        assert_eq!(b.take_reset(0, 0).0, 0);
        assert_eq!(a.take_reset(0, 0).0, 1);
        a.finish(Amd, ffx::OK, 0);
        assert_eq!(a.take_reset(0, 0).0, 0);
        b.finish(Ditto, ffx::ERROR, 0);
        assert_eq!(b.take_reset(0, 0).0, 0);
    }

    #[test]
    fn a_failed_reset_is_retried_until_success() {
        let h = History::default();
        assert_eq!(h.take_reset(1, 0).0, 1);
        h.finish(Amd, ffx::PARAMETER, 0);
        assert_eq!(h.take_reset(0, 0).0, 1);
        h.finish(Amd, ffx::ERROR, 0);
        assert_eq!(h.take_reset(1, 0).0, 1);
        h.finish(Amd, ffx::OK, 0);
        assert_eq!(h.take_reset(0, 0).0, 0);
    }

    #[test]
    fn a_skip_during_recording_survives_that_recordings_success() {
        let h = History::default();
        assert_eq!(h.take_reset(0, 0).0, 0);
        h.finish(Amd, ffx::ERROR, 0);
        h.finish(Amd, ffx::OK, 0);
        assert_eq!(h.take_reset(0, 0).0, 1);
    }

    #[test]
    fn a_dispatch_over_a_second_after_the_last_recorded_restarts_the_history() {
        let h = History::default();
        assert_eq!(h.take_reset(0, 9_000_000), (0, false));
        h.finish(ffx::Library::Amd, ffx::OK, 9_000_000);
        assert_eq!(h.take_reset(0, 10_000_000), (0, false));
        assert_eq!(h.take_reset(0, 10_000_001), (1, true));
        h.finish(ffx::Library::Amd, ffx::OK, 10_000_001);
        assert_eq!(h.take_reset(0, 10_016_001), (0, false));
    }

    #[test]
    fn duplicate_views_copy_once_and_failed_inputs_never_bind_stale_data() {
        for ok in [true, false] {
            let mut r = [ffx::Resource::NONE; 7];
            r[4].resource = 1usize as _;
            r[4].state = ffx::STATE_UNORDERED_ACCESS;
            r[5] = r[4];
            let mut calls = 0;
            let bits = super::prepare_views(&mut r, |_| { calls += 1; Some(ok) });
            assert_eq!(calls, 1);
            assert_eq!(bits, if ok { (48, 0) } else { (0, 48) });
            assert!(r[4..6].iter().all(|v| v.resource.is_null() != ok));
            assert!(plan_transitions(&r, |_| true).1.is_empty());
        }
    }

    #[test]
    fn output_is_never_sampled_and_failed_depth_forces_a_skip() {
        let mut r = [ffx::Resource::NONE; 7];
        r[0].resource = 1usize as _;
        r[1].resource = 2usize as _;
        r[2].resource = 3usize as _;
        r[6] = r[0];
        let flags = super::prepare_views(&mut r, |v| match v as usize {
            2 => Some(false),
            3 => None,
            _ => panic!("output may not be copied"),
        });
        assert_eq!(flags, (0, 3));
        assert_eq!(super::REQUIRED.map(|i| r[i].resource.is_null()), [true, true, false]);
        assert!(!r[6].resource.is_null());
    }

    #[test]
    fn shared_masks_move_once_but_both_descriptions_are_readable() {
        let mut ids = [0u8; 2];
        let mut r = [ffx::Resource::NONE; 7];
        r[4].resource = ids.as_mut_ptr().cast();
        r[4].state = ffx::STATE_UNORDERED_ACCESS;
        r[5] = r[4];
        let (absent, skipped) = plan_transitions(&r, |_| false);
        assert!(skipped.is_empty());
        assert_eq!(&absent[4..6], &[ffx::STATE_UNORDERED_ACCESS; 2]);

        let (states, moves) = plan_transitions(&r, |_| true);
        assert_eq!(&states[4..6], &[ffx::STATE_COMPUTE_READ; 2]);
        assert_eq!(moves, [(4, 0x8, 0x40)]);

        r[5].resource = std::ptr::from_mut(&mut ids[1]).cast();
        let (_, moves) = plan_transitions(&r, |_| true);
        assert_eq!(moves, [(4, 0x8, 0x40), (5, 0x8, 0x40)]);
    }

    #[test]
    fn conflicting_mask_states_are_omitted_and_readable_masks_stay_put() {
        let mut id = 0u8;
        let mut r = [ffx::Resource::NONE; 7];
        r[4].resource = std::ptr::from_mut(&mut id).cast();
        r[4].state = ffx::STATE_UNORDERED_ACCESS;
        r[5] = r[4];
        r[5].state = ffx::STATE_PIXEL_READ;
        let checked = super::checked_masks(r);
        assert!(checked[4..6].iter().all(|m| m.resource.is_null()));
        assert!(plan_transitions(&checked, |_| true).1.is_empty());
        r[4].state = ffx::STATE_COMPUTE_READ;
        r[5].state = ffx::STATE_PIXEL_COMPUTE_READ;
        assert!(super::checked_masks(r)[4..6].iter().all(|m| !m.resource.is_null()));

        r[4].state = ffx::STATE_PIXEL_COMPUTE_READ;
        r[5] = ffx::Resource::NONE;
        let (states, moves) = plan_transitions(&r, |_| true);
        assert!(moves.is_empty());
        assert_eq!(states[4], ffx::STATE_PIXEL_COMPUTE_READ);
        assert_eq!(states[5], 0);
    }

    #[test]
    fn auto_exposure_override_only_disables_explicitly() {
        assert!(!parse_without_auto_exposure(None));
        assert!(!parse_without_auto_exposure(Some("1")));
        assert!(!parse_without_auto_exposure(Some("on")));
        assert!(!parse_without_auto_exposure(Some(" true ")));
        assert!(parse_without_auto_exposure(Some("0")));
        assert!(parse_without_auto_exposure(Some(" off ")));
        assert!(parse_without_auto_exposure(Some("FALSE")));
        assert!(parse_without_auto_exposure(Some("no")));
    }

    #[test]
    fn pre_exposure_override_accepts_only_positive_finite_floats() {
        assert_eq!(parse_pre_exposure(None), None);
        assert_eq!(parse_pre_exposure(Some("0.25")), Some(0.25));
        assert_eq!(parse_pre_exposure(Some(" 1.0 ")), Some(1.0));
        assert_eq!(parse_pre_exposure(Some("0")), None);
        assert_eq!(parse_pre_exposure(Some("-0.25")), None);
        assert_eq!(parse_pre_exposure(Some("NaN")), None);
        assert_eq!(parse_pre_exposure(Some("inf")), None);
        assert_eq!(parse_pre_exposure(Some("invalid")), None);
    }

    #[test]
    fn legacy_state_and_nr_named_map_to_expected_d3d12_layouts() {
        use super::{This, legacy_state, nr_named};

        assert_eq!(legacy_state(ffx::STATE_UNORDERED_ACCESS), 0x8);
        assert_eq!(legacy_state(ffx::STATE_COMPUTE_READ), 0x40);
        assert_eq!(legacy_state(1 << 3), 0x80);
        assert_eq!(legacy_state(1 << 4), 0x800);
        assert_eq!(legacy_state(1 << 5), 0x400);
        assert_eq!(legacy_state(1 << 6), 0x200);
        assert_eq!(legacy_state(1 << 8), 0x4);
        assert_eq!(legacy_state(1 << 9), 0x10);
        assert_eq!(legacy_state(1 << 0), 0);
        assert_eq!(legacy_state(ffx::STATE_PIXEL_COMPUTE_READ), 0xC0);

        let uav = nr_named(1usize as This, ffx::STATE_UNORDERED_ACCESS);
        let compute_read = nr_named(2usize as This, ffx::STATE_COMPUTE_READ);
        assert_eq!(uav.state, 0x8);
        assert_eq!(compute_read.state, 0x40);

        // `barriers::state_layout` maps 0x8 -> LAYOUT_UNORDERED_ACCESS (3)
        // and 0x40 -> LAYOUT_SHADER_RESOURCE (6); raw FFX bits would map to
        // LAYOUT_GENERIC_READ (1) and LAYOUT_RENDER_TARGET (2).
        const LAYOUT_COMMON: u32 = 0;
        const LAYOUT_RENDER_TARGET: u32 = 2;
        const LAYOUT_SHADER_RESOURCE: u32 = 6;
        assert_eq!(crate::barriers::state_layout(uav.state), crate::barriers::LAYOUT_UNORDERED_ACCESS);
        assert_eq!(crate::barriers::state_layout(compute_read.state), LAYOUT_SHADER_RESOURCE);
        assert_ne!(crate::barriers::state_layout(compute_read.state), LAYOUT_COMMON);
        assert_ne!(crate::barriers::state_layout(compute_read.state), LAYOUT_RENDER_TARGET);
        assert_eq!(crate::barriers::state_layout(nr_named(3usize as This, ffx::STATE_PIXEL_COMPUTE_READ).state), LAYOUT_SHADER_RESOURCE);
    }
}
