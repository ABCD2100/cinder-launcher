//! Native DX12 XeSS-FG 2x and XeLL. ABI: intel/xess v3.0.2, pack(8).
//! Only the explicitly selected backend loads the two runtime DLLs.
use std::ffi::c_void;
use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};
use windows::Win32::{
    Foundation::HWND,
    Graphics::{
        Direct3D12::*,
        Dxgi::{Common::DXGI_FORMAT_R8G8B8A8_UNORM, *},
    },
};
use windows::core::{GUID, Interface};

type Handle = usize;
type Result<T> = std::result::Result<T, String>;

#[repr(C)]
#[derive(Default)]
struct Init {
    chain: usize,
    flags: u32,
    interpolations: u32,
    creation: u32,
    visible: u32,
    buffer: usize,
    buffer_offset: u64,
    texture: usize,
    texture_offset: u64,
    library: usize,
    ui: u32,
}

// XeSS SDK 3.0.2, xefg_swapchain_properties_t (pack 8).
#[repr(C)]
#[derive(Default)]
struct Properties {
    descriptors: u32,
    buffers: u64,
    textures: u64,
    constants: u64,
    max_interpolations: u32,
}

#[repr(C)]
struct Resource {
    kind: u32,
    validity: u32,
    base: [u32; 2],
    size: [u32; 2],
    resource: *mut c_void,
    state: D3D12_RESOURCE_STATES,
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct Constants {
    pub view: [[f32; 4]; 4],
    pub projection: [[f32; 4]; 4],
    pub jitter: [f32; 2],
    pub scale: [f32; 2],
    pub reset: u32,
    pub ms: f32,
}

#[repr(C)]
#[derive(Default)]
struct Status {
    frames: u32,
    result: i32,
    enabled: u32,
}

type Create = unsafe extern "C" fn(*mut c_void, *mut Handle) -> i32;
type Destroy = unsafe extern "C" fn(Handle) -> i32;
type Set = unsafe extern "C" fn(Handle, u32) -> i32;
struct Api {
    create: Create,
    properties: Option<unsafe extern "C" fn(Handle, *mut Properties) -> i32>,
    parameters: Option<unsafe extern "C" fn(Handle, *mut Init) -> i32>,
    destroy: Destroy,
    link: unsafe extern "C" fn(Handle, Handle) -> i32,
    init: unsafe extern "C" fn(
        Handle,
        HWND,
        *const DXGI_SWAP_CHAIN_DESC1,
        *const c_void,
        *mut c_void,
        *mut c_void,
        *const Init,
    ) -> i32,
    get: unsafe extern "C" fn(Handle, *const GUID, *mut *mut c_void) -> i32,
    enable: Set,
    tag: unsafe extern "C" fn(Handle, *mut c_void, u32, *const Resource) -> i32,
    constants: unsafe extern "C" fn(Handle, u32, *const Constants) -> i32,
    present_id: Set,
    status: unsafe extern "C" fn(Handle, *mut Status) -> i32,
    ll_create: Create,
    ll_destroy: Destroy,
    mode: unsafe extern "C" fn(Handle, *const [u32; 2]) -> i32,
    sleep: Set,
    marker: unsafe extern "C" fn(Handle, u32, u32) -> i32,
    module: *mut c_void,
}

// SAFETY: loaded DLL base handle is process-lifetime and immutable.
unsafe impl Send for Api {}
unsafe impl Sync for Api {}

fn parse_multiplier(raw: Option<&str>) -> u32 {
    match raw.map(str::trim) {
        Some("3") => 3,
        Some("4") => 4,
        Some("6") => 6,
        _ => 2,
    }
}

pub(crate) fn startup_multiplier() -> u32 {
    let raw = std::env::var("CINDER_XEFG_MULT").or_else(|_| std::env::var("LARP_XESS_FG")).ok();
    parse_multiplier(raw.as_deref())
}

// An unconfirmed provider teardown cannot be repaired by another initializer.
static UNSAFE_REUSE: AtomicBool = AtomicBool::new(false);
pub(crate) fn quarantine() {
    UNSAFE_REUSE.store(true, Ordering::Release);
    tracing::error!("XeSS-FG: SDK cleanup unconfirmed; no further provider calls this run");
}

fn with_fallback<T>(mult: u32, permitted: bool, mut attempt: impl FnMut(u32) -> Result<T>) -> Result<T> {
    if !permitted || !matches!(mult, 3 | 4 | 6) { return attempt(2); }
    // attempt owns all provisional resources. Its Drop runs before retry.
    attempt(mult).or_else(|why| {
        if UNSAFE_REUSE.load(Ordering::Acquire) { return Err(why); }
        tracing::warn!(requested = mult, %why, "XeSS-FG: retrying stock 2x once");
        attempt(2)
    })
}

fn directory() -> Result<std::path::PathBuf> {
    let mut path = std::env::current_exe().map_err(|e| e.to_string())?;
    path.pop();
    Ok(path)
}

pub(crate) fn available() -> Result<u32> {
    if crate::host::on_wine() {
        return Err("XeSS-FG requires native Windows".into());
    }
    let dir = directory()?;
    for file in ["libxell.dll", "libxess_fg.dll"] {
        if !dir.join(file).is_file() {
            return Err(format!("missing {file} beside cinder.exe"));
        }
    }
    Ok(1)
}

fn load() -> Result<Api> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::LibraryLoader::{
        GetProcAddress, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
        LoadLibraryExW,
    };
    let module = |file: &str| {
        let path: Vec<_> = directory()?
            .join(file)
            .as_os_str()
            .encode_wide()
            .chain([0])
            .collect();
        // SAFETY: absolute path; process-lifetime modules, no working-directory lookup.
        let m = unsafe {
            LoadLibraryExW(
                path.as_ptr(),
                std::ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
            )
        };
        if m.is_null() {
            Err(format!("{file}: {}", std::io::Error::last_os_error()))
        } else {
            Ok(m)
        }
    };
    // Keep successful loads for the process lifetime, including partial
    // success. A later explicit selection may retry a failed load.
    static LL_MODULE: OnceLock<usize> = OnceLock::new();
    static FG_MODULE: OnceLock<usize> = OnceLock::new();
    let cached = |slot: &OnceLock<usize>, file| -> Result<*mut c_void> {
        if let Some(&handle) = slot.get() { return Ok(handle as _); }
        let handle = module(file)?;
        let _ = slot.set(handle as usize);
        Ok(handle)
    };
    let ll = cached(&LL_MODULE, "libxell.dll")?;
    let fg = cached(&FG_MODULE, "libxess_fg.dll")?;
    macro_rules! bind {
        ($module:expr, $name:literal) => {{
            // SAFETY: signatures above mirror the SDK headers; no calls through a missing export.
            unsafe {
                let ptr = GetProcAddress($module, concat!($name, "\0").as_ptr())
                    .ok_or_else(|| format!("missing {}", $name))?;
                std::mem::transmute::<unsafe extern "system" fn() -> isize, _>(ptr)
            }
        }};
    }
    // Optional diagnostics must not turn older providers into load failures.
    macro_rules! query {
        ($name:literal, $ty:ty) => {{
            // SAFETY: both exports take a context and a pointer to an output structure.
            unsafe {
                GetProcAddress(fg, concat!($name, "\0").as_ptr()).map(|p|
                    std::mem::transmute::<_, unsafe extern "C" fn(Handle, *mut $ty) -> i32>(p))
            }
        }};
    }
    Ok(Api {
        properties: query!("xefgSwapChainGetProperties", Properties),
        parameters: query!("xefgSwapChainD3D12GetInitializationParameters", Init),
        create: bind!(fg, "xefgSwapChainD3D12CreateContext"),
        destroy: bind!(fg, "xefgSwapChainDestroy"),
        link: bind!(fg, "xefgSwapChainSetLatencyReduction"),
        init: bind!(fg, "xefgSwapChainD3D12InitFromSwapChainDesc"),
        get: bind!(fg, "xefgSwapChainD3D12GetSwapChainPtr"),
        enable: bind!(fg, "xefgSwapChainSetEnabled"),
        tag: bind!(fg, "xefgSwapChainD3D12TagFrameResource"),
        constants: bind!(fg, "xefgSwapChainTagFrameConstants"),
        present_id: bind!(fg, "xefgSwapChainSetPresentId"),
        status: bind!(fg, "xefgSwapChainGetLastPresentStatus"),
        ll_create: bind!(ll, "xellD3D12CreateContext"),
        ll_destroy: bind!(ll, "xellDestroyContext"),
        mode: bind!(ll, "xellSetSleepMode"),
        sleep: bind!(ll, "xellSleep"),
        marker: bind!(ll, "xellAddMarkerData"),
        module: fg,
    })
}

fn supported(result: i32, properties: &Properties) -> Option<u32> {
    (result == 0).then_some(properties.max_interpolations)
}

fn init_reason(code: i32) -> &'static str {
    match code {
        -1 => "unsupported device",
        -2 => "unsupported driver",
        -4 => "invalid argument",
        -5 => "device out of memory",
        -10 => "unsupported configuration",
        -15 => "latency reduction unsupported",
        -18 => "DXGI invalid call",
        _ => "see XeFG result code",
    }
}

#[test]
fn properties_require_a_successful_query() {
    assert_eq!(std::mem::size_of::<Properties>(), 40);
    assert_eq!(std::mem::offset_of!(Properties, max_interpolations), 32);
    assert_eq!(std::mem::size_of::<Init>(), 72);
    assert_eq!(std::mem::offset_of!(Init, interpolations), 12);
    let mut p = Properties::default();
    assert_eq!(supported(-4, &p), None);
    assert_eq!(supported(0, &p), Some(0));
    p.max_interpolations = 1;
    assert_eq!(supported(0, &p), Some(1));
    assert_eq!(supported(3, &p), None);
    assert_eq!(init_reason(-4), "invalid argument");
}

fn check(call: &str, result: i32) -> Result<()> {
    if result == 0 {
        Ok(())
    } else {
        Err(format!("{call}: {result}"))
    }
}

static CHAIN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub(crate) fn chain() -> u32 {
    if active() { CHAIN.load(Ordering::Acquire) } else { 0 }
}

struct Latency {
    chain: u32,
    api: &'static Api,
    handle: Handle,
}
impl Drop for Latency {
    fn drop(&mut self) {
        // SAFETY: last reference, including the one owned by the FG context.
        unsafe {
            let result = (self.api.ll_destroy)(self.handle);
            if result != 0 {
                tracing::error!(result, "XeLL destroy failed");
                quarantine();
            }
        }
    }
}

static LL: Mutex<Option<Arc<Latency>>> = Mutex::new(None);
static ACTIVE: AtomicBool = AtomicBool::new(false);

pub(crate) fn active() -> bool {
    ACTIVE.load(Ordering::Acquire)
}

fn latency() -> Option<Arc<Latency>> {
    if !active() {
        return None;
    }
    LL.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

// Report each step once per window, including the first observed SDK code.
// Atomic counters keep the tick thread independent from the presenter lock.
static FAILURES: [std::sync::atomic::AtomicU32; 8] =
    [const { std::sync::atomic::AtomicU32::new(0) }; 8];
const STEPS: [&str; 8] = ["no_handle", "Sleep", "SimulationStart", "SimulationEnd",
    "SubmitStart", "SubmitEnd", "PresentStart", "PresentEnd"];

fn diagnostic(step: usize, chain: u32, id: u32, code: Option<i32>) -> bool {
    if code == Some(0) { return true; }
    if FAILURES[step].fetch_add(1, Ordering::Relaxed) == 0 {
        tracing::warn!(chain, id, step = STEPS[step], ?code, "XeLL call failed");
    }
    false
}

// Never hold LL across xellSleep: another thread has to finish the previous Present.
pub(crate) fn begin(chain: u32, id: u32) -> bool {
    let Some(ll) = latency().filter(|ll| ll.chain == chain) else {
        return diagnostic(0, chain, id, None);
    };
    // SAFETY: the Arc pins XeLL throughout both calls.
    unsafe {
        diagnostic(1, chain, id, Some((ll.api.sleep)(ll.handle, id)))
            && diagnostic(2, chain, id, Some((ll.api.marker)(ll.handle, id, 0)))
    }
}

pub(crate) fn mark(chain: u32, id: u32, kind: u32) -> bool {
    if kind > 5 { return false; }
    let Some(ll) = latency().filter(|ll| ll.chain == chain) else {
        return diagnostic(0, chain, id, None);
    };
    // SAFETY: XeLL and the layer's marker kinds both use 0..=5.
    diagnostic(kind as usize + 2, chain, id, Some(unsafe { (ll.api.marker)(ll.handle, id, kind) }))
}

impl Status {
    fn interpolated(&self) -> u32 {
        if self.result == 0 && self.enabled != 0 && self.frames <= 6 {
            self.frames.saturating_sub(1)
        } else { 0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Action { History, Toggle, Rebuild, Exhausted }

#[derive(Default)]
struct Recovery {
    stage: u8,
    attempts: u8,
    since: Option<Instant>,
    last: Option<Instant>,
    cooldown: Option<Instant>,
    streak: u32,
    pending: Option<Action>,
}

impl Recovery {
    fn interrupt(&mut self) {
        self.since = None;
        self.streak = 0;
        self.last = None;
        self.pending = None;
    }

    fn observe(&mut self, now: Instant, eligible: bool, generated: bool) -> Option<Action> {
        if self.stage >= 4 { return None; }
        if generated {
            // A separate future outage must first try the cheap steps again.
            // Do not replenish the chain's finite attempt budget.
            self.stage = 0;
        }
        if !eligible || generated || self.cooldown.is_some_and(|until| now < until) {
            self.interrupt();
            return None;
        }
        if self.last.is_some_and(|t| now.duration_since(t) > Duration::from_millis(500)) {
            self.interrupt();
        }
        self.last = Some(now);
        self.streak += 1;
        let since = *self.since.get_or_insert(now);
        if self.streak < 30 || now.duration_since(since) < Duration::from_secs(1) {
            return None;
        }
        let action = match self.stage {
            _ if self.attempts >= 3 => Action::Exhausted,
            0 => Action::History,
            1 => Action::Toggle,
            2 => Action::Rebuild,
            3 => Action::Exhausted,
            _ => return None,
        };
        self.interrupt();
        self.last = Some(now);
        self.pending = Some(action);
        Some(action)
    }

    fn pending_at(&self, now: Instant) -> Option<Action> {
        self.pending.filter(|_| self.last.is_some_and(|at| now.duration_since(at) <= Duration::from_millis(500)))
    }

    // An interruption before the next qualified frame cancels the
    // request without spending a step or skipping straight to rebuild.
    fn applied(&mut self, now: Instant) {
        if let Some(action) = self.pending.take() {
            self.stage = if action == Action::Exhausted { 4 } else { self.stage + 1 };
            self.attempts += 1;
            self.cooldown = Some(now + Duration::from_secs(2));
        }
    }
}

// A missing SDK marker must invalidate temporal history, but the resulting
// warmup on the next valid frame is not evidence that XeLL recovered.
#[derive(Default)]
struct MarkerLoss {
    since: Option<Instant>,
    last: Option<Instant>,
    faults: u32,
}

impl MarkerLoss {
    fn observe(&mut self, now: Instant, fault: bool, eligible: bool, recovery: &Recovery) -> Option<Action> {
        if self.last.is_some_and(|last| now.duration_since(last) > Duration::from_millis(500)) {
            *self = Self::default();
        }
        if !eligible || recovery.cooldown.is_some_and(|until| now < until) {
            *self = Self::default();
            return None;
        }
        self.last = Some(now);
        if !fault { return None; }
        self.faults += 1;
        let start = *self.since.get_or_insert(now);
        if self.faults < 15 || now.duration_since(start) < Duration::from_secs(1) { return None; }
        // History resets and enable toggles cannot repair the XeLL context.
        Some(if recovery.attempts >= 3 { Action::Exhausted } else { Action::Rebuild })
    }
}

#[derive(Default)]
struct Window {
    requested: u32,
    valid: u32,
    marked: u32,
    gap: u32,
    restart: u32,
    title: u32,
    color: u32,
    warm: u32,
    generated: u64,
    longest: u32,
    recovered: u32,
}

pub(crate) struct Proxy {
    stats: Window,
    since: Instant,
    waiting: bool,
    transition: Option<Instant>,
    recovery: Recovery,
    loss: MarkerLoss,
    marker_bypass: bool,
    missed: u32,
    eligible: bool,
    pub(crate) extra: u32,
    api: &'static Api,
    handle: Handle,
    ll: Arc<Latency>,
    enabled: bool,
    confirmed: bool,
    pub(crate) multiplier: u32,
    pub(crate) request: crate::dlssfg::Request,
    unlocked: bool,
    paced: bool,
}

impl Proxy {
    pub(crate) fn create(
        device: &ID3D12Device,
        factory: &IDXGIFactory2,
        queue: &ID3D12CommandQueue,
        hwnd: HWND,
        desc: &DXGI_SWAP_CHAIN_DESC1,
        request: crate::dlssfg::Request,
    ) -> Result<(IDXGISwapChain3, Self)> {
        let requested = crate::dlssfg::xe_attempt(request);
        if requested > 2 && !crate::xeunlock::enabled() {
            tracing::info!(requested, "XeSS-FG: patch not permitted, using stock 2x");
        }
        if UNSAFE_REUSE.load(Ordering::Acquire) {
            return Err("provider teardown unconfirmed".into());
        }
        with_fallback(requested, crate::xeunlock::enabled(), |mult| {
            tracing::info!(requested, multiplier = mult, interpolations = mult - 1, "XeSS-FG: initializing");
            let result = Self::try_create(device, factory, queue, hwnd, desc, request, mult);
            if mult == 2 && request.multiplier() > 2 { crate::dlssfg::xe_fallback(request); }
            result
        })
    }

    fn try_create(
        device: &ID3D12Device,
        factory: &IDXGIFactory2,
        queue: &ID3D12CommandQueue,
        hwnd: HWND,
        desc: &DXGI_SWAP_CHAIN_DESC1,
        request: crate::dlssfg::Request,
        multiplier: u32,
    ) -> Result<(IDXGISwapChain3, Self)> {
        if desc.Format != DXGI_FORMAT_R8G8B8A8_UNORM {
            return Err("requires 8-bit SDR".into());
        }
        static API: OnceLock<Api> = OnceLock::new();
        // Creation is serialized by the presenter, cache successes only.
        if API.get().is_none() { let _ = API.set(load()?); }
        let api = API.get().expect("loaded API");
        let mut ll = 0;
        let mut handle = 0;
        // SAFETY: the device and direct queue outlive the presenter. Intel owns the native
        // chain; GetSwapChainPtr returns one owned COM reference to its proxy.
        unsafe {
            check("XeLL create", (api.ll_create)(device.as_raw(), &mut ll))?;
            if ll == 0 { return Err("XeLL create: null handle".into()); }
            #[allow(deprecated)] // MSRV predates try_update.
            let chain = CHAIN.fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                Some(n % 0x3fff_ffff + 1)
            }).unwrap() % 0x3fff_ffff + 1;
            let ll = Arc::new(Latency { api, handle: ll, chain });
            check("XeFG create", (api.create)(device.as_raw(), &mut handle))?;
            if handle == 0 { return Err("XeFG create: null handle".into()); }
            let mut proxy = Self {
                api,
                handle,
                ll,
                enabled: false,
                confirmed: false,
                stats: Window::default(),
                since: Instant::now(),
                waiting: false,
                transition: None,
                recovery: Recovery::default(),
                loss: MarkerLoss::default(),
                marker_bypass: false,
                missed: 0,
                eligible: false,
                extra: 0,
                multiplier,
                request,
                unlocked: false,
                paced: false,
            };
            check("XeLL link", (api.link)(handle, proxy.ll.handle))?;
            check("XeLL low latency", (api.mode)(proxy.ll.handle, &[0, 1]))?;
            // Inverted depth, unjittered render-resolution motion, automatic UI mode.
            let interpolations = multiplier - 1;
            // Only inspect the unmodified standard provider. A failed query is
            // not evidence of a zero limit, and never authorizes another rate.
            if multiplier == 2 {
                if let Some(query) = api.properties {
                    let mut props = Properties::default();
                    let result = query(handle, &mut props);
                    let limit = supported(result, &props);
                    tracing::info!(chain, result, ?limit, interpolations, "XeFG GetProperties (extra frames)");
                    if limit == Some(0) {
                        return Err("XeFG reports no supported interpolations".into());
                    }
                } else {
                    tracing::info!(chain, "XeFG GetProperties unavailable");
                }
            }
            if multiplier > 2 {
                let note = crate::xeunlock::apply(api.module, interpolations)?;
                proxy.unlocked = true;
                proxy.paced = crate::xepacing::install(api.module);
                if UNSAFE_REUSE.load(Ordering::Acquire) { return Err("pacing setup failed".into()); }
                tracing::info!(multiplier, note, pacing = proxy.paced, "XeSS-FG: multi-frame unlock applied");
            }
            crate::xepacing::reset_feedback();
            let init = Init {
                flags: 1,
                interpolations,
                ..Default::default()
            };
            let result = (api.init)(
                handle, hwnd, desc, std::ptr::null(), queue.as_raw(), factory.as_raw(), &init,
            );
            if result != 0 {
                tracing::warn!(chain, result, reason = init_reason(result), interpolations,
                    width = desc.Width, height = desc.Height, format = desc.Format.0, flags = init.flags,
                    "XeFG InitFromSwapChainDesc failed");
                check("XeFG init", result)?;
            }
            // Still unpublished, so neither destruction nor another init can race this read.
            if multiplier == 2 && let Some(query) = api.parameters {
                let mut actual = Init::default();
                let result = query(handle, &mut actual);
                let initialized = (result == 0).then_some(actual.interpolations);
                tracing::info!(chain, result, ?initialized, "XeFG initialization parameters (extra frames)");
            }
            let mut raw = std::ptr::null_mut();
            let result = (api.get)(handle, &IDXGISwapChain3::IID, &mut raw);
            check("XeFG swap chain", result)?;
            if raw.is_null() {
                return Err("null XeFG proxy".into());
            }
            let chain = IDXGISwapChain3::from_raw(raw);
            *LL.lock().unwrap_or_else(|e| e.into_inner()) = Some(proxy.ll.clone());
            ACTIVE.store(true, Ordering::Release);
            tracing::info!(
                multiplier = interpolations + 1,
                "XeSS-FG: DX12 proxy and XeLL ready ({}x)",
                interpolations + 1
            );
            Ok((chain, proxy))
        }
    }

    pub(crate) fn rebuild(&self) -> bool {
        self.recovery.pending_at(Instant::now()) == Some(Action::Rebuild)
    }

    // Carry the spent budget through the host's drained chain replacement.
    pub(crate) fn rebuilt(&mut self) {
        self.stats.recovered += 1;
        self.recovery.stage = 3;
        self.recovery.attempts = 3;
        self.recovery.cooldown = Some(Instant::now() + Duration::from_secs(2));
    }

    fn report(&mut self) {
        let s = std::mem::take(&mut self.stats);
        let chain = self.ll.chain;
        let frame = crate::frame::current();
        crate::reflex::xe_report(chain, frame);
        for (step, count) in STEPS.iter().zip(&FAILURES) {
            let failures = count.swap(0, Ordering::Relaxed);
            if failures != 0 { tracing::info!(chain, step, failures, "XeLL failures in window"); }
        }
        tracing::info!(chain, frame, requested = s.requested, valid = s.valid,
            marked = s.marked, reset_gap = s.gap, reset_restart = s.restart,
            reset_title = s.title, reset_color = s.color, warmup = s.warm,
            interpolated = s.generated, longest_unconfirmed = s.longest,
            recoveries = s.recovered, stage = self.recovery.stage, "XeSS-FG window");
    }

    pub(crate) fn requested(&mut self, now: Instant) {
        if now.duration_since(self.since) >= Duration::from_secs(5) {
            self.report();
            self.since = now;
        }
        self.stats.requested += 1;
    }

    pub(crate) fn markers(&mut self, now: Instant, marked: bool, continuous: bool) {
        let fault = !marked && crate::reflex::xe_marker_fault();
        let eligible = continuous && (marked || fault) && crate::pipeline::gameplay_ready();
        self.marker_bypass = fault && eligible;
        if let Some(action) = self.loss.observe(now, fault, eligible, &self.recovery) {
            tracing::warn!(chain = self.ll.chain, faults = self.loss.faults, ?action, "XeLL marker recovery");
            self.loss = MarkerLoss::default();
            self.recovery.interrupt();
            if action == Action::Rebuild {
                self.recovery.pending = Some(action);
                self.recovery.last = Some(now);
            } else {
                crate::dlssfg::xess_failed("XeLL marker recovery exhausted");
            }
        }
        self.stats.valid += 1;
        self.stats.marked += u32::from(marked);
        let waiting = !marked;
        if self.waiting != waiting {
            self.waiting = waiting;
            if self.transition.is_none_or(|t| now.duration_since(t) >= Duration::from_secs(1)) {
                self.transition = Some(now);
                let state = if marked { "XeLL markers resumed" } else { "waiting for a game frame with XeLL markers" };
                tracing::info!(chain = self.ll.chain, frame = crate::frame::current(), "XeSS-FG: {state}");
            }
        }
    }

    pub(crate) fn history(&mut self, gap: bool, restart: bool, title: bool, color: bool) -> Result<bool> {
        self.stats.gap += u32::from(gap);
        self.stats.restart += u32::from(restart);
        self.stats.title += u32::from(title);
        self.stats.color += u32::from(color);
        self.eligible = crate::pipeline::gameplay_ready() && !(gap || restart || title || color);
        if !self.eligible {
            if gap || title || color { self.loss = MarkerLoss::default(); }
            self.recovery.interrupt();
            return Ok(false);
        }
        // A pause after the threshold must not apply an old request.
        // A rebuild not taken by the host (e.g. during a resize) also expires.
        match self.recovery.pending_at(Instant::now()) {
            Some(Action::Toggle) => {
                self.enable(false)?;
                self.enable(true)?;
            }
            Some(Action::History) => {}
            _ => {
                if self.recovery.pending.is_some() { self.recovery.interrupt(); }
                return Ok(false);
            }
        }
        self.recovery.applied(Instant::now());
        self.stats.recovered += 1;
        Ok(true)
    }

    pub(crate) fn bypass(&mut self) {
        self.missed = 0;
        if std::mem::take(&mut self.marker_bypass) {
            if self.recovery.pending != Some(Action::Rebuild) { self.recovery.interrupt(); }
        } else {
            self.loss = MarkerLoss::default();
            self.recovery.interrupt();
        }
    }

    pub(crate) fn enable(&mut self, on: bool) -> Result<()> {
        if on != self.enabled {
            // SAFETY: serialized by the presenter lock.
            check("XeFG enable", unsafe {
                (self.api.enable)(self.handle, u32::from(on))
            })?;
            self.enabled = on;
            crate::xepacing::reset_feedback();
        }
        Ok(())
    }

    pub(crate) fn frame_ms(&self, step: f32, reset: bool) -> f32 {
        crate::xepacing::frame_ms(self.multiplier, step, reset || !self.enabled)
    }

    pub(crate) fn prepare(
        &mut self,
        list: &ID3D12GraphicsCommandList,
        id: u32,
        constants: &Constants,
        depth: &ID3D12Resource,
        vectors: &ID3D12Resource,
        render: [u32; 2],
        bare: Option<(&ID3D12Resource, [u32; 2], D3D12_RESOURCE_STATES)>,
    ) -> Result<()> {
        self.prepare_with_vectors_size(list, id, constants, depth, vectors, render, render, bare)
    }

    pub(crate) fn prepare_with_vectors_size(
        &mut self,
        list: &ID3D12GraphicsCommandList,
        id: u32,
        constants: &Constants,
        depth: &ID3D12Resource,
        vectors: &ID3D12Resource,
        render: [u32; 2],
        vectors_size: [u32; 2],
        bare: Option<(&ID3D12Resource, [u32; 2], D3D12_RESOURCE_STATES)>,
    ) -> Result<()> {
        self.enable(true)?;
        crate::xepacing::note_fed_frame_time(f64::from(constants.ms));
        let tag = |kind, texture: &ID3D12Resource, size, state| {
            // ONLY_NOW: record a copy on this list. The layer reuses its inputs on the next frame.
            let resource = Resource {
                kind,
                validity: 1,
                base: [0, 0],
                size,
                resource: texture.as_raw(),
                state,
            };
            // SAFETY: open direct list; all inputs retained until its fence completes.
            check("XeFG tag", unsafe {
                (self.api.tag)(self.handle, list.as_raw(), id, &resource)
            })
        };
        tag(
            1,
            depth,
            render,
            D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
        )?;
        tag(
            2,
            vectors,
            vectors_size,
            D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
        )?;
        if let Some((color, size, state)) = bare {
            tag(0, color, size, state)?;
        }
        // SAFETY: constants have the SDK's layout. Same ID as XeLL and the tagged resources.
        unsafe {
            check(
                "XeFG constants",
                (self.api.constants)(self.handle, id, constants),
            )?;
            check("XeFG present ID", (self.api.present_id)(self.handle, id))
        }
    }

    pub(crate) fn presented(&mut self) -> Result<bool> {
        self.extra = 0;
        let mut status = Status::default();
        // SAFETY: read immediately after the one Present for this ID.
        if let Err(error) = check("XeFG status", unsafe {
            (self.api.status)(self.handle, &mut status)
        }) {
            crate::xepacing::reset_feedback();
            return Err(error);
        }
        if status.result != 0 || status.enabled == 0 || status.frames != self.multiplier {
            crate::xepacing::reset_feedback();
        }
        if status.result == 3 {
            self.stats.warm += 1;
        } else {
            check("XeFG interpolation", status.result)?;
        }
        if status.frames > self.multiplier {
            return Err(format!("XeFG invalid frame count {} for {}x", status.frames, self.multiplier));
        }
        self.extra = status.interpolated();
        let generated = self.extra != 0;
        self.stats.generated += u64::from(self.extra);
        self.missed = if generated || !self.eligible { 0 } else { self.missed + 1 };
        self.stats.longest = self.stats.longest.max(self.missed);
        if let Some(action) = self.recovery.observe(Instant::now(), self.eligible, generated) {
            tracing::warn!(chain = self.ll.chain, frame = crate::frame::current(), ?action,
                unconfirmed = self.missed, "XeSS-FG recovery");
            if action == Action::Exhausted {
                self.recovery.applied(Instant::now());
                crate::dlssfg::xess_failed("recovery budget exhausted after three attempts; reverting to 1x");
            }
        }
        if generated && self.loss.faults > 0 {
            self.loss = MarkerLoss::default();
        }
        if generated && !self.confirmed {
            tracing::info!(
                frames = status.frames,
                "XeSS-FG: first interpolated present confirmed"
            );
            self.confirmed = true;
        }
        Ok(generated)
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        if self.stats.requested != 0 { self.report(); }
        crate::xepacing::reset_feedback();
        ACTIVE.store(false, Ordering::Release);
        LL.lock().unwrap_or_else(|e| e.into_inner()).take();
        // SAFETY: host drains lists and releases all proxy COM references first.
        let result = unsafe { (self.api.destroy)(self.handle) };
        if result != 0 {
            tracing::warn!(result, "XeSS-FG: destroy failed, retaining XeLL");
            std::mem::forget(self.ll.clone());
            quarantine();
            return;
        }
        if self.paced && !crate::xepacing::uninstall(self.api.module) { quarantine(); }
        if self.unlocked && !crate::xeunlock::restore(self.api.module, self.multiplier - 1) { quarantine(); }
        if self.unlocked && !UNSAFE_REUSE.load(Ordering::Acquire) {
            tracing::info!(chain = self.ll.chain, "XeSS-FG: stock provider restored");
        }
    }
}

#[cfg(test)]
mod smoke;

#[test]
fn sdk_abi_and_status() {
    assert_eq!(size_of::<Init>(), 72);
    assert_eq!(size_of::<Resource>(), 40);
    assert_eq!(size_of::<Constants>(), 152);
    assert_eq!(size_of::<Status>(), 12);
    assert!(check("create", -1).is_err());
}

#[test]
fn recovery_requires_real_continuous_frames_and_has_one_rebuild() {
    let mut r = Recovery::default();
    let start = Instant::now();
    let at = |i| start + Duration::from_millis(i * 40u64);
    for i in 0..100 { assert_eq!(r.observe(at(i), false, false), None); }
    for i in 100..129 { assert_eq!(r.observe(at(i), true, false), None); }
    assert_eq!(r.observe(at(129), true, true), None);
    let mut actions = Vec::new();
    for i in 130..600 {
        if let Some(a) = r.observe(at(i), true, false) {
            actions.push((i, a));
            r.applied(at(i));
        }
    }
    assert_eq!(actions, [(159, Action::History), (238, Action::Toggle),
        (317, Action::Rebuild), (396, Action::Exhausted)]);
}

#[test]
fn high_fps_and_pause_do_not_accelerate_recovery() {
    let mut r = Recovery::default();
    let start = Instant::now();
    for i in 0..100 {
        assert_eq!(r.observe(start + Duration::from_millis(i * 5), true, false), None);
    }
    assert_eq!(r.observe(start + Duration::from_secs(2), true, false), None);
    assert_eq!(r.streak, 1);
}

#[test]
fn interrupted_requests_do_not_spend_recovery_steps() {
    let mut r = Recovery::default();
    let start = Instant::now();
    for i in 0..30 {
        r.observe(start + Duration::from_millis(i * 40), true, false);
    }
    assert_eq!(r.pending_at(start + Duration::from_millis(1200)), Some(Action::History));
    assert_eq!(r.pending_at(start + Duration::from_secs(2)), None);
    r.interrupt();
    r.applied(start + Duration::from_secs(2));
    assert_eq!(r.stage, 0);
    assert_eq!(r.pending, None);
    assert_eq!(r.streak, 0);
}

#[test]
fn warmup_or_disabled_status_never_confirms_generated_outputs() {
    let mut status = Status { enabled: 1, frames: 3, result: 3 };
    assert_eq!(status.interpolated(), 0);
    status.result = 0;
    assert_eq!(status.interpolated(), 2);
    status.enabled = 0;
    assert_eq!(status.interpolated(), 0);
}

#[test]
fn recovered_chain_cannot_jump_to_rebuild_on_a_later_outage() {
    let start = Instant::now();
    let mut r = Recovery { stage: 2, attempts: 2, ..Recovery::default() };
    r.observe(start, true, true);
    for n in 1..=30 {
        r.observe(start + Duration::from_millis(40*n), true, false);
    }
    assert_eq!(r.pending, Some(Action::History));
    assert_eq!(r.attempts, 2);
}

#[test]
fn high_init_failure_releases_first_attempt_before_one_stock_retry() {
    for (mult, permitted, expected) in [
        (6, true, vec![6, 2]), (4, false, vec![2]), (5, true, vec![2]),
        (2, true, vec![2]), (u32::MAX, true, vec![2]),
    ] {
        let live = std::sync::Mutex::new(());
        let mut calls = vec![];
        let result = with_fallback(mult, permitted, |m| {
            let _guard = live.try_lock().unwrap();
            calls.push(m);
            check("XeFG init", -4)
        });
        assert_eq!(result.unwrap_err(), "XeFG init: -4");
        assert_eq!(calls, expected);
    }
    assert_eq!(with_fallback(6, true, |m| if m == 2 { Ok(m) } else { Err("init: -4".into()) }), Ok(2));
    assert_eq!(with_fallback(4, true, Ok), Ok(4));
    for raw in ["5", "-1", "6x", "", "4294967295"] {
        assert_eq!(parse_multiplier(Some(raw)), 2);
    }
}

#[test]
fn alternating_marker_failures_and_warmups_rebuild_once_then_stop() {
    let start = Instant::now();
    let mut loss = MarkerLoss::default();
    let mut recovery = Recovery::default();
    let mut actions = vec![];
    for i in 0..443 {
        let now = start + Duration::from_millis(i * 34);
        if let Some(action) = loss.observe(now, i % 2 == 0, true, &recovery) {
            actions.push(action);
            if action == Action::Exhausted { break; }
            recovery.attempts = 3;
            recovery.cooldown = Some(now + Duration::from_secs(2));
            loss = MarkerLoss::default();
        }
    }
    assert_eq!(actions, [Action::Rebuild, Action::Exhausted]);
    for i in 0..443 {
        let now = start + Duration::from_millis(i * 34);
        assert_eq!(loss.observe(now, true, false, &recovery), None);
        assert_eq!(loss.observe(now, false, true, &recovery), None);
    }
}

#[test]
fn interrupted_faults_do_not_rebuild_across_ineligible_frames() {
    let start = Instant::now();
    let mut loss = MarkerLoss::default();
    let recovery = Recovery::default();
    for n in 0..443 {
        let t = start + Duration::from_millis(n * 34);
        assert_eq!(loss.observe(t, n % 2 == 0, n % 29 != 28, &recovery), None);
    }
    assert_eq!(loss.observe(start + Duration::from_secs(18), true, true, &recovery), None);
    assert_eq!(loss.faults, 1);
}

#[test]
fn sdk_frame_total_includes_exactly_one_real_present() {
    for frames in 0..=6 {
        let ok = Status { enabled: 1, frames, result: 0 };
        assert_eq!(ok.interpolated(), frames.saturating_sub(1));
        assert_eq!(Status { result: -4, ..ok }.interpolated(), 0);
    }
    assert_eq!(Status { enabled: 1, frames: u32::MAX, result: 0 }.interpolated(), 0);
}
