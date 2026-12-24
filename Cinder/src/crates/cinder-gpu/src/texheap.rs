//! Host textures for the textures the title places, cut from heaps that
//! stay.
//!
//! A committed texture is an allocation of the graphics kernel's on
//! Microsoft's runtime, and the title places textures by the thousand a
//! second while it streams: a capture of a drive had 171,774 of them in
//! 150 s at 0.31 ms each on the title's render thread, 72% of the time of
//! its long frames. A texture placed in a heap that
//! is there already asks the kernel for nothing.
//!
//! The heaps and their pieces are D3D12 Memory Allocator's (`d3d12ma/`,
//! built by `build.rs`), behind the functions here: heaps of [`BLOCK`]
//! bytes in two pools of the layer's, by what they may hold
//! (`d3d12ma/shim.cpp` has why the pools are the layer's and their heaps of
//! one size), and a piece taken back when the host destroys the texture
//! placed in it (the piece is the texture's private data).
//!
//! Whether a heap may be made for a texture is the budget's word
//! (`crate::cardmem::may_grow`): while the card's use with one more heap is
//! at or under the target, it may; from there a texture takes free space of
//! the heaps there are, which `crate::mips` holds free by dropping kept
//! textures. A texture that finds no room there has a heap made all the
//! same, counted: it is one the title shows. A texture larger than a heap
//! has a heap of its own, counted.
//!
//! A texture that takes 128 KiB or less at the default 64 KiB is placed
//! on 4 KiB instead where the host allows it and it then takes less
//! (`d3d12ma/shim.cpp` `on_4k`): the title streams tens of thousands of
//! textures smaller than 64 KiB, and at the default each takes that. They
//! have heaps of their own, so that their coming and going leaves the
//! larger textures' heaps whole spaces.
//! Counted with the budget's line (`crate::cardmem`).
//!
//! The layer lets a texture go only once the submissions that name
//! it have finished, so a piece is not taken again while the card may use
//! it. A piece holds what the texture before it held: the levels a
//! placement shows are uploaded before they are read
//! (`crate::texevents`).

use std::ffi::c_void;
use std::sync::OnceLock;

use windows::Win32::Graphics::Direct3D12::{D3D12_RESOURCE_DESC, D3D12_RESOURCE_STATES, ID3D12Resource};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter, IDXGIFactory4};
use windows::core::{HRESULT, Interface};

unsafe extern "C" {
    fn cinder_d3d12ma_create(device: *mut c_void, adapter: *mut c_void, block: u64, heaps: *mut *mut c_void) -> HRESULT;
    fn cinder_d3d12ma_texture(
        heaps: *mut c_void,
        device: *mut c_void,
        desc: *const D3D12_RESOURCE_DESC,
        state: i32,
        grow: i32,
        texture: *mut *mut c_void,
        bytes: *mut u64,
        how: *mut u32,
        saved: *mut u64,
    ) -> HRESULT;
    fn cinder_d3d12ma_bytes(heaps: *mut c_void, all: *mut u64, taken: *mut u64);
    fn cinder_d3d12ma_blocks(heaps: *mut c_void, count: *mut u64, bytes: *mut u64);
    fn cinder_d3d12ma_location(texture: *mut c_void, heap: *mut u64, bytes: *mut u64) -> *mut c_void;
    fn cinder_d3d12ma_leaving(piece: *mut c_void) -> i32;
    fn cinder_d3d12ma_state(heaps: *mut c_void, state: *mut u64);
    fn cinder_d3d12ma_sparse(
        heaps: *mut c_void,
        pool: u32,
        revision: u64,
        most: u64,
        pairs: *mut u64,
        capacity: u64,
        count: *mut u64,
    ) -> i32;
    fn cinder_d3d12ma_drain(heaps: *mut c_void, pool: u32, heap: u64, taken: u64) -> i32;
    fn cinder_d3d12ma_let_go(piece: *mut c_void);
}

/// A texture's D3D12MA allocation handle and heap identity (LarpCity #210/#705).
#[allow(dead_code)]
pub(crate) struct Placement {
    piece: *mut c_void,
    heap: u64,
    bytes: u64,
}

// SAFETY: D3D12MA::Allocation is reference-counted and thread-safe for `CinderLeaving` / `Release`.
unsafe impl Send for Placement {}
unsafe impl Sync for Placement {}

#[allow(dead_code)]
impl Placement {
    pub(crate) fn of(resource: &ID3D12Resource) -> Option<Self> {
        let (mut heap, mut bytes) = (0u64, 0u64);
        // SAFETY: `resource` is a live COM object; `cinder_d3d12ma_location` returns one owned ref.
        let piece = unsafe { cinder_d3d12ma_location(resource.as_raw(), &mut heap, &mut bytes) };
        (!piece.is_null()).then_some(Self { piece, heap, bytes })
    }

    pub(crate) fn heap(&self) -> u64 {
        self.heap
    }

    pub(crate) fn bytes(&self) -> u64 {
        self.bytes
    }

    /// Marks this placed piece as leaving so `AllocatePage` avoids refilling
    /// wholly retiring blocks ahead of occupied ones until GPU retirement frees it.
    pub(crate) fn leaving(&self) -> bool {
        // SAFETY: `self.piece` is held alive for the lifetime of `self`.
        unsafe { cinder_d3d12ma_leaving(self.piece) != 0 }
    }
}

impl Drop for Placement {
    fn drop(&mut self) {
        // SAFETY: releases the single reference returned by `cinder_d3d12ma_location`.
        unsafe { cinder_d3d12ma_let_go(self.piece) };
    }
}

#[allow(dead_code)]
pub(crate) fn pool_state() -> Option<[[u64; 5]; 3]> {
    let allocator = ALLOCATOR.get()?.as_ref()?;
    let mut state = [0u64; 15];
    // SAFETY: live allocator; out buffer holds 3 * 5 u64s.
    unsafe { cinder_d3d12ma_state(allocator.0, state.as_mut_ptr()) };
    Some([
        [state[0], state[1], state[2], state[3], state[4]],
        [state[5], state[6], state[7], state[8], state[9]],
        [state[10], state[11], state[12], state[13], state[14]],
    ])
}

#[allow(dead_code)]
pub(crate) fn sparse_blocks(pool: u32, revision: u64, most_milli: u64, out: &mut [(u64, u64)]) -> Option<usize> {
    let allocator = ALLOCATOR.get()?.as_ref()?;
    let mut count = 0u64;
    // SAFETY: `out` is contiguous `(u64, u64)` pairs with capacity `out.len()`.
    let ok = unsafe {
        cinder_d3d12ma_sparse(
            allocator.0,
            pool,
            revision,
            most_milli,
            out.as_mut_ptr().cast::<u64>(),
            out.len() as u64,
            &mut count,
        )
    };
    (ok != 0).then_some(count as usize)
}

#[allow(dead_code)]
pub(crate) fn drain_block(pool: u32, heap: u64, taken: u64) -> bool {
    let Some(Some(allocator)) = ALLOCATOR.get() else { return false };
    // SAFETY: live allocator.
    unsafe { cinder_d3d12ma_drain(allocator.0, pool, heap, taken) != 0 }
}

/// The default size of a heap of the pools': textures of up to this are cut from
/// such heaps (the allocator's own default size for its heaps).
pub(crate) const BLOCK: u64 = 64 << 20;
const SMALL_BLOCK: u64 = 32 << 20;

fn resolve_block_bytes(
    raw: Option<&str>,
    physical: u64,
    budget: u64,
    amd_gen: crate::host::AmdGeneration,
) -> u64 {
    if amd_gen == crate::host::AmdGeneration::Unknown {
        return BLOCK;
    }
    if amd_gen == crate::host::AmdGeneration::Rdna4 {
        if raw.is_some_and(|v| !v.trim().is_empty() && v.trim() != "0" && !v.trim().eq_ignore_ascii_case("off")) {
            tracing::info!("placed textures: CINDER_TEX_BLOCK_MB disabled on RDNA 4, keeping 64 MiB blocks");
        }
        return BLOCK;
    }
    let Some(raw) = raw else {
        return BLOCK;
    };
    let clean = raw.trim().trim_matches('"').trim().to_ascii_lowercase();
    if clean.is_empty() || clean == "0" || clean == "off" || clean == "false" || clean == "no" {
        return BLOCK;
    }
    if clean == "auto" {
        return if crate::cardmem::is_small_vram_for(physical, budget) {
            SMALL_BLOCK
        } else {
            BLOCK
        };
    }
    if let Ok(mb) = clean.parse::<u64>() {
        let clamped = mb.clamp(16, 256);
        let aligned = (clamped / 16).max(1) * 16;
        return aligned << 20;
    }
    BLOCK
}

/// Active D3D12MA pool block size in bytes (`CINDER_TEX_BLOCK_MB`, default 64 MiB;
/// forced to 64 MiB on RDNA 4).
pub(crate) fn block_bytes() -> u64 {
    static BYTES: OnceLock<u64> = OnceLock::new();
    // Early host construction may allocate utility buffers. Never freeze
    // an override before the actual adapter is known.
    let Some(host) = crate::host::host_if_initialized() else { return BLOCK };
    *BYTES.get_or_init(|| {
        let physical = host.adapter_memory();
        let budget = crate::cardmem::last_figures().map_or(0, |f| f.budget);
        let amd_gen = host.amd_generation_kind();
        resolve_block_bytes(
            std::env::var("CINDER_TEX_BLOCK_MB").ok().as_deref(),
            physical,
            budget,
            amd_gen,
        )
    })
}

pub(crate) fn small_block_active() -> bool {
    block_bytes() < BLOCK
}

/// The allocator and its pools (the shim's `Heaps`), kept for the run.
struct Allocator(*mut c_void);
// SAFETY: D3D12 Memory Allocator's allocator is made for use from any
// thread (its own locks).
unsafe impl Send for Allocator {}
// SAFETY: as above.
unsafe impl Sync for Allocator {}

static ALLOCATOR: OnceLock<Option<Allocator>> = OnceLock::new();

fn allocator(host: &crate::host::Host) -> Option<&'static Allocator> {
    ALLOCATOR
        .get_or_init(|| {
            let block = block_bytes();
            // SAFETY: plain queries and object creation; the allocator
            // holds the device and the adapter it is given.
            let made = unsafe {
                (|| -> windows::core::Result<Allocator> {
                    let adapter: IDXGIAdapter = CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0))?
                        .EnumAdapterByLuid(host.device.GetAdapterLuid())?;
                    let mut allocator = std::ptr::null_mut();
                    cinder_d3d12ma_create(host.device.as_raw(), adapter.as_raw(), block, &mut allocator).ok()?;
                    Ok(Allocator(allocator))
                })()
            };
            match made {
                Ok(allocator) => {
                    tracing::info!(
                        "placed textures: host textures cut from D3D12 Memory Allocator's heaps of {} MB in the \
                         layer's pools, a heap made while the card's budget allows",
                        block >> 20
                    );
                    Some(allocator)
                }
                Err(e) => {
                    tracing::error!(error = %e, "placed textures: no allocator for their host textures: none is made");
                    None
                }
            }
        })
        .as_ref()
}

/// A host texture of `desc` (the host's layout) in `state`, placed in a
/// piece of a heap of the allocator's (module comment: whether one may be
/// made for it). `None`, said once, if the allocator or the host refuses
/// it.
#[track_caller]
pub(crate) fn texture(
    host: &crate::host::Host,
    desc: *const D3D12_RESOURCE_DESC,
    state: D3D12_RESOURCE_STATES,
) -> Option<ID3D12Resource> {
    let allocator = allocator(host)?;
    let mut texture = std::ptr::null_mut();
    let (mut bytes, mut how, mut saved) = (0u64, 0u32, 0u64);
    let grow = crate::cardmem::may_grow(block_bytes());
    // SAFETY: the allocator and the device are live; `desc` is a whole
    // description the caller holds; the out pointers are ours.
    let made = unsafe {
        cinder_d3d12ma_texture(
            allocator.0,
            host.device.as_raw(),
            desc,
            state.0,
            grow.into(),
            &mut texture,
            &mut bytes,
            &mut how,
            &mut saved,
        )
    };
    if made.is_err() || texture.is_null() {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::error!(
                error = %windows::core::Error::from(made),
                bytes,
                "placed textures: a host texture could not be placed in a heap: none is made (said once)"
            );
        });
        return None;
    }
    match how & 3 {
        1 => crate::cardmem::add(crate::cardmem::PAST_TARGET, 1),
        2 => crate::cardmem::add(crate::cardmem::OWN_HEAP, 1),
        _ => {}
    }
    crate::cardmem::add(crate::cardmem::PLACED, 1);
    if how & 4 != 0 {
        crate::cardmem::add(crate::cardmem::PLACED_SMALL, 1);
        crate::cardmem::add(crate::cardmem::PLACED_SMALL_SAVED, saved);
    }
    crate::made::at("texture placed in a heap", bytes);
    // SAFETY: a reference the call gave us.
    Some(unsafe { ID3D12Resource::from_raw(texture) })
}

/// The bytes of the heaps on the card and, of them, those in pieces taken
/// (the allocator's own counts); `None` before the first texture. A piece
/// given back is free space of its heap, for the next texture: the heap
/// itself goes back to the system only when it is empty, so letting
/// textures go lowers the second figure and, as a rule, not the card's
/// memory in use.
pub(crate) fn bytes() -> Option<[u64; 2]> {
    let allocator = ALLOCATOR.get()?.as_ref()?;
    let (mut heaps, mut taken) = (0u64, 0u64);
    // SAFETY: the allocator is live for the run; the out pointers are ours.
    unsafe { cinder_d3d12ma_bytes(allocator.0, &mut heaps, &mut taken) };
    Some([heaps, taken])
}

/// The pools' heaps, their count and bytes, and the bytes of all the
/// allocator's heaps (the rest are heaps of one texture); `None` before
/// the first texture. A pass over the heaps: for a line, not a frame.
pub(crate) fn blocks() -> Option<[u64; 3]> {
    let allocator = ALLOCATOR.get()?.as_ref()?;
    let (mut count, mut pooled, mut all, mut taken) = (0u64, 0u64, 0u64, 0u64);
    // SAFETY: the allocator is live for the run; the out pointers are ours.
    unsafe {
        cinder_d3d12ma_blocks(allocator.0, &mut count, &mut pooled);
        cinder_d3d12ma_bytes(allocator.0, &mut all, &mut taken);
    }
    Some([count, pooled, all])
}

#[cfg(test)]
mod block_tests {
    use super::*;
    use crate::host::AmdGeneration;

    #[test]
    fn tex_block_mb_respects_auto_override_and_disables_on_rdna4() {
        let gib = |n: u64| n << 30;
        let mib = |n: u64| n << 20;
        assert_eq!(resolve_block_bytes(None, gib(8), gib(7), AmdGeneration::Rdna3), mib(64));
        assert_eq!(resolve_block_bytes(Some("0"), gib(8), gib(7), AmdGeneration::Rdna3), mib(64));
        assert_eq!(resolve_block_bytes(Some("auto"), gib(8), gib(7), AmdGeneration::Rdna3), mib(32));
        assert_eq!(resolve_block_bytes(Some("auto"), gib(20), gib(18), AmdGeneration::Rdna3), mib(64));
        assert_eq!(resolve_block_bytes(Some("32"), gib(20), gib(18), AmdGeneration::Rdna2), mib(32));
        assert_eq!(resolve_block_bytes(Some("16"), gib(8), gib(7), AmdGeneration::Rdna3), mib(16));
        assert_eq!(resolve_block_bytes(Some("32"), gib(8), gib(7), AmdGeneration::Rdna4), mib(64));
        assert_eq!(resolve_block_bytes(Some("32"), gib(8), gib(7), AmdGeneration::Unknown), mib(64));
        assert_eq!(resolve_block_bytes(Some("auto"), gib(8), gib(7), AmdGeneration::Rdna4), mib(64));
    }
}
