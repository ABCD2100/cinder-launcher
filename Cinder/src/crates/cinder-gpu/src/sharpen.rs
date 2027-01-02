//! Sharpening of the upscaled picture, one strength for whichever upscaler
//! answers the title's (the layer's settings, [`ask`]): FSR sharpens with
//! its own RCAS, given the strength in its dispatch (`crate::fsr`); DLSS
//! has no sharpening of its own, so an NVIDIA Image Scaling pass of ours in
//! its sharpen-only mode runs on DLSS's output, in the title's list where
//! the dispatch stands. With the title's own upscaler nothing is sharpened.
//!
//! The title sharpens neither: its FidelityFX dispatch asks for none (the
//! FSR object's sharpness, 0 from its constructor), and its own sharpening
//! pass runs only below upscaler mode 2, so never with TAA2 (6) or
//! FidelityFX (7). Off
//! by default, as on the console.
//!
//! # The pass ([`record`])
//!
//! NVIDIA's sources (Image Scaling SDK 1.0.3, MIT: `nis/LICENSE.txt`),
//! unchanged, `NVSharpen` with the options NVIDIA's `NISOptimizer` gives
//! sharpening alone on its own cards (DLSS runs on no other), compiled by
//! `D3DCompile` at the first pass (`crate::host::compile`, cs_5_1; NIS's
//! HLSL 5 path takes both compilers it may be, Microsoft's and Wine's
//! vkd3d-shader). NIS reads one texture and writes another; DLSS wrote the
//! title's output, so the output's first subresource is copied into a
//! texture of ours (made for its size and format, again when they change)
//! and NIS writes from that back into the output. The output stands in the
//! unordered access layout the title hands it in (`crate::dlss` `output`):
//! it is taken to the copy's layout and back around the copy, and NIS
//! writes it there. Our texture rests in the common layout, which holds
//! the shader's read, and is taken to the copy's layout and back around
//! the copy; those barriers order the copy after the previous pass's read
//! and before this one's. Root
//! signature, pipeline and the shader-visible heap of the two views are
//! ours; the title's next draw or dispatch sets its own again
//! (`crate::draw::State::after_foreign`, as after NGX).
//!
//! The mode follows the context's FFX_HDR. With it the upscaler's output
//! is linear and scene-referred (the title's tone mapping comes after it):
//! NIS's linear HDR mode, which sharpens the square root of the luminance
//! and scales the colour by the change, never below 0, and with no clamp
//! (its clamp, at 12.5, would cut the highlights the tone mapping has yet
//! to compress). Without it the input is in [0, 1], as FSR takes it: the
//! SDR mode, which adds the change to each channel, clamped to [0, 1].
//! Not known: where the title's unexposed values lie against the scale
//! NIS's linear mode is tuned for (1.0 is 80 nits, 12.5 is 1000); its edge
//! threshold and its luminance ramp are absolute, its correction relative.
//!
//! A failure (the compiler, the host's objects, a format the host cannot
//! sample or store) is said once and gives the pass up for the run: the
//! picture stays as DLSS made it.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use crate::barriers::{ACCESS_COPY_DEST, ACCESS_COPY_SOURCE, LAYOUT_COMMON, LAYOUT_UNORDERED_ACCESS};
use crate::host::HostList;

/// The strength asked for, 0 (off) to 1, as an `f32`'s bits.
static ASKED: AtomicU32 = AtomicU32::new(0);

/// Asks for a strength, 0 (off) to 1; taken at the next dispatch.
pub fn ask(strength: f64) {
    let s = if strength.is_finite() { strength.clamp(0.0, 1.0) as f32 } else { 0.0 };
    ASKED.store(s.to_bits(), std::sync::atomic::Ordering::Release);
    if s == 0.0 { request_trim(); }
    if s > 0.0 && let Some(host) = crate::host::host_if_initialized() {
        prewarm(&host.device);
    }
}

static TRIM: AtomicBool = AtomicBool::new(false);

pub(crate) fn request_trim() {
    TRIM.store(true, std::sync::atomic::Ordering::Release);
}

// Drop only the cache reference on the presenter, never on a settings
// thread. Each recorded list owns a separate reference through its fence.
pub(crate) fn trim_copy() {
    if TRIM.load(Relaxed) && TRIM.swap(false, std::sync::atomic::Ordering::AcqRel)
        && (strength() <= 0.0 || crate::dlss::upscaler() == crate::dlss::FSR)
        && let Some(pass) = PASS.value.get()
    {
        match take_scratch(&pass.copy) {
            Ok(copy) => drop(copy),
            Err(()) => request_trim(),
        }
    }
}

fn take_scratch<T>(cache: &Mutex<Option<T>>) -> Result<Option<T>, ()> {
    match cache.try_lock() {
        Ok(mut guard) => Ok(guard.take()),
        Err(std::sync::TryLockError::WouldBlock) => Err(()),
        Err(std::sync::TryLockError::Poisoned(_)) => Ok(None),
    }
}

#[test]
fn scratch_trim_keeps_recordings_and_skips_busy_dispatches() {
    let list = std::sync::Arc::new(42);
    let cache = Mutex::new(Some(list.clone()));
    let held = cache.lock().unwrap();
    assert!(take_scratch(&cache).is_err());
    drop(held);
    assert_eq!(take_scratch(&cache).unwrap().as_deref(), Some(&42));
    assert_eq!(std::sync::Arc::strong_count(&list), 1);
    assert!(take_scratch(&cache).unwrap().is_none());
}

/// The strength asked for, 0 (off) to 1.
pub fn strength() -> f32 {
    f32::from_bits(ASKED.load(std::sync::atomic::Ordering::Acquire))
}

const NIS_MAIN: &str = include_str!("nis/NIS_Main.hlsl");
const NIS_SCALER: &str = include_str!("nis/NIS_Scaler.h");

/// `NISOptimizer` (`NIS_Config.h`) for sharpening alone on NVIDIA's cards:
/// 32 by 32 pixels to a group of 128 threads.
const BLOCK: u32 = 32;
const THREADS: u32 = 128;

/// The list owns the pair until reset, even when it is submitted repeatedly.
const VIEWS: u32 = 64;
const PAIRS: usize = VIEWS as usize / 2;

// Adapted from vodka-continued #723. The local pass runs after the
// upscaler and can skip a full ring without redirecting the output.
/// The ring's slots, each free while no list holds its token: the state
/// [`RingState::acquire`] takes a slot from, testable without a device.
struct RingState<const N: usize> {
    tokens: [Arc<()>; N],
    cursor: usize,
}

impl<const N: usize> RingState<N> {
    fn new() -> Self {
        RingState { tokens: std::array::from_fn(|_| Arc::new(())), cursor: 0 }
    }

    /// The first free slot from the cursor on, and its token, which keeps
    /// it taken until dropped; `None` when every slot is taken.
    fn acquire(&mut self) -> Option<(usize, Arc<()>)> {
        // Only this method clones a token, under the ring's lock: a count
        // of one cannot rise behind the check.
        let idx = (0..N).map(|k| (self.cursor + k) % N).find(|&i| Arc::strong_count(&self.tokens[i]) == 1)?;
        // Acquire: pairs with Arc::drop's Release decrement on the thread that
        // reset the last list using this slot.
        std::sync::atomic::fence(std::sync::atomic::Ordering::Acquire);
        self.cursor = (idx + 1) % N;
        Some((idx, Arc::clone(&self.tokens[idx])))
    }
}

#[test]
fn sharpening_pairs_survive_wrap_and_exhaustion_until_reset() {
    let mut ring = RingState::<PAIRS>::new();
    let (first, retained) = ring.acquire().unwrap();
    for _ in 0..4 * PAIRS {
        let (slot, _short) = ring.acquire().unwrap();
        assert_ne!(slot, first);
        assert!(slot < PAIRS);
    }
    let held: Vec<_> = (1..PAIRS).map(|_| ring.acquire().unwrap()).collect();
    assert!(ring.acquire().is_none());
    drop(retained);
    assert_eq!(ring.acquire().unwrap().0, first);
    drop(held);
}

/// The first subresource, as a barrier's range.
const FIRST: [u32; 6] = [0; 6];

/// Why the pass was given up for the run.
static GIVEN_UP: OnceLock<String> = OnceLock::new();
/// The frame of the last DLSS evaluation ([`record`]; 0: none yet) and
/// whether it was HDR.
static LAST_DLSS: AtomicU64 = AtomicU64::new(0);
static HDR: AtomicBool = AtomicBool::new(false);
/// Passes recorded since the last report; copies of the output made since
/// the start.
static PASSES: AtomicU64 = AtomicU64::new(0);
static MADE: AtomicU64 = AtomicU64::new(0);

fn give_up(why: String) {
    if GIVEN_UP.set(why.clone()).is_ok() {
        tracing::warn!("sharpening: NVIDIA Image Scaling given up for the run; DLSS's picture is not sharpened: {why}");
    }
}

/// `NISConfig` (`NIS_Config.h`), the shader's constants in their order
/// (read by the shader alone, from the bytes).
#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)]
struct Config {
    detect_ratio: f32,
    detect_thres: f32,
    min_contrast_ratio: f32,
    ratio_norm: f32,
    contrast_boost: f32,
    eps: f32,
    sharp_start_y: f32,
    sharp_scale_y: f32,
    sharp_strength_min: f32,
    sharp_strength_scale: f32,
    sharp_limit_min: f32,
    sharp_limit_scale: f32,
    scale: [f32; 2],
    dst_norm: [f32; 2],
    src_norm: [f32; 2],
    input_viewport: [u32; 4],
    output_viewport: [u32; 4],
    reserved: [f32; 2],
}

/// The constants' 32-bit values.
const CONSTANTS: u32 = (size_of::<Config>() / 4) as u32;
const _: () = assert!(CONSTANTS == 28);

/// `NVSharpenUpdateConfig` (`NIS_Config.h`) for the whole of a `width` x
/// `height` texture, sharpness `sharpness`, linear HDR (`hdr`) or SDR.
fn config(sharpness: f32, width: u32, height: u32, hdr: bool) -> Config {
    let slider = sharpness.clamp(0.0, 1.0) - 0.5;
    // Different scales below and above the middle: 0 sharpens nothing, 1
    // not too much.
    let (max_scale, min_scale, limit_scale) = if slider >= 0.0 { (1.25, 1.25, 1.25) } else { (1.75, 1.0, 1.0) };
    let (detect_thres, min_contrast, max_contrast, start_y, end_y) =
        if hdr { (32.0 / 1024.0, 1.5, 5.0, 0.3, 0.5) } else { (64.0 / 1024.0, 2.0, 10.0, 0.45, 0.9) };
    let (strength_min, strength_max, limit_min, limit_max) = if hdr {
        (
            (0.4 + slider * min_scale * 1.1f32).max(0.0),
            2.2 + slider * max_scale * 1.8,
            (0.10 + slider * limit_scale * 0.28f32).max(0.06),
            0.6 + slider * limit_scale * 0.6,
        )
    } else {
        (
            (0.4 + slider * min_scale * 1.2f32).max(0.0),
            1.6 + slider * max_scale * 1.8,
            (0.14 + slider * limit_scale * 0.32f32).max(0.1),
            0.5 + slider * limit_scale * 0.6,
        )
    };
    let norm = [1.0 / width as f32, 1.0 / height as f32];
    Config {
        detect_ratio: 2.0 * 1127.0 / 1024.0,
        detect_thres,
        min_contrast_ratio: min_contrast,
        ratio_norm: 1.0 / (max_contrast - min_contrast),
        contrast_boost: 1.0,
        eps: 1.0 / 255.0,
        sharp_start_y: start_y,
        sharp_scale_y: 1.0 / (end_y - start_y),
        sharp_strength_min: strength_min,
        sharp_strength_scale: strength_max - strength_min,
        sharp_limit_min: limit_min,
        sharp_limit_scale: limit_max - limit_min,
        scale: [1.0, 1.0],
        dst_norm: norm,
        src_norm: norm,
        input_viewport: [0, 0, width, height],
        output_viewport: [0, 0, width, height],
        reserved: [0.0; 2],
    }
}

/// The shader's source: NIS's options ahead of its main file, its header
/// in the place the main file includes it.
fn source(hdr: bool, viewport: bool) -> String {
    let options = format!(
        "#define NIS_SCALER 0\n#define NIS_HDR_MODE {}\n#define NIS_CLAMP_OUTPUT {}\n#define NIS_BLOCK_WIDTH {BLOCK}\n\
         #define NIS_BLOCK_HEIGHT {BLOCK}\n#define NIS_THREAD_GROUP_SIZE {THREADS}\n",
        u8::from(hdr),
        u8::from(!hdr)
    );
    let options = if viewport { options + "#define NIS_VIEWPORT_SUPPORT 1\n" } else { options };
    options + &NIS_MAIN.replacen("#include \"NIS_Scaler.h\"", NIS_SCALER, 1)
}

/// What the pass records with: the heap of its views, the root signature,
/// a pipeline for each mode (SDR, linear HDR; warmed or made on demand),
/// and our texture, allocated only when recording.
struct Pass {
    views: ID3D12DescriptorHeap,
    cpu: usize,
    gpu: u64,
    step: u32,
    ring: Mutex<RingState<PAIRS>>,
    root: ID3D12RootSignature,
    pipelines: [Warm<ID3D12PipelineState>; 4],
    copy: Mutex<Option<ID3D12Resource>>,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Pass {}
// SAFETY: as above.
unsafe impl Sync for Pass {}

// Serialize cold callers only. A speculative failure must not poison the
// first real frame, nor disable SDR because the HDR pipeline failed.
struct Warm<T> {
    value: OnceLock<T>,
    building: Mutex<()>,
}

impl<T> Warm<T> {
    const fn new() -> Self {
        Self { value: OnceLock::new(), building: Mutex::new(()) }
    }

    fn get(&self, build: impl FnOnce() -> Option<T>) -> Option<&T> {
        if let Some(value) = self.value.get() { return Some(value); }
        let _guard = self.building.lock().unwrap_or_else(|e| e.into_inner());
        if self.value.get().is_none() {
            let _ = self.value.set(build()?);
        }
        self.value.get()
    }
}

static PASS: Warm<Pass> = Warm::new();

fn pass(device: &ID3D12Device) -> Option<&'static Pass> {
    PASS.get(|| Pass::new(device).map_err(|e| give_up(format!("its heap or root signature ({e})"))).ok())
}

pub(crate) fn prewarm(device: &'static ID3D12Device) {
    static STARTED: OnceLock<()> = OnceLock::new();
    if strength() <= 0.0 || crate::host::device_lost() || STARTED.set(()).is_err() { return; }
    // The upscaler supplies the transfer mode only at dispatch. Build both
    // variants, never the full-size copy or any output descriptors.
    let _ = std::thread::Builder::new().name("cinder sharpen".into()).spawn(move || {
        if strength() <= 0.0 || crate::host::device_lost() { return; }
        let Some(pass) = PASS.get(|| Pass::new(device).ok()) else { return };
        for hdr in [false, true] {
            if strength() <= 0.0 || crate::host::device_lost() { break; }
            pass.pipelines[usize::from(hdr)].get(|| pass.make(device, hdr, false).ok());
        }
    });
}

#[cfg(test)]
#[test]
fn speculative_failure_retries_and_concurrent_first_frames_build_once_per_mode() {
    let slots = [Warm::new(), Warm::new()];
    assert!(slots[0].get(|| None).is_none());
    let calls = AtomicU32::new(0);
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                for (mode, slot) in slots.iter().enumerate() {
                    assert_eq!(slot.get(|| {
                        calls.fetch_add(1, Relaxed);
                        Some(mode)
                    }), Some(&mode));
                }
            });
        }
    });
    assert_eq!(calls.load(Relaxed), 2);
}

impl Pass {
    fn new(device: &ID3D12Device) -> windows::core::Result<Pass> {
        let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
        let range = |kind, at| D3D12_DESCRIPTOR_RANGE {
            RangeType: kind,
            NumDescriptors: 1,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: at,
        };
        // t0, then u0.
        let ranges = [range(D3D12_DESCRIPTOR_RANGE_TYPE_SRV, 0), range(D3D12_DESCRIPTOR_RANGE_TYPE_UAV, 1)];
        let params = [
            crate::host::root_param_constants(0, CONSTANTS),
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                        NumDescriptorRanges: ranges.len() as u32,
                        pDescriptorRanges: ranges.as_ptr(),
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
        ];
        // s0: NIS's `samplerLinearClamp`.
        let sampler = D3D12_STATIC_SAMPLER_DESC {
            Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            ComparisonFunc: D3D12_COMPARISON_FUNC_NEVER,
            MaxLOD: f32::MAX,
            ShaderRegister: 0,
            RegisterSpace: 0,
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            ..Default::default()
        };
        let desc = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: params.len() as u32,
            pParameters: params.as_ptr(),
            NumStaticSamplers: 1,
            pStaticSamplers: &sampler,
            Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
        };
        // SAFETY: the description points at the live parameters, ranges and
        // sampler; the blob's bytes are used before it is dropped; plain
        // heap creation and queries.
        unsafe {
            let mut blob: Option<windows::Win32::Graphics::Direct3D::ID3DBlob> = None;
            D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)?;
            let blob = blob.ok_or_else(windows::core::Error::empty)?;
            let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
            let root: ID3D12RootSignature = device.CreateRootSignature(0, bytes)?;
            let views: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: kind,
                NumDescriptors: VIEWS,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })?;
            Ok(Pass {
                cpu: views.GetCPUDescriptorHandleForHeapStart().ptr,
                gpu: views.GetGPUDescriptorHandleForHeapStart().ptr,
                step: device.GetDescriptorHandleIncrementSize(kind),
                views,
                ring: Mutex::new(RingState::new()),
                root,
                pipelines: std::array::from_fn(|_| Warm::new()),
                copy: Mutex::new(None),
            })
        }
    }

    /// The pipeline of the linear HDR mode (`hdr`) or the SDR one.
    fn pipeline(&self, device: &ID3D12Device, hdr: bool, viewport: bool) -> Option<&ID3D12PipelineState> {
        self.pipelines[usize::from(hdr) + 2 * usize::from(viewport)]
            .get(|| {
                let made = self.make(device, hdr, viewport);
                made.map_err(|e| give_up(format!("its pipeline, HDR {hdr} ({e})"))).ok()
            })
    }

    fn make(&self, device: &ID3D12Device, hdr: bool, viewport: bool) -> windows::core::Result<ID3D12PipelineState> {
        use windows::core::s;
        let code = crate::host::compile(&source(hdr, viewport), s!("main"), s!("cs_5_1"))?;
        if crate::host::device_lost() { return Err(windows::core::Error::empty()); }
        // SAFETY: the description points at the live code and root
        // signature through the call.
        unsafe {
            device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&self.root),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            })
        }
    }

    /// Our texture for an output of `desc`: the one there is if it has the
    /// output's size and format, else a new one in the common layout.
    fn copy(&self, device: &ID3D12Device, desc: &D3D12_RESOURCE_DESC, hdr: bool) -> Option<ID3D12Resource> {
        let mut copy = self.copy.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = copy.as_ref() {
            // SAFETY: a live resource.
            let d = unsafe { c.GetDesc() };
            if (d.Width, d.Height, d.Format) == (desc.Width, desc.Height, desc.Format) {
                return Some(c.clone());
            }
        }
        if desc.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D || desc.DepthOrArraySize != 1 || desc.SampleDesc.Count != 1 {
            give_up(format!("the output is no plain 2D texture ({desc:?})"));
            return None;
        }
        if !usable(device, desc.Format) {
            give_up(format!("the output's format {} cannot be sampled and stored by shaders on this host", desc.Format.0));
            return None;
        }
        let made_desc = D3D12_RESOURCE_DESC {
            MipLevels: 1,
            Alignment: 0,
            Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
            Flags: D3D12_RESOURCE_FLAG_NONE,
            ..*desc
        };
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let mut made: Option<ID3D12Resource> = None;
        // SAFETY: plain creation of a texture; the common state is the
        // common layout.
        let result = unsafe {
            device.CreateCommittedResource(
                &heap,
                D3D12_HEAP_FLAG_NONE,
                &made_desc,
                D3D12_RESOURCE_STATE_COMMON,
                None,
                &mut made,
            )
        };
        let made = match (result, made) {
            (Ok(()), Some(t)) => t,
            (result, _) => {
                give_up(format!("a copy of the output ({}x{}, format {}: {result:?})", desc.Width, desc.Height, desc.Format.0));
                return None;
            }
        };
        crate::hostmem::committed(crate::hostmem::Pool::Sharpen, &heap, &made);
        crate::residency::set_resource(device, &made, crate::residency::Priority::Critical);
        MADE.fetch_add(1, Relaxed);
        tracing::info!(
            size = format_args!("{}x{}", desc.Width, desc.Height),
            format = desc.Format.0,
            mode = if hdr { "linear HDR" } else { "SDR" },
            strength = strength(),
            "sharpening: NVIDIA Image Scaling on DLSS's picture; a copy of the output made for its size and format"
        );
        *copy = Some(made.clone());
        Some(made)
    }
}

/// Whether shaders on the host can sample `format` and store to it through
/// a typed unordered access view.
fn usable(device: &ID3D12Device, format: DXGI_FORMAT) -> bool {
    let mut support = D3D12_FEATURE_DATA_FORMAT_SUPPORT { Format: format, ..Default::default() };
    // SAFETY: a plain query into a struct of its size.
    let asked = unsafe {
        device.CheckFeatureSupport(D3D12_FEATURE_FORMAT_SUPPORT, (&raw mut support).cast(), size_of_val(&support) as u32)
    };
    asked.is_ok()
        && support.Support1.0 & D3D12_FORMAT_SUPPORT1_SHADER_SAMPLE.0 != 0
        && support.Support1.0 & D3D12_FORMAT_SUPPORT1_TYPED_UNORDERED_ACCESS_VIEW.0 != 0
        && support.Support2.0 & D3D12_FORMAT_SUPPORT2_UAV_TYPED_STORE.0 != 0
}

// XeSS writes at (0, 0) and may leave padding. Copy only its picture so
// the sampler clamps at the last real texel (LarpCity b16516b574).
struct Picture {
    area: Option<D3D12_BOX>,
    width: u32,
    height: u32,
    viewport: bool,
}

impl Picture {
    fn new(texture: [u32; 2], picture: Option<[u32; 2]>) -> Option<Self> {
        let [width, height] = picture.unwrap_or(texture);
        if width == 0 || height == 0 || width > texture[0] || height > texture[1] {
            return None;
        }
        let area = ([width, height] != texture).then_some(D3D12_BOX {
            left: 0, top: 0, front: 0, right: width, bottom: height, back: 1,
        });
        let viewport = area.is_some() && (width % BLOCK != 0 || height % BLOCK != 0);
        Some(Self { area, width, height, viewport })
    }

    fn constants(&self, strength: f32, hdr: bool) -> Config {
        let mut constants = config(strength, self.width, self.height, hdr);
        if self.viewport {
            // NVSharpen rejects strictly greater coordinates in partial groups.
            constants.output_viewport = [0, 0, self.width - 1, self.height - 1];
        }
        constants
    }
}

#[test]
fn xess_padding_is_neither_sampled_nor_written() {
    use windows::core::s;
    for size in [[3840, 2160], [1280, 800]] {
        for picture in [None, Some(size)] {
            let p = Picture::new(size, picture).unwrap();
            assert!(p.area.is_none() && !p.viewport);
        }
    }
    let aligned = Picture::new([5120, 1440], Some([3456, 1440])).unwrap();
    assert!(aligned.area.is_some() && !aligned.viewport);
    let p = Picture::new([5120, 1440], Some([3440, 1440])).unwrap();
    assert!(p.viewport);
    let area = p.area.as_ref().unwrap();
    assert_eq!((area.right, area.bottom, area.back), (3440, 1440, 1));
    for hdr in [false, true] {
        let c = p.constants(0.5, hdr);
        assert_eq!(c.src_norm, [1.0 / 3440.0, 1.0 / 1440.0]);
        assert_eq!(c.output_viewport, [0, 0, 3439, 1439]);
        assert!(!crate::host::compile(&source(hdr, true), s!("main"), s!("cs_5_1")).unwrap().is_empty());
    }
    for invalid in [[0, 1], [1, 0], [1281, 800], [1280, 801]] {
        assert!(Picture::new([1280, 800], Some(invalid)).is_none());
    }
}

/// A DLSS or XeSS evaluation was recorded into `list`,
/// writing `output` (the host texture of the title's output) in linear HDR
/// (`hdr`, the context's FFX_HDR) or not: where a strength is asked, the
/// pass is recorded behind it (module comment), and the title's state is
/// set again by its next draw or dispatch.
pub(crate) fn record(
    list: &HostList, state: &mut crate::draw::State, output: *mut c_void, hdr: bool, picture: Option<[u32; 2]>,
) {
    LAST_DLSS.store(crate::frame::current().max(1), Relaxed);
    HDR.store(hdr, Relaxed);
    let strength = strength();
    if strength <= 0.0 || crate::host::device_lost() || GIVEN_UP.get().is_some() {
        return;
    }
    // SAFETY: the host texture of the title's output, alive while the
    // title's resource is, through this call.
    let Some(output) = (unsafe { ID3D12Resource::from_raw_borrowed(&output) }) else { return };
    let Some(host) = crate::host::host() else { return };
    let Some(pass) = pass(&host.device) else { return };
    // SAFETY: a live resource.
    let mut desc = unsafe { output.GetDesc() };
    let Some(picture) = Picture::new([desc.Width as u32, desc.Height], picture) else { return };
    let Some(pipeline) = pass.pipeline(&host.device, hdr, picture.viewport) else { return };
    desc.Width = u64::from(picture.width);
    desc.Height = picture.height;
    // The upscaler already wrote the output. Leave it intact on exhaustion.
    let Some((pair, token)) = pass.ring.lock().unwrap_or_else(|e| e.into_inner()).acquire() else { return };
    let slot = pair as u32 * 2;
    let Some(copy) = pass.copy(&host.device, &desc, hdr) else { return };
    let constants = picture.constants(strength, hdr);
    let cpu = |at: u32| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: pass.cpu + ((slot + at) * pass.step) as usize };
    let read = D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: desc.Format,
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1, ..Default::default() },
        },
    };
    let write = D3D12_UNORDERED_ACCESS_VIEW_DESC {
        Format: desc.Format,
        ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
        Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_UAV { MipSlice: 0, PlaneSlice: 0 } },
    };
    let location = |texture: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: a borrowed pointer the location never releases.
        pResource: unsafe { std::mem::transmute_copy(texture) },
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
    };
    let [output_there, output_back] = crate::barriers::around(output, FIRST, LAYOUT_UNORDERED_ACCESS, ACCESS_COPY_SOURCE);
    let [copy_there, copy_back] = crate::barriers::around(&copy, FIRST, LAYOUT_COMMON, ACCESS_COPY_DEST);
    crate::cardzones::own(list, "layer: NIS sharpening of DLSS's picture");
    #[cfg(feature = "diagnostics")]
    list.note_op(|| "NIS sharpening (ours): DLSS's output copied, sharpened back into it".to_owned());
    let l = &list.list;
    // SAFETY: an open list; slots of our heap; the output, live, and our
    // texture, which the list keeps; our heap, root signature and pipeline,
    // live as long as the process; constants of the root signature's count.
    unsafe {
        host.device.CreateShaderResourceView(&copy, Some(&read), cpu(0));
        crate::shows::wrote(cpu(0), Some(&copy), "as NIS's view of its copy of the upscaled picture");
        host.device.CreateUnorderedAccessView(output, None::<&ID3D12Resource>, Some(&write), cpu(1));
        crate::shows::wrote(cpu(1), Some(output), "as NIS's view of the upscaled picture");
        crate::barriers::record_textures(l, &[output_there, copy_there]);
        l.CopyTextureRegion(&location(&copy), 0, 0, 0, &location(output), picture.area.as_ref().map(std::ptr::from_ref));
        crate::barriers::record_textures(l, &[output_back, copy_back]);
        l.SetDescriptorHeaps(&[Some(pass.views.clone())]);
        l.SetComputeRootSignature(&pass.root);
        l.SetPipelineState(pipeline);
        l.SetComputeRoot32BitConstants(0, CONSTANTS, (&raw const constants).cast(), 0);
        l.SetComputeRootDescriptorTable(1, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: pass.gpu + u64::from(slot * pass.step) });
        l.Dispatch(picture.width.div_ceil(BLOCK), picture.height.div_ceil(BLOCK), 1);
    }
    list.keep(&copy);
    list.hold(Box::new(token));
    state.after_foreign(list);
    PASSES.fetch_add(1, Relaxed);
}

/// For the settings menu: which sharpener runs, or why none.
pub fn status() -> String {
    if strength() <= 0.0 {
        return cinder_core::i18n::text("status.sharpen_off").to_owned();
    }
    if let Some(why) = GIVEN_UP.get() {
        return cinder_core::i18n::format("status.sharpen_nis_failed", &[why]);
    }
    match crate::dlss::upscaler() {
        crate::dlss::DLSS if LAST_DLSS.load(Relaxed) != 0 => {
            let mode = if HDR.load(Relaxed) {
                cinder_core::i18n::text("status.sharpen_mode_hdr")
            } else {
                "SDR"
            };
            cinder_core::i18n::format("status.sharpen_nis_mode", &[&mode])
        }
        crate::dlss::DLSS => cinder_core::i18n::text("status.sharpen_nis").to_owned(),
        crate::dlss::FSR => cinder_core::i18n::text("status.sharpen_fsr").to_owned(),
        _ => cinder_core::i18n::text("status.sharpen_title_unsupported").to_owned(),
    }
}

/// The report's line (diagnostics builds), once DLSS has evaluated.
#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) {
    if LAST_DLSS.load(Relaxed) == 0 {
        return;
    }
    tracing::debug!(
        "  sharpening (NIS on DLSS's picture) per frame: {:.2} passes; strength {:.2}; since the start {} copies of the \
         output made{}",
        PASSES.swap(0, Relaxed) as f64 / frames,
        strength(),
        MADE.load(Relaxed),
        GIVEN_UP.get().map_or(String::new(), |why| format!("; given up: {why}")),
    );
}
