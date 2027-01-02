//! Intel XeSS super resolution in place of the title's FidelityFX upscaler:
//! the third answer of [`crate::dlss`], whose entry points pass a context
//! made for XeSS here. XeSS takes what DLSS takes (colour, depth, motion
//! vectors at the render size, the jitter in pixels, a reset), so a
//! dispatch is the title's FidelityFX description read as the DLSS path
//! reads it and recorded by Intel's runtime into the title's host list
//! where the dispatch stands.
//!
//! The runtime is Intel's `libxess.dll` (XeSS SDK, `xess.h`,
//! `xess_d3d12.h`), loaded by path from `xess\` beside `cinder.exe`,
//! `cinder.exe`'s own folder, or the folder `CINDER_XESS_PATH` names. It runs
//! on any D3D12 card with shader model 6.4 (the DP4a path off Intel cards).
//!
//! What the SDK's guide (`xess_sr_developer_guide_english.md`) asks, and
//! how the title's description gives it:
//! - inputs in `NON_PIXEL_SHADER_RESOURCE`, the output in
//!   `UNORDERED_ACCESS`: the states the DLSS path puts them in
//!   ([`crate::dlss::input_resource`], [`crate::dlss::output_resource`]);
//!   the runtime records no barriers of its own on them.
//! - the jitter in pixels, in `[-0.5, 0.5]`, as applied to the projection
//!   (`[2][0] += Jx * 2 / W`, `[2][1] -= Jy * 2 / H`): FidelityFX's
//!   convention, passed as the title states it (`CINDER_XESS_JITTER=negate`
//!   flips it, to look for a sign slip).
//! - motion vectors from the current frame to the last in pixels at the
//!   render size, scaled by `xessSetVelocityScale`: the description's
//!   motion vector scale.
//! - pre-exposed colour: the inverse of the pre-exposure as the exposure
//!   multiplier.
//! - the input size within the quality preset's range: the preset is
//!   picked from the title's largest render size against its output size
//!   ([`preset`]), and each dispatch passes its render size.
//!
//! Build and initialize together at the first dispatch with actual exposure
//! availability. A mode change requires a fresh context; submitted lists
//! keep the previous runtime alive.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use windows::core::Interface;

use crate::object::This;

/// `xess_context_handle_t`.
type Handle = *mut c_void;

/// `xess_version_t`.
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Version {
    major: u16,
    minor: u16,
    patch: u16,
    reserved: u16,
}

/// `xess_d3d12_init_params_t` (packed to 8, as `repr(C)` lays it out).
#[repr(C)]
struct InitParams {
    output: [u32; 2],
    quality: i32,
    flags: u32,
    creation_node_mask: u32,
    visible_node_mask: u32,
    temp_buffer_heap: *mut c_void,
    buffer_heap_offset: u64,
    temp_texture_heap: *mut c_void,
    texture_heap_offset: u64,
    pipeline_library: *mut c_void,
}

/// `xess_d3d12_execute_params_t`.
#[repr(C)]
struct ExecuteParams {
    color: *mut c_void,
    velocity: *mut c_void,
    depth: *mut c_void,
    exposure_scale: *mut c_void,
    responsive_mask: *mut c_void,
    output: *mut c_void,
    jitter: [f32; 2],
    exposure: f32,
    reset_history: u32,
    input: [u32; 2],
    color_base: [u32; 2],
    velocity_base: [u32; 2],
    depth_base: [u32; 2],
    responsive_mask_base: [u32; 2],
    reserved0: [u32; 2],
    output_base: [u32; 2],
    descriptor_heap: *mut c_void,
    descriptor_heap_offset: u32,
}

const _: () = {
    assert!(std::mem::size_of::<InitParams>() == 64);
    assert!(std::mem::offset_of!(InitParams, temp_buffer_heap) == 24);
    assert!(std::mem::offset_of!(ExecuteParams, jitter) == 48);
    assert!(std::mem::offset_of!(ExecuteParams, input) == 64);
    assert!(std::mem::offset_of!(ExecuteParams, descriptor_heap) == 120);
    assert!(std::mem::size_of::<ExecuteParams>() == 136);
};

/// `xess_result_t`: success, and the warnings (above 0) that are not
/// failures.
const SUCCESS: i32 = 0;

/// `xess_init_flags_t`.
const HIGH_RES_MV: u32 = 1 << 0;
const INVERTED_DEPTH: u32 = 1 << 1;
const EXPOSURE_SCALE_TEXTURE: u32 = 1 << 2;
const LDR_INPUT_COLOR: u32 = 1 << 6;
const JITTERED_MV: u32 = 1 << 7;
const ENABLE_AUTOEXPOSURE: u32 = 1 << 8;

/// `FFX_UPSCALE_ENABLE_*` create flags of the title's description.
const FFX_HDR: u32 = 1 << 0;
const FFX_DISPLAY_RESOLUTION_MV: u32 = 1 << 1;
const FFX_MV_JITTERED: u32 = 1 << 2;
const FFX_DEPTH_INVERTED: u32 = 1 << 3;
const FFX_AUTO_EXPOSURE: u32 = 1 << 5;

/// `ffxReturnCode_t` values the title is answered with.
const FFX_OK: u32 = 0;
const FFX_ERROR: u32 = 1;

type GetVersion = unsafe extern "C" fn(*mut Version) -> i32;
type CreateContext = unsafe extern "C" fn(device: *mut c_void, context: *mut Handle) -> i32;
type BuildPipelines = unsafe extern "C" fn(Handle, library: *mut c_void, blocking: bool, flags: u32) -> i32;
type Init = unsafe extern "C" fn(Handle, *const InitParams) -> i32;
type Execute = unsafe extern "C" fn(Handle, list: *mut c_void, *const ExecuteParams) -> i32;
type DestroyContext = unsafe extern "C" fn(Handle) -> i32;
type SetPair = unsafe extern "C" fn(Handle, f32, f32) -> i32;
type SetOne = unsafe extern "C" fn(Handle, f32) -> i32;
type LogCallback = unsafe extern "C" fn(message: *const std::ffi::c_char, level: i32);
type SetLogging = unsafe extern "C" fn(Handle, level: i32, Option<LogCallback>) -> i32;

struct LoadedModule(windows_sys::Win32::Foundation::HMODULE);

impl Drop for LoadedModule {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: this owns the reference LoadLibraryExW took.
            unsafe { windows_sys::Win32::Foundation::FreeLibrary(self.0) };
        }
    }
}

// SAFETY: a module handle.
unsafe impl Send for LoadedModule {}
// SAFETY: as above.
unsafe impl Sync for LoadedModule {}

/// The runtime's exports.
struct Api {
    _module: LoadedModule,
    create: CreateContext,
    build: BuildPipelines,
    init: Init,
    execute: Execute,
    destroy: DestroyContext,
    velocity_scale: SetPair,
    exposure_multiplier: SetOne,
    logging: SetLogging,
}

static API: OnceLock<Api> = OnceLock::new();

/// The runtime's version, as `xessGetVersion` names it.
static VERSION: OnceLock<String> = OnceLock::new();

/// The version of the runtime [`prepare`] loaded, where it is ready.
pub fn version() -> Option<String> {
    if ready() { VERSION.get().cloned() } else { None }
}

/// Since the start: contexts made, refused, released; since the last
/// report: executions, failed ones, ones with nothing recorded.
static CREATED: AtomicU64 = AtomicU64::new(0);
static REFUSED: AtomicU64 = AtomicU64::new(0);
static DESTROYED: AtomicU64 = AtomicU64::new(0);
static EVALUATED: AtomicU64 = AtomicU64::new(0);
static FAILED: AtomicU64 = AtomicU64::new(0);
static SKIPPED: AtomicU64 = AtomicU64::new(0);

/// The library's file name.
const LIBRARY: &str = "libxess.dll";

/// The library to load: in the folder `CINDER_XESS_PATH` names; without it,
/// the first of `xess\` beside `cinder.exe` and `cinder.exe`'s own folder that
/// holds one.
pub fn library_path() -> Result<String, String> {
    if let Some(folder) = std::env::var("CINDER_XESS_PATH").ok().filter(|p| !p.trim().is_empty()) {
        return Ok(format!(r"{}\{LIBRARY}", folder.trim_end_matches(['\\', '/'])));
    }
    let program = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf()));
    [program.as_ref().map(|p| p.join("xess")), program]
        .into_iter()
        .flatten()
        .map(|folder| folder.join(LIBRARY))
        .find(|file| file.is_file())
        .map(|file| file.display().to_string())
        .ok_or_else(|| format!("Could not find {LIBRARY} beside cinder.exe or in its xess subfolder. Set CINDER_XESS_PATH to the folder containing {LIBRARY}."))
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn export(module: usize, name: &std::ffi::CStr) -> Result<usize, String> {
    use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
    // SAFETY: a loaded module and a terminated name.
    match unsafe { GetProcAddress(module as _, name.as_ptr().cast()) } {
        Some(f) => Ok(f as usize),
        None => Err(format!("{LIBRARY} has no {}", name.to_string_lossy())),
    }
}

/// Loads the runtime once the host device is made and makes a context on
/// it to see that the card takes XeSS. Ok: the line to print; Err: why
/// XeSS is not used. Calling again returns the first answer.
pub fn prepare() -> Result<String, String> {
    static ANSWER: OnceLock<Result<String, String>> = OnceLock::new();
    // (asked before the host device is made: not answered for good, as
    // the next ask may come once it is)
    if ANSWER.get().is_none() && crate::host::host().is_none() {
        return Err("no host D3D12 device yet".to_owned());
    }
    ANSWER.get_or_init(load).clone()
}

/// XeSS can answer: [`prepare`] found the runtime and the card takes it.
/// The first call loads it (larp loads XeSS only once it is asked for, so
/// a run that never picks it never touches Intel's runtime).
pub fn ready() -> bool {
    prepare().is_ok()
}

/// The runtime is loaded (a [`prepare`] went well); never loads it.
pub fn loaded() -> bool {
    API.get().is_some()
}

fn load() -> Result<String, String> {
    use windows_sys::Win32::System::LibraryLoader::{LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW};
    let host = crate::host::host().ok_or("no host D3D12 device")?;
    let path = library_path()?;
    let w = wide(&path);
    // SAFETY: a terminated path.
    let module = unsafe { LoadLibraryExW(w.as_ptr(), std::ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH) };
    if module.is_null() {
        return Err(format!("{LIBRARY} at {path} did not load"));
    }
    let lib = LoadedModule(module);
    let module = lib.0 as usize;
    let get_version = export(module, c"xessGetVersion")?;
    // SAFETY: the library's exports, of these signatures (`xess.h`,
    // `xess_d3d12.h`).
    let api = unsafe {
        Api {
            _module: lib,
            create: std::mem::transmute::<usize, CreateContext>(export(module, c"xessD3D12CreateContext")?),
            build: std::mem::transmute::<usize, BuildPipelines>(export(module, c"xessD3D12BuildPipelines")?),
            init: std::mem::transmute::<usize, Init>(export(module, c"xessD3D12Init")?),
            execute: std::mem::transmute::<usize, Execute>(export(module, c"xessD3D12Execute")?),
            destroy: std::mem::transmute::<usize, DestroyContext>(export(module, c"xessDestroyContext")?),
            velocity_scale: std::mem::transmute::<usize, SetPair>(export(module, c"xessSetVelocityScale")?),
            exposure_multiplier: std::mem::transmute::<usize, SetOne>(export(module, c"xessSetExposureMultiplier")?),
            logging: std::mem::transmute::<usize, SetLogging>(export(module, c"xessSetLoggingCallback")?),
        }
    };
    let mut version = Version::default();
    // SAFETY: the export, of this signature; it writes the version.
    let result = unsafe { std::mem::transmute::<usize, GetVersion>(get_version)(&mut version) };
    let version = if result == SUCCESS {
        format!("{}.{}.{}", version.major, version.minor, version.patch)
    } else {
        "?".to_owned()
    };
    // A context made and dropped: the runtime says here whether the card
    // takes XeSS (an unsupported device or driver is refused at once).
    let mut probe: Handle = std::ptr::null_mut();
    // SAFETY: the host device and an out pointer.
    let result = unsafe { (api.create)(host.device.as_raw(), &mut probe) };
    if result < SUCCESS || probe.is_null() {
        return Err(format!("XeSS {version} at {path} takes no context on this card ({})", result_name(result)));
    }
    // SAFETY: the context just made.
    unsafe { (api.destroy)(probe) };
    let _ = API.set(api);
    let _ = VERSION.set(version.clone());
    Ok(format!("XeSS {version} at {path}"))
}

fn result_name(result: i32) -> String {
    let name = match result {
        1 => "warning: nonexisting folder",
        2 => "warning: old driver",
        0 => "success",
        -1 => "unsupported device",
        -2 => "unsupported driver",
        -3 => "uninitialized",
        -4 => "invalid argument",
        -5 => "device out of memory",
        -6 => "device error",
        -7 => "not implemented",
        -8 => "invalid context",
        -9 => "operation in progress",
        -10 => "unsupported",
        -11 => "cannot load library",
        -12 => "wrong call order",
        _ => "unknown",
    };
    format!("{result}, {name}")
}

/// The runtime's messages, warnings and errors, into the log.
unsafe extern "C" fn log(message: *const std::ffi::c_char, level: i32) {
    if message.is_null() {
        return;
    }
    // SAFETY: a terminated string the runtime passes for the call.
    let text = unsafe { std::ffi::CStr::from_ptr(message) }.to_string_lossy();
    if level >= 3 {
        tracing::error!("XeSS: {text}");
    } else {
        tracing::warn!("XeSS: {text}");
    }
}

/// `xess_quality_settings_t` for a ratio of output to render size: the
/// preset whose range of input sizes (`xess_sr_developer_guide`, "Dynamic
/// Input Resolution", XeSS 1.3 and later) holds it, the tightest first.
fn preset(ratio: f32) -> (i32, &'static str) {
    match ratio {
        r if r <= 1.01 => (106, "native anti-aliasing"),
        r if r <= 1.51 => (104, "ultra quality"),
        r if r <= 1.71 => (103, "quality"),
        r if r <= 2.01 => (102, "balanced"),
        r if r <= 2.31 => (101, "performance"),
        _ => (100, "ultra performance"),
    }
}

/// A context of the runtime's, destroyed when the last list that recorded
/// with it has run (each holds a share).
struct Runtime {
    handle: Handle,
    /// What the context runs with, once initialised: its init flags, and
    /// the last velocity scale and exposure multiplier set.
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    built_flags: Option<u32>,
    initialised: Option<u32>,
    init_failed: bool,
    velocity_scale: [f32; 2],
    exposure_multiplier: f32,
    /// Only a successful immediately preceding dispatch preserves history.
    evaluated: bool,
}

fn needs_build(built_flags: Option<u32>, init_flags: u32) -> bool {
    built_flags != Some(init_flags)
}

fn should_skip_init(init_failed: bool) -> bool {
    init_failed
}

fn sizes_match(render: [u32; 2], upscale: [u32; 2], max_render: [u32; 2], output: [u32; 2]) -> bool {
    upscale == output
        && !render.contains(&0)
        && !upscale.contains(&0)
        && render[0] <= max_render[0]
        && render[1] <= max_render[1]
}

// SAFETY: the runtime's context is used under `state`'s lock alone.
unsafe impl Send for Runtime {}
unsafe impl Sync for Runtime {}

impl Drop for Runtime {
    fn drop(&mut self) {
        if let Some(api) = API.get() {
            // SAFETY: a context the runtime made; no list that recorded
            // with it is still to run (each held a share).
            unsafe { (api.destroy)(self.handle) };
            DESTROYED.fetch_add(1, Relaxed);
        }
    }
}

/// The XeSS side of a context the title made: none where the runtime
/// refused it.
pub(crate) struct Context {
    runtime: Mutex<Slot>,
    /// The title's create flags, largest render size and output size.
    flags: u32,
    max_render: [u32; 2],
    output: [u32; 2],
    quality: i32,
}

#[derive(Default)]
struct Slot {
    current: Option<Arc<Runtime>>,
    // Failed initialization must never reuse a partially built context.
    retry: Option<(u32, u8)>,
}

impl Slot {
    fn defer(&mut self, flags: u32) -> bool {
        if let Some((failed, left)) = &mut self.retry
            && *failed == flags && *left > 0 {
            *left -= 1;
            return true;
        }
        self.retry = None;
        false
    }
}

impl Context {
    pub(crate) fn skipped(&self) {
        if let Some(runtime) = &self.runtime.lock().unwrap_or_else(|e| e.into_inner()).current {
            runtime.state.lock().unwrap_or_else(|e| e.into_inner()).evaluated = false;
        }
        SKIPPED.fetch_add(1, Relaxed);
    }
}

pub(crate) struct Recorded {
    pub reset: bool,
    pub jitter: [f32; 2],
    pub output: *mut c_void,
}

impl State {
    fn needs_replacement(&self, requested: u32) -> bool {
        should_skip_init(self.init_failed) || self.initialised.is_some_and(|flags| flags != requested)
    }

    fn begin(&mut self, requested: bool) -> bool {
        let prior = std::mem::take(&mut self.evaluated);
        requested || !prior
    }
}

// Complete under the same guard as begin(). Restoration can run after
// unlocking and must never resurrect success over a newer missed dispatch.
fn finish_attempt(
    mut state: std::sync::MutexGuard<'_, State>,
    result: i32,
    recorded: Recorded,
    restore_and_hold: impl FnOnce(),
) -> Result<Recorded, i32> {
    state.evaluated = result >= SUCCESS;
    drop(state);
    restore_and_hold();
    if result < SUCCESS { Err(result) } else { Ok(recorded) }
}

fn set_changed<T: PartialEq>(cached: &mut T, value: T, set: impl FnOnce() -> i32) -> Result<(), i32> {
    if *cached != value {
        let code = set();
        if code < SUCCESS {
            return Err(code);
        }
        *cached = value;
    }
    Ok(())
}

/// The init flags for the title's create flags, with or without the
/// title's exposure texture.
fn init_flags(ffx_flags: u32, exposure_texture: bool) -> u32 {
    let mut flags = 0;
    if ffx_flags & FFX_HDR == 0 {
        flags |= LDR_INPUT_COLOR;
    }
    if ffx_flags & FFX_DISPLAY_RESOLUTION_MV != 0 {
        flags |= HIGH_RES_MV;
    }
    if ffx_flags & FFX_MV_JITTERED != 0 {
        flags |= JITTERED_MV;
    }
    if ffx_flags & FFX_DEPTH_INVERTED != 0 {
        flags |= INVERTED_DEPTH;
    }
    if exposure_texture && ffx_flags & FFX_AUTO_EXPOSURE == 0 {
        flags |= EXPOSURE_SCALE_TEXTURE;
    } else {
        flags |= ENABLE_AUTOEXPOSURE;
    }
    flags
}

/// `ffxCreateContext` for XeSS: a runtime context for the title's flags and
/// sizes (`ffxCreateContextDescUpscale`: flags at 0x10, the largest render
/// size at 0x14, the output size at 0x1C).
pub(crate) fn create(desc: *const u8) -> (Context, u32) {
    let read = |offset: usize| -> u32 {
        // SAFETY: a field of the title's description.
        unsafe { desc.add(offset).cast::<u32>().read_unaligned() }
    };
    let flags = read(0x10);
    let max_render = [read(0x14), read(0x18)];
    let output = [read(0x1C), read(0x20)];
    let ratio = (output[0] as f32 / max_render[0].max(1) as f32).max(output[1] as f32 / max_render[1].max(1) as f32);
    let (quality, quality_name) = preset(ratio);
    let mut ctx = Context { runtime: Mutex::new(Slot::default()), flags, max_render, output, quality };
    match new_runtime() {
        Ok(runtime) => ctx.runtime.get_mut().unwrap_or_else(|e| e.into_inner()).current = Some(runtime),
        Err(why) => {
            REFUSED.fetch_add(1, Relaxed);
            tracing::error!("XeSS: context creation failed: {why}");
            return (ctx, FFX_ERROR);
        }
    }
    tracing::info!(
        flags = format_args!("{flags:#x}"),
        max_render = format_args!("{}x{}", max_render[0], max_render[1]),
        output = format_args!("{}x{}", output[0], output[1]),
        preset = quality_name,
        "XeSS: the title's upscaler context made"
    );
    (ctx, FFX_OK)
}

fn new_runtime() -> Result<Arc<Runtime>, String> {
    let api = API.get().ok_or("no XeSS runtime")?;
    let host = crate::host::host().ok_or("no host device")?;
    let mut handle: Handle = std::ptr::null_mut();
    // SAFETY: the host device and a writable out pointer.
    let result = unsafe { (api.create)(host.device.as_raw(), &mut handle) };
    if result < SUCCESS || handle.is_null() {
        return Err(result_name(result));
    }
    // SAFETY: the newly created context and a process-lifetime callback.
    unsafe { (api.logging)(handle, 2, Some(log)) };
    CREATED.fetch_add(1, Relaxed);
    Ok(Arc::new(Runtime { handle, state: Mutex::new(State::default()) }))
}

fn once_failed(what: &str, result: i32) {
    FAILED.fetch_add(1, Relaxed);
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Relaxed) {
        tracing::error!(
            what,
            result = %result_name(result),
            "XeSS: a call failed; the title's upscaled picture is not written (said once; counted)"
        );
    }
}

/// What a dispatch hands XeSS, read from the title's description by
/// [`crate::dlss::dispatch`].
pub(crate) struct Dispatch {
    pub color: This,
    pub depth: This,
    pub vectors: This,
    pub exposure: This,
    pub output: This,
    /// Original FFX states: color, depth, motion, exposure, output.
    pub states: [u32; 5],
    pub jitter: [f32; 2],
    pub vectors_scale: [f32; 2],
    pub render: [u32; 2],
    pub upscale: [u32; 2],
    pub pre_exposure: f32,
    pub reset: bool,
}

/// `CINDER_XESS_JITTER=negate`, matching `dlss.rs` (trimmed, case-insensitive).
fn parse_negate_jitter(value: Option<&str>) -> bool {
    let value = value.map(std::ffi::OsStr::new);
    cinder_core::switch::word_in("CINDER_XESS_JITTER", value, &["negate"]).is_some()
}

/// The jitter as passed: the title's, or flipped (`CINDER_XESS_JITTER=negate`).
fn negate_jitter() -> bool {
    static NEGATE: OnceLock<bool> = OnceLock::new();
    *NEGATE.get_or_init(|| parse_negate_jitter(std::env::var("CINDER_XESS_JITTER").ok().as_deref()))
}

fn dispatch_state(original: u32, output: bool) -> (u32, u32) {
    let need = if output { crate::ffx::STATE_UNORDERED_ACCESS } else { crate::ffx::STATE_COMPUTE_READ };
    let before = crate::fsr::legacy_state(original);
    (before, if original & need != 0 { before } else { crate::fsr::legacy_state(need) })
}

/// Records XeSS into the title's host list where its dispatch stands. Ok:
/// recorded (the list then holds the context's share); the caller does the
/// rest a recorded upscale is followed by.
pub(crate) fn dispatch(
    ctx: &Context,
    list: &crate::host::HostList,
    state: &mut crate::draw::State,
    d: &Dispatch,
) -> Result<Recorded, ()> {
    let _zone = cinder_tracy::zone!("upscaler: XeSS execute");
    let Some(api) = API.get() else {
        ctx.skipped();
        return Err(());
    };
    if !sizes_match(d.render, d.upscale, ctx.max_render, ctx.output) {
        ctx.skipped();
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(
                render = format_args!("{}x{}", d.render[0], d.render[1]),
                upscale = format_args!("{}x{}", d.upscale[0], d.upscale[1]),
                made_for = format_args!(
                    "{}x{} to {}x{}",
                    ctx.max_render[0], ctx.max_render[1], ctx.output[0], ctx.output[1]
                ),
                "XeSS: a dispatch asks sizes the context was not made for; nothing recorded (said once; counted)"
            );
        }
        return Err(());
    }
    let named = [d.color, d.depth, d.vectors, d.exposure, d.output];
    for (i, &r) in named.iter().enumerate() {
        if !r.is_null() && (0..i).any(|j| named[j] == r && (i == 4 || d.states[j] != d.states[i])) {
            ctx.skipped();
            return Err(());
        }
    }
    let found = (
        crate::dlss::input_resource(list, d.color),
        crate::dlss::input_resource(list, d.depth),
        crate::dlss::input_resource(list, d.vectors),
        crate::dlss::output_resource(list, d.output),
    );
    let (Some(color), Some(depth), Some(vectors), Some(output)) = found else {
        ctx.skipped();
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(
                colour = found.0.is_some(),
                depth = found.1.is_some(),
                motion_vectors = found.2.is_some(),
                output = found.3.is_some(),
                "XeSS: a dispatch recorded nothing; a resource the title named has no host copy (false), and the \
                 output keeps what it had (said once; counted)"
            );
        }
        return Err(());
    };
    let exposure = crate::dlss::input_resource(list, d.exposure);
    let requested = init_flags(ctx.flags, exposure.is_some());
    let mut slot = ctx.runtime.lock().unwrap_or_else(|e| e.into_inner());
    if slot.defer(requested) {
        SKIPPED.fetch_add(1, Relaxed);
        return Err(());
    }
    let replace = slot.current.as_ref().is_none_or(|r| {
        let s = r.state.lock().unwrap_or_else(|e| e.into_inner());
        s.needs_replacement(requested)
    });
    if replace {
        slot.current = None;
        match new_runtime() {
            Ok(runtime) => slot.current = Some(runtime),
            Err(why) => {
                slot.retry = Some((requested, 60));
                tracing::warn!("XeSS: rebuilding context failed: {why}");
                return Err(());
            }
        }
    }
    let runtime = slot.current.as_ref().expect("context created above").clone();
    let mut s = runtime.state.lock().unwrap_or_else(|e| e.into_inner());
    let reset = s.begin(d.reset);
    let flags = match s.initialised {
        Some(flags) => flags,
        None => {
            let flags = requested;
            if needs_build(s.built_flags, flags) {
                // SAFETY: a context the runtime made, no pipeline library.
                let built = unsafe { (api.build)(runtime.handle, std::ptr::null_mut(), true, flags) };
                if built >= SUCCESS {
                    s.built_flags = Some(flags);
                } else {
                    s.built_flags = None;
                    s.init_failed = true;
                    slot.retry = Some((flags, 60));
                    once_failed("building pipelines", built);
                    return Err(());
                }
            }
            let params = InitParams {
                output: ctx.output,
                quality: ctx.quality,
                flags,
                creation_node_mask: 1,
                visible_node_mask: 1,
                temp_buffer_heap: std::ptr::null_mut(),
                buffer_heap_offset: 0,
                temp_texture_heap: std::ptr::null_mut(),
                texture_heap_offset: 0,
                pipeline_library: std::ptr::null_mut(),
            };
            let memory = |when| {
                if let Some(host) = crate::host::host() {
                    host.log_video_memory(when);
                }
            };
            memory("right before the XeSS context is initialised");
            // SAFETY: a context the runtime made and parameters alive for
            // the call.
            let result = unsafe { (api.init)(runtime.handle, &params) };
            memory("right after the XeSS context is initialised");
            if result < SUCCESS {
                s.init_failed = true;
                slot.retry = Some((flags, 60));
                once_failed("initialising", result);
                return Err(());
            }
            tracing::info!(
                init_flags = format_args!("{flags:#x}"),
                exposure_texture = flags & EXPOSURE_SCALE_TEXTURE != 0,
                auto_exposure = flags & ENABLE_AUTOEXPOSURE != 0,
                result = %result_name(result),
                "XeSS: context initialised"
            );
            s.initialised = Some(flags);
            flags
        }
    };
    let scale = [
        if d.vectors_scale[0] == 0.0 { 1.0 } else { d.vectors_scale[0] },
        if d.vectors_scale[1] == 0.0 { 1.0 } else { d.vectors_scale[1] },
    ];
    // SAFETY: both setters use the initialised context under its state lock.
    set_changed(&mut s.velocity_scale, scale, || unsafe {
        (api.velocity_scale)(runtime.handle, scale[0], scale[1])
    }).map_err(|code| once_failed("setting velocity scale", code))?;
    let multiplier =
        if d.pre_exposure.is_finite() && d.pre_exposure > 0.0 { 1.0 / d.pre_exposure } else { 1.0 };
    set_changed(&mut s.exposure_multiplier, multiplier, || unsafe {
        (api.exposure_multiplier)(runtime.handle, multiplier)
    }).map_err(|code| once_failed("setting exposure multiplier", code))?;
    let jitter = crate::dlss::signed_jitter(d.jitter, negate_jitter());
    let exposure_texture = if flags & EXPOSURE_SCALE_TEXTURE != 0 {
        match exposure {
            Some(e) => e.as_raw(),
            None => {
                SKIPPED.fetch_add(1, Relaxed);
                static SAID: AtomicBool = AtomicBool::new(false);
                if !SAID.swap(true, Relaxed) {
                    tracing::warn!(
                        "XeSS: a dispatch without the exposure texture the context was initialised for recorded \
                         nothing (said once; counted)"
                    );
                }
                return Err(());
            }
        }
    } else {
        std::ptr::null_mut()
    };
    let params = ExecuteParams {
        color: color.as_raw(),
        velocity: vectors.as_raw(),
        depth: depth.as_raw(),
        exposure_scale: exposure_texture,
        responsive_mask: std::ptr::null_mut(),
        output: output.as_raw(),
        jitter,
        exposure: 1.0,
        reset_history: u32::from(reset),
        input: d.render,
        color_base: [0, 0],
        velocity_base: [0, 0],
        depth_base: [0, 0],
        responsive_mask_base: [0, 0],
        reserved0: [0, 0],
        output_base: [0, 0],
        descriptor_heap: std::ptr::null_mut(),
        descriptor_heap_offset: 0,
    };
    // Resolve aliases before transitions. Owned textures have already moved
    // through HostList::uses. A repeated title input moves only once.
    let states = std::array::from_fn::<_, 5, _>(|i| dispatch_state(d.states[i], i == 4));
    let moved = std::array::from_fn::<_, 5, _>(|i| {
        let (before, after) = states[i];
        let r = named[i];
        !r.is_null() && (i != 3 || exposure.is_some()) && !named[..i].contains(&r)
            && crate::barriers::state_layout(before) != crate::barriers::state_layout(after)
            && crate::resource::host_side(r).is_some_and(|(copy, _)| copy.rest().is_none())
    });
    for (i, (from, to)) in states.iter().copied().enumerate() {
        if moved[i] {
            crate::barriers::title_transition(list, named[i] as usize, u32::MAX, from, to);
        }
    }
    crate::dlss::submitted_jitter(jitter);
    crate::cardzones::own(list, "layer: upscaler (XeSS)");
    // SAFETY: an initialised context, an open host list and live host
    // resources in the states the runtime asks.
    let result = unsafe { (api.execute)(runtime.handle, list.list.as_raw(), &params) };
    let recorded = finish_attempt(s, result, Recorded { reset, jitter, output: output.as_raw() }, || {
        // The runtime may have recorded commands even on failure.
        state.after_foreign(list);
        list.hold(Box::new(runtime.clone()));
    });
    drop(slot);
    if let Ok(rec) = &recorded {
        if crate::nr::asked() || crate::nr::holds() {
            let inputs = crate::nr::Inputs {
                output: rec.output, depth: depth.as_raw(), vectors: vectors.as_raw(),
                exposure: exposure.map_or(std::ptr::null_mut(), |e| e.as_raw()),
                render: d.render, upscale: d.upscale, vectors_scale: d.vectors_scale,
                pre_exposure: d.pre_exposure, reset: rec.reset,
                hdr: ctx.flags & FFX_HDR != 0,
                auto_exposure: ctx.flags & FFX_AUTO_EXPOSURE != 0,
                depth_inverted: ctx.flags & FFX_DEPTH_INVERTED != 0,
                vectors_at_output: ctx.flags & FFX_DISPLAY_RESOLUTION_MV != 0,
            };
            let out = crate::nr::Named { resource: d.output, state: states[4].1 };
            let exp = crate::nr::Named { resource: d.exposure, state: states[3].1 };
            if crate::nr::after_upscaler(list, out, exp, inputs) {
                state.after_foreign(list);
            }
        }
        crate::sharpen::record(list, state, rec.output, ctx.flags & FFX_HDR != 0, Some(d.upscale));
    }
    // Even a failed Execute can have recorded work.
    for (i, (from, to)) in states.iter().copied().enumerate().rev() {
        if moved[i] {
            crate::barriers::title_transition(list, named[i] as usize, u32::MAX, to, from);
        }
    }
    let rec = recorded.map_err(|code| once_failed("executing", code))?;
    EVALUATED.fetch_add(1, Relaxed);
    Ok(rec)
}

/// The XeSS part of the upscaler's report line (diagnostics builds).
#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) -> String {
    let per = |v: &AtomicU64| v.swap(0, Relaxed) as f64 / frames;
    format!(
        "XeSS {:.2} executed, {:.2} failed, {:.2} with nothing recorded; since the start {} contexts made, {} \
         destroyed, {} refused",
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
    use super::*;

    #[test]
    fn failures_cut_only_the_affected_history_until_success() {
        let mut a = State::default();
        let mut b = State::default();
        assert!(a.begin(false));
        a.evaluated = true;
        assert!(!a.begin(false));
        a.evaluated = true;
        assert!(a.begin(true));
        assert!(a.begin(false));
        assert!(a.begin(false));
        a.evaluated = true;
        assert!(b.begin(false));
        assert!(!a.begin(false));
        assert!(a.begin(false));
    }

    #[test]
    fn every_execute_restores_and_holds_and_only_success_publishes_guides() {
        let state = Mutex::new(State::default());
        let jitter = [-0.25, 0.125];
        let mut holds = 0;
        for (index, (result, requested, expected)) in [
            (0, false, true), (1, false, false), (-1, true, true), (-2, false, true),
            (0, false, true), (0, false, false), (0, false, true),
        ].into_iter().enumerate() {
            let mut guard = state.lock().unwrap();
            let reset = guard.begin(requested);
            assert_eq!(reset, expected);
            let recorded = finish_attempt(guard, result, Recorded { reset, jitter, output: std::ptr::null_mut() }, || {
                holds += 1;
                // A later recorder can miss before this recorder returns.
                if index == 5 { state.try_lock().unwrap().evaluated = false; }
            });
            assert_eq!(holds, index + 1);
            assert_eq!(recorded.is_ok(), result >= SUCCESS);
            if let Ok(guides) = recorded {
                assert_eq!((guides.reset, guides.jitter), (expected, jitter));
            }
        }
    }

    #[test]
    fn rejected_setters_are_retried() {
        let mut cached = 1.0;
        assert_eq!(set_changed(&mut cached, 2.0, || -1), Err(-1));
        assert_eq!(cached, 1.0);
        assert_eq!(set_changed(&mut cached, 2.0, || 1), Ok(()));
        assert_eq!(cached, 2.0);
        assert_eq!(set_changed(&mut cached, 2.0, || panic!()), Ok(()));
    }

    #[test]
    fn presets_hold_the_title_ratios() {
        assert_eq!(preset(1.0).0, 106);
        assert_eq!(preset(1.5).0, 104); // quality, 2/3
        assert_eq!(preset(1.0 / 0.58).0, 102); // balanced
        assert_eq!(preset(2.0).0, 102); // performance, 1/2
        assert_eq!(preset(3.0).0, 100); // ultra performance, 1/3
    }

    #[test]
    fn flags_follow_the_title() {
        // The title's 0x29: HDR, inverted depth, auto exposure.
        assert_eq!(init_flags(0x29, false), INVERTED_DEPTH | ENABLE_AUTOEXPOSURE);
        assert_eq!(init_flags(0x29, true), INVERTED_DEPTH | ENABLE_AUTOEXPOSURE);
        assert_eq!(init_flags(FFX_DEPTH_INVERTED, true), LDR_INPUT_COLOR | INVERTED_DEPTH | EXPOSURE_SCALE_TEXTURE);
        // Manual exposure without texture falls back to auto exposure.
        assert_eq!(init_flags(FFX_HDR | FFX_DEPTH_INVERTED, false), INVERTED_DEPTH | ENABLE_AUTOEXPOSURE);
    }

    #[test]
    fn dispatch_uses_real_states_and_bounded_init_backoff() {
        use crate::ffx::{STATE_COMPUTE_READ, STATE_UNORDERED_ACCESS};
        assert_eq!(dispatch_state(STATE_UNORDERED_ACCESS, false), (8, 0x40));
        assert_eq!(dispatch_state(STATE_COMPUTE_READ, true), (0x40, 8));
        assert_eq!(dispatch_state(STATE_COMPUTE_READ | (1 << 3), false), (0xc0, 0xc0));
        let with = init_flags(0, true);
        let without = init_flags(0, false);
        assert_ne!(with, without);
        let mut state = State::default();
        assert!(!state.needs_replacement(with));
        for (current, next) in [(with, without), (without, with)] {
            state.initialised = Some(current);
            assert!(!state.needs_replacement(current));
            assert!(state.needs_replacement(next));
        }
        state.init_failed = true;
        assert!(state.needs_replacement(without));
        let mut slot = Slot { current: None, retry: Some((with, 2)) };
        assert!(slot.defer(with));
        assert!(slot.defer(with));
        assert!(!slot.defer(with));
        slot.retry = Some((with, 60));
        assert!(!slot.defer(without));
        assert_eq!(init_flags(FFX_AUTO_EXPOSURE, true), init_flags(FFX_AUTO_EXPOSURE, false));
    }

    #[test]
    fn build_and_init_gates_prevent_mismatch_and_retry_spam() {
        let predicted = init_flags(FFX_HDR | FFX_DEPTH_INVERTED, true);
        let actual_no_exp = init_flags(FFX_HDR | FFX_DEPTH_INVERTED, false);
        assert!(needs_build(None, predicted));
        assert!(needs_build(Some(predicted), actual_no_exp));
        assert!(!needs_build(Some(predicted), predicted));

        assert!(!should_skip_init(false));
        assert!(should_skip_init(true));

        assert!(sizes_match([1280, 720], [1920, 1080], [1280, 720], [1920, 1080]));
        assert!(sizes_match([960, 540], [1920, 1080], [1280, 720], [1920, 1080]));
        assert!(!sizes_match([1920, 1080], [1920, 1080], [1280, 720], [1920, 1080]));
        assert!(!sizes_match([1280, 720], [2560, 1440], [1280, 720], [1920, 1080]));
        assert!(!sizes_match([0, 720], [1920, 1080], [1280, 720], [1920, 1080]));
        assert!(!sizes_match([1280, 720], [1920, 0], [1280, 720], [1920, 0]));
    }

    #[test]
    fn negate_jitter_trims_and_ignores_case() {
        assert!(parse_negate_jitter(Some("negate")));
        assert!(parse_negate_jitter(Some(" NEGATE \r\n")));
        assert!(!parse_negate_jitter(None));
        assert!(!parse_negate_jitter(Some("")));
        assert!(!parse_negate_jitter(Some("on")));
        assert!(!parse_negate_jitter(Some("negated")));
    }
}