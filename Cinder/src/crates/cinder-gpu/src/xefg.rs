//! Native DX12 XeSS-FG 2x and XeLL. ABI: intel/xess v3.0.2, pack(8).
//! Only the explicitly selected backend loads the two runtime DLLs.
use std::ffi::c_void;
use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicBool, Ordering},
};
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

static MULT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Configured XeSS-FG total multiplier (`2`, `3`, `4`, or experimental `6`).
pub(crate) fn multiplier() -> u32 {
    let cur = MULT.load(Ordering::Relaxed);
    if cur != 0 {
        return cur;
    }
    let raw = std::env::var("CINDER_XEFG_MULT")
        .or_else(|_| std::env::var("LARP_XESS_FG"))
        .ok();
    let val = parse_multiplier(raw.as_deref());
    MULT.store(val, Ordering::Relaxed);
    val
}

/// Update target XeSS-FG multiplier live (F10 menu). Takes effect on next swapchain re-init.
#[allow(dead_code)]
pub(crate) fn set_multiplier(mult: u32) {
    let clamped = match mult {
        3 | 4 | 6 => mult,
        _ => 2,
    };
    if MULT.swap(clamped, Ordering::Relaxed) != clamped {
        crate::xepacing::reset_feedback();
    }
    tracing::info!(multiplier = clamped, "XeSS-FG: target multiplier updated");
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
    let ll = module("libxell.dll")?;
    let fg = module("libxess_fg.dll")?;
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
    Ok(Api {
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

fn check(call: &str, result: i32) -> Result<()> {
    if result == 0 {
        Ok(())
    } else {
        Err(format!("{call}: {result}"))
    }
}

struct Latency {
    api: &'static Api,
    handle: Handle,
}
impl Drop for Latency {
    fn drop(&mut self) {
        // SAFETY: last reference, including the one owned by the FG context.
        unsafe {
            (self.api.ll_destroy)(self.handle);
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

// Never hold LL across xellSleep: another thread has to finish the previous Present.
pub(crate) fn begin(id: u32) -> bool {
    let Some(ll) = latency() else { return false };
    // SAFETY: the Arc pins XeLL throughout both calls.
    unsafe { (ll.api.sleep)(ll.handle, id) == 0 && (ll.api.marker)(ll.handle, id, 0) == 0 }
}

pub(crate) fn mark(id: u32, kind: u32) -> bool {
    let Some(ll) = latency() else { return false };
    // SAFETY: XeLL and the layer's marker kinds both use 0..=5.
    unsafe { (ll.api.marker)(ll.handle, id, kind) == 0 }
}

pub(crate) struct Proxy {
    api: &'static Api,
    handle: Handle,
    ll: Arc<Latency>,
    enabled: bool,
    confirmed: bool,
    multiplier: u32,
}

impl Proxy {
    pub(crate) fn create(
        device: &ID3D12Device,
        factory: &IDXGIFactory2,
        queue: &ID3D12CommandQueue,
        hwnd: HWND,
        desc: &DXGI_SWAP_CHAIN_DESC1,
    ) -> Result<(IDXGISwapChain3, Self)> {
        if desc.Format != DXGI_FORMAT_R8G8B8A8_UNORM {
            return Err("requires 8-bit SDR".into());
        }
        static API: OnceLock<Result<Api>> = OnceLock::new();
        let api = API.get_or_init(load).as_ref().map_err(Clone::clone)?;
        let mut ll = 0;
        let mut handle = 0;
        // SAFETY: the device and direct queue outlive the presenter. Intel owns the native
        // chain; GetSwapChainPtr returns one owned COM reference to its proxy.
        unsafe {
            check("XeLL create", (api.ll_create)(device.as_raw(), &mut ll))?;
            let ll = Arc::new(Latency { api, handle: ll });
            check("XeFG create", (api.create)(device.as_raw(), &mut handle))?;
            let mut proxy = Self {
                api,
                handle,
                ll,
                enabled: false,
                confirmed: false,
                multiplier: 2,
            };
            check("XeLL link", (api.link)(handle, proxy.ll.handle))?;
            check("XeLL low latency", (api.mode)(proxy.ll.handle, &[0, 1]))?;
            // Inverted depth, unjittered render-resolution motion, automatic UI mode.
            let requested_mult = multiplier();
            let mut interpolations = requested_mult.saturating_sub(1).max(1);
            if interpolations > 1 {
                if crate::xeunlock::enabled() {
                    match crate::xeunlock::apply(api.module, interpolations) {
                        Ok(note) => {
                            let _ = crate::xepacing::install(api.module);
                            tracing::info!(
                                multiplier = interpolations + 1,
                                note,
                                "XeSS-FG: multi-frame unlock applied"
                            );
                        }
                        Err(why) => {
                            tracing::warn!(
                                requested = interpolations + 1,
                                %why,
                                "XeSS-FG: multi-frame unlock unavailable, falling back to 2x"
                            );
                            interpolations = 1;
                        }
                    }
                } else {
                    tracing::info!("XeSS-FG: multi-frame unlock disabled (CINDER_XEFG_UNLOCK=0), using 2x");
                    interpolations = 1;
                }
            } else {
                let _ = crate::xepacing::install(api.module);
            }
            proxy.multiplier = interpolations + 1;
            crate::xepacing::reset_feedback();
            let init = Init {
                flags: 1,
                interpolations,
                ..Default::default()
            };
            check(
                "XeFG init",
                (api.init)(
                    handle,
                    hwnd,
                    desc,
                    std::ptr::null(),
                    queue.as_raw(),
                    factory.as_raw(),
                    &init,
                ),
            )?;
            let mut raw = std::ptr::null_mut();
            check(
                "XeFG swap chain",
                (api.get)(handle, &IDXGISwapChain3::IID, &mut raw),
            )?;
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
            return Ok(false);
        } // warming up
        check("XeFG interpolation", status.result)?;
        let generated = status.enabled != 0 && status.frames > 1;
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
        crate::xepacing::reset_feedback();
        ACTIVE.store(false, Ordering::Release);
        LL.lock().unwrap_or_else(|e| e.into_inner()).take();
        // SAFETY: host drains lists and releases all proxy COM references first.
        let result = unsafe { (self.api.destroy)(self.handle) };
        if result != 0 {
            tracing::warn!(result, "XeSS-FG: destroy failed, retaining XeLL");
            std::mem::forget(self.ll.clone());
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
