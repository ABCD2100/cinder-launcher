//! Host ray-tracing structures, the only ones the title's structures are made as.
//!
//! The title builds its structures through `XboxBvhBuilder.dll` ([`crate::bvh`] hooks the
//! calls). The DLL's prebuild, build, rehydrate and copy are not called: the prebuild is
//! answered with the host device's, and each other call is recorded on the host list of the
//! title's list as host D3D12 work in its place:
//!
//! - **prebuild** ([`prebuild`]): the host's sizes of the same inputs, translated as the build
//!   translates them ([`header`], [`describe`]: levels, counts, formats, flags, which buffers
//!   are present; no buffer is read, as D3D12's prebuild reads none). Every size the title has
//!   for a structure and its scratch comes from this call, so its arena, budget and caps count
//!   the host's bytes. Inputs the layer does not build by their description (procedural, a
//!   format or layout it does not take) are answered 0, the title's own word for no
//!   structure: it allocates and builds nothing for them;
//! - **build**: a bottom level from the call's geometry descriptions (vertex and index
//!   buffers from their host copies, each geometry's 3x4 transform as the title's bytes at the
//!   call ([`Job::transforms`]); the console's packed index format 53, as 16-bit indices, and
//!   its quantised vertex format 16 decoded by passes of ours first), a top level from its
//!   instance descriptions with every prebuilt bottom level's title address replaced by its
//!   host structure's (a pass of ours; an instance naming no host structure gets mask 0 and no
//!   structure, and is counted). An update needs the structure it updates; without one it is
//!   a full build, counted. Its scratch is the range of the title's scratch buffer the call
//!   names ([`title_scratch`]);
//! - **rehydrate**: a full build from the call's geometry descriptions (the build does not
//!   read the dehydrated bytes; diagnostics builds count their leaves' opaque bits), with
//!   scratch of the layer's own (the title gives a rehydrate none);
//! - **copy**: a clone of the source's host structure, or a compaction of it (below).
//!
//! **The title's structure memory is the layer's buffers.** Every block of it the title asks
//! for (`xmem_alloc_wc_256_or_break`: its arena's block, each top level's, the cube's and the
//! quad's) is a host buffer in the structures' state (reserved, below), and the title is
//! given its card address ([`block`]); the title's own allocator hands out ranges of the
//! arena's block as offsets from that address. So a structure the title allocates is named
//! by its card address: a build's or a copy's destination is used as it is, inside the block
//! it lies in, and an update is in place. A build or copy is refused, and counted, when the host's size is
//! larger than the range the title gave it (the arena's size entry for a range it handed out,
//! the block's size for a block) or when the address is in no such range ([`range_at`]). The
//! title's free (`xmem_free_bvh`, [`freed`]) of an arena range ends the layer's record of the
//! structure there and lets the arena have it back; of a block, releases the buffer once the
//! submissions in flight have run, and every record in it ends. The title's order (the fills
//! it waits before a free, its barriers) keeps a range from being written while a list that
//! reads what was there may run, as on the console.
//!
//! **Prebuilt structures** (a rehydrate's: the console builder's output inside a drawable's
//! streamed resource) are the one kind named by a title address, an address of streamed
//! memory. Each lies in a range on 256 bytes of a buffer of the layer's that several share
//! ([`Slab`], [`Lease`]); a rehydrate at a mapped address builds into the same range when it
//! is large enough, else into a new one. One ends when the streamed memory its address lies
//! in is taken back ([`released`]), as on the console, where it is bytes of that memory; its
//! range is free again once no top level built while it was alive can name it ([`Lease`]).
//! No buffer of the layer's that holds structures has a card range that meets streamed
//! memory's address range ([`structure_buffer`]), so a name is one kind or the other.
//!
//! The layer's record of a structure ([`Structure`], [`MAP`], by its name) says what it built
//! there: its level and flags (an update and a compaction need them), where the card writes
//! its compacted size, its copy of positions, and the buffer it lies in (held by the lists that
//! use it). Lifetime: a buffer is released only when the title frees it (a block) or its last
//! range goes (a slab), and no top level built from it and no list that used it (until that
//! list is reset) holds it. A top level holds the buffers its bottom levels lie in ([`Holds`]):
//! the arena's block and the slabs.
//!
//! Translated programs that query a structure view (`cinder_shader::emit::sites`) are bound
//! the host top level of the view's address ([`structure`]), or an empty top level of ours
//! when none was built there.
//!
//! The title's compacted-size asks are answered from the host structure's own post-build
//! information (emitted into a layer buffer at the build, copied into the title's destination
//! on the same list, which the layer puts back into title memory after the submission), and a
//! compaction copy compacts the host structure to the size in that layer buffer. Without host
//! ray tracing ([`ready`]: no hooks, or a device below tier 1.1) the calls make nothing, the
//! prebuild is the console library's own and the title's memory functions run as they were
//! ([`crate::bvh`]).
//!
//! Each host bottom level also has a copy of its triangles' positions in one pool buffer
//! ([`Range`]), written by a pass of ours ([`TRIANGLES`]) from the inputs its build reads, and
//! each host top level an array of one dword an instance: the pool offset of the copy of the
//! bottom level the instance names, or [`NONE`]. A replacement shader that declares them
//! (`shader_replace`, `positions` in its `.views`) reads both through root UAVs
//! ([`SLOT_POOL`], [`SLOT_INSTANCES`]).
//!
//! **Memory where it is used.** The blocks of the title's structure memory and the positions'
//! pool are named by addresses that must not change, and are used in a small part of their
//! size: each is a reserved buffer whose memory is mapped chunk by chunk where it is used
//! (`crate::sparse`), made whole where that cannot be. What names bytes of one holds the span
//! of those bytes for as long as it does, so a chunk is not unmapped under it: a structure's
//! record ([`Structure`]), the top levels built over it ([`Holds`]), every list that builds into
//! it, copies from or into it, or binds a top level (the list's holds, until its reset), and a
//! view-heap slot that shows a top level ([`Shown`]); a range of the pool, which its holders
//! hold ([`Range`]). A list recorded before a fill's builds and run behind them traces
//! structures it holds no span of ([`structure`] binds the record of the build before): such a
//! list is of the frame of that fill, and the title gives a structure's memory back two fills
//! after its last request at the earliest,
//! so by then it has been submitted, and an unmapping goes behind everything
//! submitted. A chunk mapped again holds anything: every taker writes its bytes before anything
//! reads them (a build, a structure copy, the passes that write a copy of positions or an
//! instance array).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::ID3DBlob;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::{Interface, PCSTR, s};

use crate::askwhy::{Ask, Who};
use crate::host::{HostList, host, transition};
use crate::sparse::{Class, Span, Sparse};

/// The pool's size, `CINDER_RT_POSITIONS_MB` (MiB, 1 to 4095: a pool offset is a dword),
/// default [`POOL_MB`]. The triangles alive are not known before a run counts them; the report
/// says the pool's most used.
fn pool_bytes() -> u64 {
    let mb = std::env::var("CINDER_RT_POSITIONS_MB")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|&mb| (1..4096).contains(&mb))
        .unwrap_or(POOL_MB);
    mb << 20
}

/// [`pool_bytes`] by default. Not measured: the triangles alive (a copy is 36 bytes a
/// triangle). Host structures were 144.1 MB in one run and 229.4 MB in another.
const POOL_MB: u64 = 512;

/// The pool's chunk where it is a reserved buffer ([`Sparse`]): its ranges are taken first fit
/// ([`Runs`]), so what is in use lies low, and a chunk of several tiles is mapped in one go.
const POOL_CHUNK: u64 = 1 << 20;

/// A chunk of a block of the title's structure memory where it is a reserved buffer: one tile
/// (where the title's allocators put a structure in a block was not read).
const BLOCK_CHUNK: u64 = 64 << 10;

/// The root UAV `u<SLOT_POOL> space1` of a replacement that declares positions: the pool
/// ([`Range`]), read only.
pub(crate) const SLOT_POOL: u8 = 254;
/// The root UAV `u<SLOT_INSTANCES + k> space1`: the instance array of the top level bound at
/// `t<SLOT_RTAS + k>` (in the pool, read only), beside the structure view `k`.
pub(crate) const SLOT_INSTANCES: u8 = cinder_shader::emit::sites::SLOT_RTAS;

/// The structure view whose instance array root UAV `slot` is.
pub(crate) fn instances_view(slot: u8) -> Option<usize> {
    let k = slot.checked_sub(SLOT_INSTANCES)?;
    (k < cinder_shader::emit::sites::RTAS_VIEWS).then_some(usize::from(k))
}

/// Whether root UAV `slot` is one of the positions' ([`SLOT_POOL`], [`SLOT_INSTANCES`]).
pub(crate) fn is_positions_slot(slot: u8) -> bool {
    slot == SLOT_POOL || instances_view(slot).is_some()
}

/// An instance array's dword for an instance whose bottom level has no copy.
const NONE: u32 = u32::MAX;

/// What the host side needs, made once: the device's ray-tracing interface, our passes,
/// the empty top level and the counters' buffer.
struct Ready {
    device: ID3D12Device5,
    decode: Pass,
    positions: Pass,
    /// The empty top level (built and run before anything could bind it),
    /// and its cached GPU virtual address.
    empty: ID3D12Resource,
    empty_gpu: u64,
    /// The sites' counters (`cinder_shader::emit::sites::RT_COUNTS` dwords), then the
    /// instance misses: written by shaders, read here, plus its cached GPU address.
    counts: ID3D12Resource,
    counts_gpu: u64,
    #[cfg(feature = "diagnostics")]
    counts_data: usize,
    /// Permanent zeroed 64 KiB upload buffer used to clear RDNA 2 RT query staging prefixes.
    post_zeros: ID3D12Resource,
    copies: Copies,
}

/// The positions' pool and passes.
struct Copies {
    /// The pool, held for the process's life (the passes and binds use `gpu`): a reserved
    /// buffer mapped where its ranges lie ([`Range`]), or one made whole.
    _pool: ID3D12Resource,
    gpu: u64,
    /// Our pass that writes a bottom level's copy ([`TRIANGLES`]).
    triangles: Pass,
    /// Our pass that copies a range of the pool to another ([`COPY`]).
    copy: Pass,
    /// [`INSTANCES`], which also writes the instance array.
    instances: Pass,
}

// SAFETY: D3D12 objects are free-threaded; `counts_data` is a persistent mapping only read.
unsafe impl Send for Ready {}
// SAFETY: as above.
unsafe impl Sync for Ready {}

static READY: OnceLock<Option<Ready>> = OnceLock::new();

/// [`Ready`], made at the first ask (from a builder hook, the prebuild's or the structure
/// memory's detour: no lock of the layer is held there, and making it runs a list of ours);
/// `None` without the builder's hooks or below ray-tracing tier 1.1.
fn ready() -> Option<&'static Ready> {
    if !crate::bvh::hooked() {
        return None;
    }
    READY
        .get_or_init(|| {
            let r = make_ready();
            if r.is_none() {
                tracing::warn!(
                    "host ray tracing: off, the title's build, rehydrate and copy calls make no structures, and the \
                     dispatches of the programs translated with host queries are dropped"
                );
            }
            r
        })
        .as_ref()
}

/// [`Ready`] if it is made, without making it.
fn made() -> Option<&'static Ready> {
    READY.get().and_then(Option::as_ref)
}

fn make_ready() -> Option<Ready> {
    let _zone = cinder_tracy::zone!("ray tracing: set-up");
    let host = host()?;
    let tier = crate::host::raytracing_tier(&host.device).unwrap_or(0);
    TIER.store(tier as u64, Ordering::Relaxed);
    tracing::info!(tier = %crate::host::tier_text(tier), "host ray tracing: the device's ray-tracing tier");
    if tier < D3D12_RAYTRACING_TIER_1_1.0 {
        tracing::warn!("host ray tracing: needs tier 1.1 (inline ray queries, the tier-1.1 vertex formats)");
        return None;
    }
    let device = host.device.cast::<ID3D12Device5>().ok()?;
    let decode = pass(&host.device, "packed indices", DECODE, &DECODE_ROOT)?;
    let positions = pass(&host.device, "quantised positions", POSITIONS, &POSITIONS_ROOT)?;
    let size = pool_bytes();
    let Some(copies) = make_copies(&host.device, size) else {
        tracing::warn!(
            mb = size >> 20,
            "host ray tracing: the positions' pool or passes could not be made (its size: CINDER_RT_POSITIONS_MB)"
        );
        return None;
    };
    tracing::info!(mb = size >> 20, "host ray tracing: on, the triangles' positions are copied into a pool");
    #[cfg(feature = "diagnostics")]
    let (counts, counts_data) = match counts_heap_for(true) {
        CountsHeap::CpuShared => {
            let (counts, data) = host.shared_buffer(crate::hostmem::Pool::RayTracing, COUNTS_BYTES)?;
            // SAFETY: the mapping of a buffer of that many bytes.
            unsafe { std::ptr::write_bytes(data, 0, COUNTS_BYTES as usize) };
            (counts, data as usize)
        }
        CountsHeap::DeviceLocal => unreachable!(),
    };
    #[cfg(not(feature = "diagnostics"))]
    let counts = match counts_heap_for(false) {
        CountsHeap::DeviceLocal => host.uav_buffer(crate::hostmem::Pool::RayTracing, COUNTS_BYTES)?,
        CountsHeap::CpuShared => unreachable!(),
    };
    crate::host::name(&counts, || "host ray tracing counts".into());
    let empty = make_empty(host, &device)?;
    // SAFETY: live buffers owned by `Ready` for the process lifetime.
    let empty_gpu = unsafe { empty.GetGPUVirtualAddress() };
    let counts_gpu = unsafe { counts.GetGPUVirtualAddress() };
    let (post_zeros, zeros_ptr) = host.upload_buffer(crate::hostmem::Pool::RayTracing, POST_ZERO_BYTES)?;
    // SAFETY: newly allocated upload buffer of POST_ZERO_BYTES.
    unsafe { std::ptr::write_bytes(zeros_ptr, 0, POST_ZERO_BYTES as usize) };
    crate::host::name(&post_zeros, || "host ray tracing: post-build zeros".into());
    Some(Ready {
        device,
        decode,
        positions,
        empty,
        empty_gpu,
        counts,
        counts_gpu,
        #[cfg(feature = "diagnostics")]
        counts_data,
        post_zeros,
        copies,
    })
}

/// The pool (in unordered access for good: it is written on some lists and read on others,
/// on both queues, and no list knows at its recording what state another left it in; a buffer
/// is promoted to it from the common state at its first use in a list) and its passes. The
/// pool is a reserved buffer ([`Sparse`], chunks of [`POOL_CHUNK`]): a run uses what its
/// triangles need of it, and its offsets stay where they are. Where one cannot be made it is
/// made whole.
fn make_copies(device: &ID3D12Device, size: u64) -> Option<Copies> {
    let triangles = pass(device, "triangle positions", TRIANGLES, &TRIANGLES_ROOT)?;
    let copy = pass(device, "copies of positions", COPY, &COPY_ROOT)?;
    let instances = pass(device, "instances with their copies", INSTANCES, &INSTANCES_ROOT)?;
    const WHAT: &str = "ray tracing positions' pool";
    let sparse = Sparse::new(size, POOL_CHUNK, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, Class::Positions);
    let pool = match &sparse {
        Some(s) => {
            crate::host::note_buffer(WHAT, s.resource(), size);
            s.resource().clone()
        }
        None => {
            crate::sparse::whole(Class::Positions);
            buffer(size, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, WHAT)?
        }
    };
    crate::host::name(&pool, || "host ray tracing: the positions' pool".into());
    // SAFETY: a live buffer.
    let gpu = unsafe { pool.GetGPUVirtualAddress() };
    *ranges() = Some(Pool::new(size, sparse));
    Some(Copies { _pool: pool, gpu, triangles, copy, instances })
}

/// The first dwords of the counts buffer: the sites' counters, the instance misses, then the
/// samples of the committed hits (`cinder_shader::emit::sites::SAMPLES_AT`).
const COUNT_DWORDS: u32 = cinder_shader::emit::sites::SAMPLES_AT + cinder_shader::emit::sites::SAMPLES;

/// The counts buffer has [`POSITION_COUNTS`] dwords from here: what a
/// replacement that reads positions counts (`shaders/replace/README.md`, "Ray tracing"): per
/// block b (0 to 3) at 3b lanes at the block's position test, lanes with positions, normals of
/// length 0; at 12 lanes at the facing test, lanes passing it. The replacement writes them at
/// byte 4 x this (34000), which its sources state (`RT_COUNTS_AT`); the dwords between
/// [`COUNT_DWORDS`] and it are unused.
pub(crate) const POSITION_COUNTS_AT: u32 = 34000 / 4;
const POSITION_COUNTS: u32 = 16;
const _: () = assert!(COUNT_DWORDS <= POSITION_COUNTS_AT);

/// Dwords of the counts buffer.
const COUNTS_DWORDS: u32 = POSITION_COUNTS_AT + POSITION_COUNTS;

/// Byte size of the counts buffer (`u252`).
const COUNTS_BYTES: u64 = (COUNTS_DWORDS as u64) * 4;

/// Heap selection for `Ready::counts` (`u252`).
///
/// Only `diagnostics` builds read `counts_data` on the CPU (every 5 s). Non-diagnostics
/// builds bind `counts` exclusively as a GPU root UAV, so allocating it in device-local
/// `DEFAULT` VRAM avoids PCIe L0 atomic serialization when full-screen RT replacement
/// shaders (6 V-buffer passes) and `INSTANCES` execute `InterlockedAdd` on `u252`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CountsHeap {
    DeviceLocal,
    CpuShared,
}

const fn counts_heap_for(diagnostics: bool) -> CountsHeap {
    if diagnostics {
        CountsHeap::CpuShared
    } else {
        CountsHeap::DeviceLocal
    }
}

// ---- the pool ----

/// A range of the pool: a bottom level's copy of its triangles' positions, or a top level's
/// instance array. Its bytes go back to the pool when the last holder lets it go: the host
/// structure it belongs to, the top levels built while it was alive, and each list that wrote
/// or bound it (until that list is reset), as for a structure's buffer. Those are every list
/// that names its bytes (a pass that writes it, a copy from or into it, a bind of the top level
/// whose array it is or whose instances' copies it holds), so the range holds the span of its
/// bytes in a reserved pool ([`Span`]): they are mapped while it lives. A pass writes a copy or
/// an array before anything reads it, so a chunk mapped anew holds nothing that is read.
///
/// A copy: dword 0 the geometries G, dwords 1 to G the first triangle of each geometry, dword
/// G + 1 the triangles; from byte 4 (G + 2) 36 bytes a triangle, its three vertices' float3 in
/// the order of its indices, after the geometry's Transform3x4 (the bottom level's space). An
/// array: one dword an instance, in the top level's instance order: the pool offset of the
/// copy of the bottom level the instance names, or [`NONE`].
pub(crate) struct Range {
    at: u64,
    len: u64,
    /// A copy's triangles; 0 for an array.
    triangles: u64,
    array: bool,
    /// Its bytes' memory in a reserved pool ([`allocate`]); `None` in a whole one.
    span: Option<Span>,
}

impl Drop for Range {
    fn drop(&mut self) {
        if let Some(p) = ranges().as_mut() {
            p.give(self);
        }
    }
}

/// Free runs of a range of bytes, taken first fit: offset to length, none touching another. The
/// positions' pool ([`Pool`]) and each buffer of the prebuilt structures ([`Slab`]) are one.
struct Runs {
    by_offset: BTreeMap<u64, u64>,
    // No run before `from` fits `minimum` bytes. On a miss use `u64::MAX`,
    // which cannot start a nonempty run.
    from: u64,
    minimum: u64,
}

impl Runs {
    /// `len` bytes, all free.
    fn new(len: u64) -> Runs {
        Runs {
            by_offset: BTreeMap::from([(0, len)]),
            from: 0,
            minimum: 0,
        }
    }

    fn first_fit(&mut self, len: u64) -> Option<u64> {
        let found = if len < self.minimum || self.from == 0 {
            self.by_offset.iter().find(|e| *e.1 >= len)
        } else if self.from == u64::MAX {
            return None;
        } else {
            self.by_offset.range(self.from..).find(|e| *e.1 >= len)
        };
        let at = found.map(|(&at, _)| at);
        self.from = at.unwrap_or(u64::MAX);
        self.minimum = len;
        at
    }

    /// The first free run of `len` bytes.
    fn take(&mut self, len: u64) -> Option<u64> {
        let at = self.first_fit(len)?;
        self.take_at(at, len)
    }

    fn take_at(&mut self, at: u64, len: u64) -> Option<u64> {
        let free = self.by_offset.remove(&at)?;
        debug_assert!(free >= len);
        if free > len {
            self.by_offset.insert(at + len, free - len);
        }
        Some(at)
    }

    /// `len` bytes at `at` free again, joined with the free runs beside them.
    fn give(&mut self, at: u64, len: u64) {
        let (mut from, mut n) = (at, len);
        if let Some((&before, &l)) = self.by_offset.range(..at).next_back()
            && before + l == at
        {
            self.by_offset.remove(&before);
            from = before;
            n += l;
        }
        if let Some(l) = self.by_offset.remove(&(at + len)) {
            n += l;
        }
        // Only a return can create a new fit before the previous one.
        if n >= self.minimum {
            self.from = self.from.min(from);
        }
        self.by_offset.insert(from, n);
    }
}

#[cfg(test)]
mod runs_cursor_tests {
    use std::collections::BTreeMap;

    /// Takes and returns in any order and of any size get the places the
    /// plain search from the first free run gives.
    #[test]
    fn the_cursor_gives_the_places_of_the_plain_search() {
        let mut seed = 0x1570_9E37_79B9_7F4Au64;
        let mut next = |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        for round in 0..200u64 {
            let size = 16 + next(200);
            let mut runs = super::Runs::new(size);
            let mut plain = BTreeMap::from([(0u64, size)]);
            let mut out: Vec<(u64, u64)> = Vec::new();
            for _ in 0..400 {
                if out.is_empty() || next(5) < 3 {
                    let len = 1 + next(if round % 2 == 0 { 4 } else { 24 });
                    let want = plain.iter().find(|e| *e.1 >= len).map(|(&at, &free)| (at, free));
                    if let Some((at, free)) = want {
                        plain.remove(&at);
                        if free > len {
                            plain.insert(at + len, free - len);
                        }
                        out.push((at, len));
                    }
                    assert_eq!(runs.take(len), want.map(|w| w.0));
                } else {
                    let (at, len) = out.swap_remove(next(out.len() as u64) as usize);
                    runs.give(at, len);
                    let (mut from, mut n) = (at, len);
                    if let Some((&before, &l)) = plain.range(..at).next_back()
                        && before + l == at
                    {
                        plain.remove(&before);
                        (from, n) = (before, n + l);
                    }
                    n += plain.remove(&(at + len)).unwrap_or(0);
                    plain.insert(from, n);
                }
                assert_eq!(runs.by_offset, plain);
            }
        }
    }

    #[test]
    fn first_fit_revisits_smaller_holes_and_merged_returns() {
        let mut runs = super::Runs::new(12 * 256);
        for i in 0..12 {
            assert_eq!(runs.take(256), Some(i * 256));
        }
        for i in [0, 2, 4, 7, 8, 9] {
            runs.give(i * 256, 256);
        }
        assert_eq!(runs.first_fit(512), Some(7 * 256));
        assert_eq!(runs.take(768), Some(7 * 256));
        assert_eq!(runs.take(512), None);
        assert_eq!(runs.take(768), None);
        runs.give(256, 256);
        assert_eq!(runs.take(512), Some(0));
        assert_eq!(runs.first_fit(512), None);
        assert_eq!(runs.take(256), Some(512));
        assert_eq!(runs.take(256), Some(1024));
        assert_eq!(runs.take(256), None);
    }
}

/// The pool's ranges: free ones by offset, and what is in use (for the report).
#[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
struct Pool {
    size: u64,
    /// The pool's buffer where it is reserved.
    sparse: Option<Arc<Sparse>>,
    free: Runs,
    used: u64,
    most: u64,
    copies: u64,
    copy_bytes: u64,
    triangles: u64,
    arrays: u64,
    array_bytes: u64,
}

impl Pool {
    fn new(size: u64, sparse: Option<Arc<Sparse>>) -> Pool {
        Pool {
            size,
            sparse,
            free: Runs::new(size),
            used: 0,
            most: 0,
            copies: 0,
            copy_bytes: 0,
            triangles: 0,
            arrays: 0,
            array_bytes: 0,
        }
    }

    /// The first free range of `len` bytes (a multiple of 16).
    fn take(&mut self, len: u64, triangles: u64, array: bool) -> Option<Range> {
        let at = self.free.take(len)?;
        self.used += len;
        self.most = self.most.max(self.used);
        if array {
            self.arrays += 1;
            self.array_bytes += len;
        } else {
            self.copies += 1;
            self.copy_bytes += len;
            self.triangles += triangles;
        }
        Some(Range { at, len, triangles, array, span: None })
    }

    /// `r`'s bytes free again, joined with the free ranges beside them.
    fn give(&mut self, r: &Range) {
        self.free.give(r.at, r.len);
        self.used -= r.len;
        if r.array {
            self.arrays -= 1;
            self.array_bytes -= r.len;
        } else {
            self.copies -= 1;
            self.copy_bytes -= r.len;
            self.triangles -= r.triangles;
        }
    }
}

static POOL: Mutex<Option<Pool>> = Mutex::new(None);

/// The pool's ranges (taken inside [`map`]'s lock where both are held, never the reverse; the
/// reserved pool's lock, `crate::sparse`, is taken after this one, never before).
fn ranges() -> std::sync::MutexGuard<'static, Option<Pool>> {
    POOL.lock().unwrap_or_else(|e| e.into_inner())
}

/// A range of `len` bytes (on 16), or `None` when the pool has no room. In a reserved pool the
/// range takes the span of its bytes now (memory for its chunks that have none): where no heap
/// memory can be had it is refused as with no room.
fn allocate(len: u64, triangles: u64, array: bool) -> Option<Arc<Range>> {
    let len = len.max(16).next_multiple_of(16);
    let (taken, sparse) = {
        let mut p = ranges();
        let p = p.as_mut()?;
        (p.take(len, triangles, array), p.sparse.clone())
    };
    // (a range refused here drops, outside the pool's lock, and gives its bytes back)
    let r = taken.and_then(|mut r| {
        if let Some(s) = &sparse {
            r.span = Some(s.span(r.at, r.len)?);
        }
        Some(Arc::new(r))
    });
    if r.is_none() {
        POS[if array { X_ARRAYS_REFUSED } else { X_REFUSED }].fetch_add(1, Ordering::Relaxed);
    }
    r
}

/// The triangles of a geometry as the host builds it (D3D12's primitive indices run below it).
fn triangles_of(d: &D3D12_RAYTRACING_GEOMETRY_DESC) -> u32 {
    // SAFETY: triangle descriptions (`geometry` makes only those).
    let t = unsafe { d.Anonymous.Triangles };
    if t.VertexCount == 0 || t.VertexBuffer.StartAddress == 0 {
        0
    } else if t.IndexFormat == DXGI_FORMAT_UNKNOWN {
        t.VertexCount / 3
    } else {
        t.IndexCount / 3
    }
}

/// The bytes of a copy of `geometries`, with their triangles.
fn copy_len(geometries: &[D3D12_RAYTRACING_GEOMETRY_DESC]) -> (u64, u64) {
    let triangles: u64 = geometries.iter().map(|g| u64::from(triangles_of(g))).sum();
    (4 * (geometries.len() as u64 + 2) + 36 * triangles, triangles)
}

/// Positions' counts ([`POS`]): copies written (and of them in their own range again), their
/// triangles, copies refused (no room), copies of a copy, instance arrays written, arrays
/// refused (no room: the top level gets no host structure), and (diagnostics builds, counted
/// on the CPU from the instance descriptions the call read) instances whose bottom level has a
/// copy and instances whose bottom level has a host structure without one.
const X_WRITTEN: usize = 0;
const X_IN_PLACE: usize = 1;
const X_TRIANGLES: usize = 2;
const X_REFUSED: usize = 3;
const X_COPIED: usize = 4;
const X_ARRAYS: usize = 5;
const X_ARRAYS_REFUSED: usize = 6;
#[cfg(feature = "diagnostics")]
const X_WITH: usize = 7;
#[cfg(feature = "diagnostics")]
const X_WITHOUT: usize = 8;
/// Instance arrays made anew at another place for a top level that had one ([`instance_array`]).
const X_ARRAYS_MOVED: usize = 9;
static POS: [AtomicU64; 10] = [const { AtomicU64::new(0) }; 10];

/// The empty top level, built on a list of ours and run now.
fn make_empty(host: &'static crate::host::Host, device: &ID3D12Device5) -> Option<ID3D12Resource> {
    let inputs = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
        Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL,
        DescsLayout: D3D12_ELEMENTS_LAYOUT_ARRAY,
        ..Default::default()
    };
    let mut info = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
    // SAFETY: plain inputs, no descriptions.
    unsafe { device.GetRaytracingAccelerationStructurePrebuildInfo(&inputs, &mut info) };
    if !has_result(&info) {
        return None;
    }
    let structure = buffer(
        info.ResultDataMaxSizeInBytes,
        D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE,
        "ray tracing structure",
    )?;
    let scratch =
        buffer(info.ScratchDataSizeInBytes.max(256), D3D12_RESOURCE_STATE_UNORDERED_ACCESS, "ray tracing scratch")?;
    crate::host::name(&structure, || "host ray tracing: the empty top level".into());
    let list = host.new_list().ok()?;
    let l4 = list.list.cast::<ID3D12GraphicsCommandList4>().ok()?;
    // SAFETY: an open list of ours and live buffers.
    unsafe {
        let desc = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
            DestAccelerationStructureData: structure.GetGPUVirtualAddress(),
            Inputs: inputs,
            SourceAccelerationStructureData: 0,
            ScratchAccelerationStructureData: scratch.GetGPUVirtualAddress(),
        };
        l4.BuildRaytracingAccelerationStructure(&desc, None);
    }
    list.keep(&scratch);
    list.close();
    host.execute(&[&list]);
    Some(structure)
}

/// Preserve the default lane unless a smaller texture block was explicitly selected.
pub(crate) fn rt_heap_kind() -> crate::heaps::Kind {
    if crate::texheap::small_block_active() {
        crate::heaps::Kind::CardRt
    } else {
        crate::heaps::Kind::Card
    }
}

pub(crate) fn compact_prebuilt_allowed_for(
    asked: Option<bool>,
    amd_gen: crate::host::AmdGeneration,
) -> bool {
    if amd_gen == crate::host::AmdGeneration::Rdna4 {
        return false;
    }
    if !matches!(amd_gen, crate::host::AmdGeneration::Rdna2 | crate::host::AmdGeneration::Rdna3) {
        return false;
    }
    asked.unwrap_or(false)
}

fn compact_prebuilt_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let asked = cinder_core::switch::asked("CINDER_RT_COMPACT_PREBUILT");
        let amd_gen = crate::host::host_if_initialized()
            .map_or(crate::host::AmdGeneration::Unknown, |h| h.amd_generation_kind());
        let allowed = compact_prebuilt_allowed_for(asked, amd_gen);
        if asked == Some(true) && !allowed {
            tracing::warn!(
                amd_family = amd_gen.label(),
                "host ray tracing: CINDER_RT_COMPACT_PREBUILT is restricted to RDNA 2/3 and forcibly disabled on this GPU"
            );
        } else if allowed {
            tracing::info!(
                amd_family = amd_gen.label(),
                "host ray tracing: static prebuilt BLAS compaction enabled (CINDER_RT_COMPACT_PREBUILT=1)"
            );
        }
        allowed
    })
}

/// A recording can be dropped without submission, or replayed. Its hold
/// ends only at reset/destruction, after *all* its submissions have finished.
/// Never lock MAP from a deferred-list destructor (recording takes MAP first).
struct CompactRecording {
    held: std::sync::Weak<()>,
    recorded: Recorded,
}

impl CompactRecording {
    fn on(l: &HostList, recorded: Recorded) -> Self {
        let token = Arc::new(());
        let held = Arc::downgrade(&token);
        l.hold(Box::new(token));
        Self { held, recorded }
    }

    fn done(&self) -> Option<bool> {
        self.held.upgrade().is_none().then(|| self.recorded.submitted())
    }
}

enum PrebuiltCompact {
    Building(CompactRecording),
    Ready,
    Reserving(std::sync::Weak<()>),
    Copying(CompactRecording, Arc<Lease>),
}

/// A device-local buffer that shaders may write, starting in `state`; `what` it is for, as
/// `crate::host::note_buffer` logs it. Counted as ray tracing's (`crate::hostmem`): every
/// caller is.
#[track_caller]
fn buffer(size: u64, state: D3D12_RESOURCE_STATES, what: &'static str) -> Option<ID3D12Resource> {
    let host = host()?;
    // A piece of a heap of ours (`crate::heaps`): a build writes its
    // structure and uses its scratch as it likes, and the decoded inputs and
    // instance arrays are written before the build reads them.
    if let Some(made) = crate::heaps::buffer(
        &host.device,
        rt_heap_kind(),
        crate::hostmem::Pool::RayTracing,
        size.max(256).next_multiple_of(256),
        state,
        D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
    ) {
        crate::host::note_buffer(what, &made, size);
        return Some(made);
    }
    crate::made::at(what, size);
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size.max(256).next_multiple_of(256),
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: plain creation of a buffer.
    let r = unsafe {
        host.device
            .CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made)
    };
    match r {
        Ok(()) => made.inspect(|b| {
            crate::hostmem::committed(crate::hostmem::Pool::RayTracing, &heap, b);
            crate::host::note_buffer(what, b, size);
        }),
        Err(e) => {
            C[C_NO_MEMORY].fetch_add(1, Ordering::Relaxed);
            tracing::warn!(error = %e, size, "host ray tracing: no buffer");
            None
        }
    }
}

// ---- counts ----

static TIER: AtomicU64 = AtomicU64::new(0);

const C_BUILDS: usize = 0;
const C_UPDATES: usize = 1;
const C_REHYDRATES: usize = 2;
const C_COPIES: usize = 3;
const C_UPDATE_WITHOUT: usize = 4;
const C_TOPS: usize = 5;
const C_FREED: usize = 6;
const C_FREED_OTHER: usize = 7;
const C_COPY_WITHOUT: usize = 8;
const C_NO_MEMORY: usize = 9;
const C_NO_LIST: usize = 10;
const C_IN_PLACE: usize = 11;
const C_DECODED: usize = 12;
/// Geometries of vertex format 16 decoded, and their vertices.
const C_POSITIONS: usize = 13;
const C_POSITION_VERTICES: usize = 14;
/// The title's build, rehydrate and copy calls.
const C_CALL_BUILDS: usize = 15;
const C_CALL_REHYDRATES: usize = 16;
const C_CALL_COPIES: usize = 17;
/// Copies in the compacting mode made as host compactions, and their bytes before
/// and after; such copies made as clones because the source was built without
/// ALLOW_COMPACTION, or because its compacted size was not read back yet; copies of a mode
/// other than clone and compact (made as clones).
const C_COMPACTED: usize = 18;
const C_COMPACTED_FROM: usize = 19;
const C_COMPACTED_TO: usize = 20;
const C_COMPACT_UNFLAGGED: usize = 21;
const C_COMPACT_UNREAD: usize = 22;
const C_COPY_OTHER_MODE: usize = 23;
/// The title's post-build asks for a compacted size, the ones given (copied into
/// its destination), the ones of a structure built without ALLOW_COMPACTION, the ones whose
/// destination has no copy the title reads back (none, the GPU's own memory, a buffer
/// object's upload); asks of another info type.
const C_POST_ASKED: usize = 24;
const C_POST_GIVEN: usize = 25;
const C_POST_UNFLAGGED: usize = 26;
const C_POST_NO_COPY: usize = 27;
const C_POST_OTHER_TYPE: usize = 28;
/// Compacted-size asks of a structure built with ALLOW_COMPACTION whose call's
/// post-build buffer could not be made.
const C_POST_NO_BUFFER: usize = 29;
/// Geometry transforms put in lists' upload memory at the title's call ([`place_transforms`]).
const C_TRANSFORMS: usize = 30;
/// The title's prebuilds answered with the host's sizes, of a bottom level and of a top level;
/// answered by the console library (no host ray tracing); given a stream description.
const C_PREBUILD_BOTTOM: usize = 31;
const C_PREBUILD_TOP: usize = 32;
const C_PREBUILD_CONSOLE: usize = 33;
const C_PREBUILD_STREAM: usize = 34;
/// Structures ended with the streamed memory their title address lies in ([`released`]), and
/// of them those that lay in no [`Slab`] (made by no rehydrate: none is expected there);
/// rehydrates at an address where a structure stands ([`rehydrated`]); instances of a top-level
/// build naming a structure ended with its memory (diagnostics builds, [`count_instances`]);
/// [`Slab`]s made and released.
const C_ENDED_WITH_MEMORY: usize = 35;
const C_ENDED_UNLEASED: usize = 36;
const C_REHYDRATE_OVER: usize = 37;
#[cfg(feature = "diagnostics")]
const C_NAMED_ENDED: usize = 38;
const C_SLABS_MADE: usize = 39;
const C_SLABS_RELEASED: usize = 40;
/// The title's structure memory ([`block`], [`freed`]): blocks made as host buffers,
/// released at the title's free, made by the title's own function (no buffer could be made);
/// builds and copies refused because the host's size is larger than the range the title gave
/// them, and because their address is in no range the title handed out of a block of ours;
/// frees of an address that is neither a range the arena handed out nor a block; buffers kept
/// aside for meeting streamed memory's range.
const C_BLOCKS_MADE: usize = 41;
const C_BLOCKS_RELEASED: usize = 42;
const C_BLOCKS_TITLE: usize = 43;
const C_LARGER: usize = 44;
const C_UNPLACED: usize = 45;
const C_FREED_NEITHER: usize = 46;
const C_ASIDE: usize = 47;
/// Builds refused for their scratch ([`title_scratch`]): the description names none, the
/// address is in no memory the card owns, the range is smaller than the host's need, the host
/// address is not on 256 bytes.
const C_SCRATCH_NONE: usize = 48;
const C_SCRATCH_NOT_OWNED: usize = 49;
const C_SCRATCH_SHORT: usize = 50;
const C_SCRATCH_UNALIGNED: usize = 51;
/// Updates of a structure whose update before left another compacted size than its full
/// build's ([`Structure::resized`]).
const C_UPDATE_RESIZED: usize = 52;
/// Packed index buffers an update took from its structure's full build ([`Kept`]), not decoded.
const C_DECODES_KEPT: usize = 53;
/// Updates given no compacted size: their structure is not compacted again and the title asks
/// none ([`takes_size`]).
const C_UPDATE_UNSIZED: usize = 54;
/// Refusals of a build by [`Refusal`], from here; then prebuilds answered 0, by [`Refusal`],
/// from [`C_PREBUILD_ZERO`].
const C_REFUSED: usize = 55;
/// Structure buffers made before streamed memory's range was reserved that meet it
/// ([`window_opened`]; a total, not a count since the last report).
static MET_AT_OPEN: AtomicU64 = AtomicU64::new(0);
const C_PREBUILD_ZERO: usize = C_REFUSED + Refusal::ALL.len();
static C: [AtomicU64; C_PREBUILD_ZERO + Refusal::ALL.len()] = [const { AtomicU64::new(0) }; C_PREBUILD_ZERO + Refusal::ALL.len()];

/// Per program of the site table (`cinder_shader::emit::sites::program`): its structure
/// views bound to a host top level, to the empty one, its dispatches dropped before the host
/// side was ready, and its dispatches bound with its walks.
const P_BOUND_HOST: usize = 0;
const P_BOUND_EMPTY: usize = 1;
const P_DROPPED: usize = 2;
const P_WALKS_BOUND: usize = 3;
static P: [[AtomicU64; 4]; cinder_shader::emit::sites::PROGRAMS] =
    [const { [const { AtomicU64::new(0) }; 4] }; cinder_shader::emit::sites::PROGRAMS];

/// The same counts (the first three) for each program outside the table whose structure
/// views its replacement declares (`shader_replace`, `<hash>.<stage>.views`), by hash, since
/// the last report.
#[cfg(feature = "diagnostics")]
static DECLARED: Mutex<Vec<(String, [u64; 3])>> = Mutex::new(Vec::new());

/// Counts `what` for the program with this hash (as logs name it): in [`P`] if it is in the
/// table, else (diagnostics builds) in [`DECLARED`]: a structure slot outside the table is
/// one a replacement declares.
fn count(hash: &str, what: usize) {
    if let Some(k) = u64::from_str_radix(hash, 16).ok().and_then(cinder_shader::emit::sites::program) {
        P[k][what].fetch_add(1, Ordering::Relaxed);
        return;
    }
    #[cfg(feature = "diagnostics")]
    if what < 3 {
        let mut d = DECLARED.lock().unwrap_or_else(|e| e.into_inner());
        match d.iter_mut().find(|e| e.0 == hash) {
            Some(e) => e.1[what] += 1,
            None => {
                let mut n = [0; 3];
                n[what] = 1;
                d.push((hash.to_owned(), n));
            }
        }
    }
}
/// Bytes of the layer's own scratch (a rehydrate call's builds) of one call, the most.
static SCRATCH_MOST: AtomicU64 = AtomicU64::new(0);

/// Why a structure gets no host structure. Those [`header`] and [`describe`] find (a format, a
/// stride, procedural, the layout, a description that cannot be read) are of the description
/// alone, and the prebuild answers 0 for them; the others only a build's buffers show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Refusal {
    VertexFormat,
    IndexFormat,
    /// A stride that is not a multiple of the vertex format's component (the description), or
    /// a buffer's host address that is not on its element's size (the build).
    Alignment,
    /// A vertex, index or instance buffer with no host copy.
    NoCopy,
    Procedural,
    /// Descriptions through an array of pointers.
    Layout,
    /// A description that cannot be read.
    Unreadable,
    /// Vertex format 16 whose header (the 32 bytes before the vertex buffer) is not readable
    /// title memory.
    Header,
    DispatchLimit,
}

impl Refusal {
    const ALL: [Refusal; 9] = [
        Refusal::VertexFormat,
        Refusal::IndexFormat,
        Refusal::Alignment,
        Refusal::NoCopy,
        Refusal::Procedural,
        Refusal::Layout,
        Refusal::Unreadable,
        Refusal::Header,
        Refusal::DispatchLimit,
    ];

    #[cfg(feature = "diagnostics")]
    fn name(self) -> &'static str {
        match self {
            Refusal::VertexFormat => "vertex format",
            Refusal::IndexFormat => "index format",
            Refusal::Alignment => "alignment",
            Refusal::NoCopy => "no host copy",
            Refusal::Procedural => "procedural",
            Refusal::Layout => "array of pointers",
            Refusal::Unreadable => "unreadable",
            Refusal::Header => "format 16 header",
            Refusal::DispatchLimit => "decode dispatch too large",
        }
    }

    fn index(self) -> usize {
        Refusal::ALL.iter().position(|r| *r == self).unwrap_or(0)
    }

    /// A build refused.
    fn count(self) {
        C[C_REFUSED + self.index()].fetch_add(1, Ordering::Relaxed);
    }

    /// A prebuild answered 0.
    fn zero(self) {
        C[C_PREBUILD_ZERO + self.index()].fetch_add(1, Ordering::Relaxed);
    }
}

// ---- the map ----

/// The layer's record of a host structure, by its name in [`MAP`].
struct Structure {
    /// The buffer it lies in: the [`Block`] of the title's structure memory its name lies in, or
    /// its [`Slab`]'s ([`lease`](Structure::lease)).
    resource: ID3D12Resource,
    /// Its card address: its name for one the title allocates, its range's for a prebuilt one.
    gpu: u64,
    /// The host's size of it.
    size: u64,
    /// Its range of a [`Slab`]: a prebuilt structure's (made by a rehydrate). `None`: one the
    /// title allocates.
    lease: Option<Arc<Lease>>,
    /// One the title allocates in a reserved [`Block`]: the span of its bytes ([`placed`]), held
    /// by the record, the top levels built over it ([`Holds`]) and every list and heap slot that
    /// names it. `None` in a slab or a block made whole.
    span: Option<Arc<Span>>,
    top: bool,
    /// Built with `ALLOW_UPDATE`.
    updatable: bool,
    /// Host build flags (without `PERFORM_UPDATE`) used when this structure was built,
    /// checked before permitting an in-place `PERFORM_UPDATE`.
    build_flags: u32,
    /// Stable signature of the geometry/instance layout used when this structure was built,
    /// checked before permitting an in-place `PERFORM_UPDATE`.
    geom_sig: u64,
    /// A top level: the bottom levels alive when it was built (what its instances may name).
    holds: Option<Arc<Holds>>,
    /// Previous top-level `holds` kept alive while an in-place rebuild is recorded
    /// but has not finished on the GPU yet, cleared by [`SwapShown::drop`] or [`Remake::drop`].
    prev_holds: Option<Arc<Holds>>,
    /// Previous top-level `span` kept alive while an in-place rebuild is pending.
    prev_span: Option<Arc<Span>>,
    /// Monotonic generation of the build that last updated this record, matched
    /// before clearing `prev_holds`/`prev_span`.
    build_gen: u64,
    /// A bottom level's copy of its positions, a top level's instance
    /// array (none for a bottom level whose copy was refused, or with no triangles).
    range: Option<Arc<Range>>,
    /// A top level: the copies of the bottom levels alive when it was built.
    ranges: Option<Arc<Vec<Arc<Range>>>>,
    /// Built with `ALLOW_COMPACTION` (a clone keeps the flag; a compacted structure is not
    /// compacted again).
    compactable: bool,
    /// Owned by this generation only. Replacement cancels publication.
    prebuilt: Option<PrebuiltCompact>,
    /// Where the card writes the compacted size of the full build it stands on (a [`PostBuild`]
    /// and its qword), kept through its updates: the size the title is given (only a full build
    /// asks) and sizes a compaction copy's destination from.
    compacted: Option<(Arc<PostBuild>, u32)>,
    /// An updated structure: where the card writes its newest update's compacted size.
    updated: Option<(Arc<PostBuild>, u32)>,
    /// A bottom level built with `ALLOW_UPDATE`: its packed index buffers as its full build
    /// decoded them, which its updates take ([`Kept`]). A copy keeps its source's.
    indices: Option<Arc<Kept>>,
    /// The host list that recorded this version, and whether it has been submitted since:
    /// until then a trace on another list does not see it ([`structure`]).
    recorded: Recorded,
    /// A top level: the earlier versions a trace on another list may still bind, oldest
    /// first, from the newest one submitted when this one was recorded ([`earlier_of`]).
    earlier: Vec<Earlier>,
}

/// Monotonic counter for [`Structure::build_gen`].
static BUILD_GEN: AtomicU64 = AtomicU64::new(1);

/// Which host list recorded a version of a structure, and whether that list has been
/// submitted since. A version recorded on another list that is not submitted yet may run
/// after a trace recorded now, or never: its memory is not built yet, or never will be (a slab
/// range of a copy, the first build of a top level), and a trace over it reads garbage
/// (upstream vodka #3295 / vodka-rdna 55445547). Only earlier commands of the same list, and
/// lists submitted before, are ordered before the trace.
#[derive(Clone)]
struct Recorded {
    list: u64,
    submitted: Arc<std::sync::atomic::AtomicBool>,
}

impl Recorded {
    /// A version recorded on `l` now: submitted when `l` is (its submission-time steps).
    fn on(l: &HostList) -> Recorded {
        let submitted = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mark = submitted.clone();
        l.defer_host(move || mark.store(true, Ordering::Release));
        Recorded { list: l.id(), submitted }
    }

    fn submitted(&self) -> bool {
        self.submitted.load(Ordering::Acquire)
    }

    /// Whether a command recorded on `list` now may see the version.
    fn visible_to(&self, list: u64) -> bool {
        self.list == list || self.submitted()
    }
}

/// What a trace binds of an earlier version of a top level, held as the version held it.
#[derive(Clone)]
struct Earlier {
    recorded: Recorded,
    resource: ID3D12Resource,
    gpu: u64,
    span: Option<Arc<Span>>,
    holds: Option<Arc<Holds>>,
    range: Option<Arc<Range>>,
    ranges: Option<Arc<Vec<Arc<Range>>>>,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Earlier {}

/// The earlier versions a new version of the top level `old` was put over keeps: `old`'s,
/// and `old` itself, from the newest one submitted (no list needs an older one: a submitted
/// version is visible to every list); none over a bottom level.
fn earlier_of(old: Option<&Structure>) -> Vec<Earlier> {
    let Some(old) = old.filter(|s| s.top) else { return Vec::new() };
    let mut earlier = old.earlier.clone();
    earlier.push(Earlier {
        recorded: old.recorded.clone(),
        resource: old.resource.clone(),
        gpu: old.gpu,
        span: old.span.clone(),
        holds: old.holds.clone(),
        range: old.range.clone(),
        ranges: old.ranges.clone(),
    });
    from_newest_submitted(&mut earlier, |e| e.recorded.submitted());
    earlier
}

/// Drops what lies before the newest entry of `versions` (oldest first) that is submitted.
fn from_newest_submitted<T>(versions: &mut Vec<T>, submitted: impl Fn(&T) -> bool) {
    if let Some(newest) = versions.iter().rposition(submitted) {
        versions.drain(..newest);
    }
}

/// The version a command recorded on `list` now may see: `Some(None)` the current one,
/// `Some(Some(i))` `earlier[i]` (oldest first: the newest that it may), `None` none yet.
fn visible_version<T>(
    list: u64,
    current: &Recorded,
    earlier: &[T],
    recorded: impl Fn(&T) -> &Recorded,
) -> Option<Option<usize>> {
    if current.visible_to(list) {
        return Some(None);
    }
    earlier.iter().rposition(|e| recorded(e).visible_to(list)).map(Some)
}

/// Default-ON switch (`CINDER_OPT_RT_UPDATE_CACHE`) for reusing decoded packed
/// indices (`Kept`) across bottom-level updates and skipping compacted-size
/// writes on updates of already-compacted structures (#6364).
fn rt_update_cache_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| cinder_core::switch::asked("CINDER_OPT_RT_UPDATE_CACHE").unwrap_or(true))
}

/// A bottom level's packed index buffers decoded at its full build, kept for its updates: an
/// update's indices are its build's (D3D12 lets an update change positions, transforms and
/// instances only; Vulkan, which vkd3d builds through, requires the same index values), so an
/// update reads these instead of decoding the same indices again every time.
struct Kept<R = ID3D12Resource> {
    resource: R,
    /// Each decoded geometry: (geometry, card address of its indices, triangles, corner swap).
    at: Vec<(usize, u64, u32, bool)>,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl<R: Send> Send for Kept<R> {}
// SAFETY: as above.
unsafe impl<R: Sync> Sync for Kept<R> {}

impl<R> Kept<R> {
    /// Whether these are the indices `decodes` would make: the same geometries, triangle
    /// counts and corner swaps (the indices themselves are the title's promise for an update).
    fn takes(&self, decodes: &[(usize, (u64, u64), u32, bool, u32)]) -> bool {
        same_decodes(&self.at, decodes)
    }
}

/// [`Kept::takes`] of kept indices `at`.
fn same_decodes(at: &[(usize, u64, u32, bool)], decodes: &[(usize, (u64, u64), u32, bool, u32)]) -> bool {
    at.len() == decodes.len() && at.iter().zip(decodes).all(|(k, d)| k.0 == d.0 && k.2 == d.2 && k.3 == d.3)
}

impl Structure {
    /// The qword of `slot` as the card wrote it; 0 until then (volatile: written behind the
    /// CPU's back).
    fn qword(slot: &(Arc<PostBuild>, u32)) -> u64 {
        // SAFETY: the mapping of a buffer of at least `slot + 1` qwords, alive while `post` is;
        // the card writes it whole.
        unsafe { std::ptr::read_volatile(slot.0.data.cast::<u64>().add(slot.1 as usize)) }
    }

    /// The size a compaction copy recorded now compacts it to, if the card has written it: not
    /// 0 and no more than the structure. The copy reads the structure as its newest update left
    /// it: that update's compacted size once the card has run the update, else its full
    /// build's. The title compacts two fills after the build and updates the structure every
    /// fill in between, so the copy is recorded before the card has run the last update; the
    /// build's size is written whenever the title has read it (its readback is that qword, put
    /// into title memory after the list that wrote it has run, [`size_copied`]). D3D12 keeps an
    /// update's bytes ("the memory requirement for the output acceleration structure is the
    /// same as in the input") and does not say an update keeps the compacted size; the title
    /// takes it to, sizing the copy's destination from the build's. An update's size, written,
    /// that is larger than that range refuses the copy, counted ([`placed`]); one the card
    /// writes after the copy's recording is not seen here, and the card's copy takes that size:
    /// whether updates change it at all is counted ([`Structure::resized`]).
    fn compacted_size(&self) -> Option<u64> {
        let n = [&self.updated, &self.compacted].into_iter().flatten().map(Self::qword).find(|&n| n != 0)?;
        (n <= self.size).then_some(n)
    }

    /// Its newest update's compacted size, written, is not its full build's.
    fn resized(&self) -> bool {
        let written = |slot: &Option<(Arc<PostBuild>, u32)>| slot.as_ref().map(Self::qword).filter(|&n| n != 0);
        matches!((written(&self.updated), written(&self.compacted)), (Some(update), Some(build)) if update != build)
    }
}

/// A layer buffer the host builds of one call write their compacted sizes into
/// (D3D12 post-build information), a qword a structure built with `ALLOW_COMPACTION`: mapped,
/// zero until the card has written it. Held by the structures whose sizes it has (read at a
/// compaction copy) and by the list that writes it.
struct PostBuild {
    resource: ID3D12Resource,
    data: *mut u8,
}

const POST_ZERO_BYTES: u64 = 64 * 1024;

struct QueryStaging<'a> {
    buffer: ID3D12Resource,
    zeros: &'a ID3D12Resource,
}

/// Structures and title slots retain only the mapped results. A separate
/// query UAV, when needed (RDNA 2, VODKA #4910/#4979), lives only through
/// command-list reset while the READBACK buffer stays permanently in COPY_DEST.
struct PostBuildOutput<'a> {
    mapped: Arc<PostBuild>,
    staging: Option<QueryStaging<'a>>,
}

impl PostBuildOutput<'_> {
    /// Query destination and source for GPU copies. READBACK stays in COPY_DEST.
    fn gpu(&self) -> &ID3D12Resource {
        self.staging.as_ref().map_or(&self.mapped.resource, |s| &s.buffer)
    }

    /// Clear on every execution (including replay) before transitioning to UAV.
    fn before(&self, list: &ID3D12GraphicsCommandList, slots: u32) -> D3D12_RESOURCE_BARRIER {
        let Some(staging) = &self.staging else {
            return transition(
                &self.mapped.resource,
                D3D12_RESOURCE_STATE_COMMON,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            );
        };
        let bytes = 8 * u64::from(slots);
        if bytes == 0 {
            return transition(
                &staging.buffer,
                D3D12_RESOURCE_STATE_COMMON,
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            );
        }
        let mut offset = 0;
        while offset < bytes {
            let len = (bytes - offset).min(POST_ZERO_BYTES);
            // SAFETY: staging promotes COMMON -> COPY_DEST on first copy; zeros is permanent.
            unsafe { list.CopyBufferRegion(&staging.buffer, offset, staging.zeros, 0, len) };
            offset += len;
        }
        transition(
            &staging.buffer,
            D3D12_RESOURCE_STATE_COPY_DEST,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        )
    }

    /// Copy the completed staged query prefix into the persistent READBACK buffer
    /// after `gpu()` has transitioned UAV -> COPY_SOURCE.
    fn finish(&self, list: &ID3D12GraphicsCommandList, slots: u32, keep: impl Fn(&ID3D12Resource)) {
        keep(&self.mapped.resource);
        if let Some(staging) = &self.staging {
            keep(&staging.buffer);
            if slots > 0 {
                // SAFETY: both buffers cover 8 * slots bytes and are kept alive through execution.
                unsafe {
                    list.CopyBufferRegion(
                        &self.mapped.resource,
                        0,
                        &staging.buffer,
                        0,
                        8 * u64::from(slots),
                    );
                }
            }
        }
    }
}

/// Frames without a dispatch that traces after which [`held`] may hold the next ones back again.
const HOLD_GAP: u64 = 30;
/// Bottom levels built or rehydrated during such a gap from which it is a world being loaded
/// (and the next tracing frames are held back), not a pause menu, map, phone, or Alt+Tab.
const HOLD_WORLD_BUILDS: u64 = 256;
/// Bottom levels built or rehydrated for the process's life (read by [`held`]).
static WORLD_BUILDS: AtomicU64 = AtomicU64::new(0);

/// AMD's initial RT hold is a fallback for drivers where the per-structure
/// safety drop has been disabled. With the AMD default, unbuilt top levels are
/// filtered individually so already-built lighting structures can keep being
/// used during the warm-up window.
const AMD_DEFAULT_HOLD_FRAMES: u64 = 15;

/// Pure policy from vodka-rdna #271 (GPL-3.0-or-later): rearm RT hold only on the
/// first tracing frame or after a gap of >`HOLD_GAP` frames with >=`HOLD_WORLD_BUILDS`
/// bottom-level builds/rehydrates (a real loading screen, never a menu or Alt+Tab).
fn rearm(now: u64, last: u64, builds: u64) -> bool {
    last == u64::MAX || (now > last.saturating_add(HOLD_GAP) && builds >= HOLD_WORLD_BUILDS)
}

fn hold_frames() -> u64 {
    static FRAMES: OnceLock<u64> = OnceLock::new();
    *FRAMES.get_or_init(|| {
        let raw = std::env::var("CINDER_RT_HOLD_FRAMES")
            .or_else(|_| std::env::var("LARP_RT_HOLD_FRAMES"))
            .ok();
        if let Some(v) = raw.as_deref() {
            return v.trim().parse::<u64>().unwrap_or(0);
        }
        let frames = if crate::host::host_if_initialized().is_some_and(|h| h.is_amd()) {
            AMD_DEFAULT_HOLD_FRAMES
        } else {
            0
        };
        tracing::info!(frames, "host ray tracing: loading-screen hold duration");
        frames
    })
}

fn held() -> bool {
    let frames = hold_frames();
    if frames == 0 {
        return false;
    }
    static START: AtomicU64 = AtomicU64::new(0);
    static LAST: AtomicU64 = AtomicU64::new(u64::MAX);
    static LAST_BUILDS: AtomicU64 = AtomicU64::new(0);
    let now = crate::frame::current();
    let builds = WORLD_BUILDS.load(Ordering::Relaxed);
    let last = LAST.swap(now, Ordering::Relaxed);
    let last_builds = LAST_BUILDS.swap(builds, Ordering::Relaxed);
    if rearm(now, last, builds.wrapping_sub(last_builds)) {
        START.store(now, Ordering::Relaxed);
    }
    now < START.load(Ordering::Relaxed).saturating_add(frames)
}

/// Whether the loading hold must reject the whole ray-tracing dispatch.
///
/// AMD's normal safety policy already rejects only dispatches whose top level
/// is still unbuilt. Rejecting the complete dispatch as well makes the title
/// lose all of its ray-traced lighting during the same window. Keep the broad
/// hold for the explicit `CINDER_RT_DROP_UNBUILT=0` fallback, where the
/// per-structure guard is intentionally disabled.
fn hold_blocks_dispatch(loading_hold: bool, drop_unbuilt: bool) -> bool {
    loading_hold && !drop_unbuilt
}

#[cfg(test)]
#[test]
fn the_hold_rearms_after_a_loading_screen_but_not_after_a_menu() {
    assert!(rearm(100, u64::MAX, 0));
    assert!(!rearm(101, 100, 0));
    assert!(!rearm(130, 100, 5_000));
    assert!(!rearm(2_000, 100, 0));
    assert!(!rearm(2_000, 100, HOLD_WORLD_BUILDS - 1));
    assert!(rearm(2_000, 100, HOLD_WORLD_BUILDS));
}

#[test]
fn amd_default_hold_is_short_but_the_safe_policy_remains_explicit() {
    assert_eq!(AMD_DEFAULT_HOLD_FRAMES, 15);
    assert!(rearm(100, u64::MAX, 0));
    assert!(!rearm(110, 100, HOLD_WORLD_BUILDS));
    assert!(rearm(132, 100, HOLD_WORLD_BUILDS));
}

#[test]
fn per_structure_guard_keeps_built_lighting_live_during_the_hold() {
    assert!(!hold_blocks_dispatch(true, true));
    assert!(hold_blocks_dispatch(true, false));
    assert!(!hold_blocks_dispatch(false, false));
}

// SAFETY: D3D12 objects are free-threaded; `data` is a persistent mapping only read.
unsafe impl Send for PostBuild {}
// SAFETY: as above.
unsafe impl Sync for PostBuild {}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Structure {}

/// The host structures by name, in address order: a card address in a [`Block`] for one the
/// title allocates, a title address of streamed memory for a prebuilt one (the two never meet:
/// [`structure_buffer`]). A range of streamed memory taken back finds the prebuilt structures
/// named in it ([`released`]); a block released, the structures in it ([`freed`]).
static MAP: std::sync::RwLock<Option<BTreeMap<u64, Structure>>> = std::sync::RwLock::new(None);

/// The last answer of each post-build slot of the title's staging buffer (its
/// address): the layer buffer holding the compacted size and where in its mapping. The title
/// numbers the slots from 0 in every build call, so at most its per-call limit of them exist.
static SLOTS: Mutex<BTreeMap<u64, (Arc<PostBuild>, usize)>> = Mutex::new(BTreeMap::new());

/// The title copies `len` bytes from `from` to `to` on `l` (its `CopyBufferRegion`). True if
/// `from` is a post-build slot the host answered ([`give_sizes`]): the title's copy of a
/// compacted size into the entry's readback buffer, which its CPU reads through `Map`
/// (`tex_readback_first_qword_q`). The host's size is stored at `to` when this list has run, in
/// place of the copy (the slot's bytes in title memory are not the answer when the copy is
/// recorded).
pub(crate) fn size_copied(l: &HostList, to: usize, from: usize, len: u64) -> bool {
    if len != 8 {
        return false;
    }
    let Some((post, at)) = SLOTS.lock().unwrap_or_else(|e| e.into_inner()).get(&(from as u64)).cloned() else {
        return false;
    };
    l.defer_write(to as *mut u8, crate::queue::Written::Mapped(at), 8);
    l.hold(Box::new(post));
    C[C_POST_GIVEN].fetch_add(1, Ordering::Relaxed);
    true
}

fn map() -> std::sync::RwLockWriteGuard<'static, Option<BTreeMap<u64, Structure>>> {
    MAP.write().unwrap_or_else(|e| e.into_inner())
}

#[inline]
fn map_read() -> std::sync::RwLockReadGuard<'static, Option<BTreeMap<u64, Structure>>> {
    MAP.read().unwrap_or_else(|e| e.into_inner())
}

/// Changes of what a top level's instance pass reads of the bottom levels in [`MAP`] (their
/// name, card address, buffer and copy), counted under the map's lock: [`live`] makes its
/// table again only after one.
static BOTTOMS: AtomicU64 = AtomicU64::new(1);

/// What the instance pass reads of a bottom level, with the chunks of its span (what a top
/// level built over it holds of its memory); `None` for a top level.
#[allow(clippy::type_complexity)]
fn bottom(s: &Structure) -> Option<(u64, usize, usize, Option<(u64, u32, u32)>)> {
    use windows::core::Interface;
    (!s.top).then(|| {
        (
            s.gpu,
            s.resource.as_raw() as usize,
            s.range.as_ref().map_or(0, |r| Arc::as_ptr(r) as usize),
            s.span.as_ref().map(|p| p.chunks()),
        )
    })
}

/// Maps `s` at `at`, returning any replaced structure so the caller can drop or hold it
/// after releasing [`MAP`]'s lock.
#[must_use]
fn put(m: &mut BTreeMap<u64, Structure>, at: u64, s: Structure, edits: &mut HeapEdits) -> Option<Structure> {
    let new = bottom(&s);
    #[cfg(feature = "diagnostics")]
    with(&ENDED, |e| e.remove(&at));
    let old = m.insert(at, s);
    if new.is_some() && old.as_ref().is_some_and(|s| s.top) {
        edits.invalidate(at);
    }
    if new != old.as_ref().and_then(bottom) {
        BOTTOMS.fetch_add(1, Ordering::Release);
    }
    old
}

/// Takes the structure mapped at `at` out so the caller can drop or hold it outside [`MAP`]'s lock.
#[must_use]
fn gone(m: &mut BTreeMap<u64, Structure>, at: u64, edits: &mut HeapEdits) -> Option<Structure> {
    let old = m.remove(&at);
    if old.as_ref().is_some_and(|s| s.top) {
        edits.invalidate(at);
    } else if old.is_some() {
        BOTTOMS.fetch_add(1, Ordering::Release);
    }
    old
}

/// Appends bottom-level entries and their optional holds. The table and offsets have one
/// item per bottom level; the hold lists and ranges contain only present values.
fn live_parts<'a, I, B, L, S, R>(
    items: I,
    count: usize,
    buffer_key: impl Fn(&B) -> usize,
) -> (Vec<u64>, Vec<u32>, Vec<B>, Vec<L>, Vec<S>, Vec<R>)
where
    I: IntoIterator<
        Item = (
            bool,
            u64,
            u64,
            u32,
            &'a B,
            Option<&'a L>,
            Option<&'a S>,
            Option<&'a R>,
        ),
    >,
    B: Clone + 'a,
    L: Clone + 'a,
    S: Clone + 'a,
    R: Clone + 'a,
{
    let mut table = Vec::with_capacity(count * 2);
    let mut offsets = Vec::with_capacity(count);
    let mut buffers = Vec::new();
    let mut held_buffers = crate::host::FastSet::with_capacity_and_hasher(count, Default::default());
    let mut leases = Vec::with_capacity(count);
    let mut spans = Vec::with_capacity(count);
    let mut ranges = Vec::with_capacity(count);
    for (top, address, gpu, offset, buffer, lease, span, range) in items {
        if top {
            continue;
        }
        table.extend_from_slice(&[address, gpu]);
        offsets.push(offset);
        // Hold a buffer shared by several BLASes (a slab, or the arena's block) once,
        // without AddRef/Release for each BLAS in it.
        if held_buffers.insert(buffer_key(buffer)) {
            buffers.push(buffer.clone());
        }
        if let Some(lease) = lease {
            leases.push(lease.clone());
        }
        if let Some(span) = span {
            spans.push(span.clone());
        }
        if let Some(range) = range {
            ranges.push(range.clone());
        }
    }
    (table, offsets, buffers, leases, spans, ranges)
}

/// The bottom levels alive, as a top level's instance pass reads them: the table of (name,
/// card address) in the order of the names (the two equal for a structure the title
/// allocates; the pass puts a prebuilt one's card address in place of its title address),
/// beside each entry the pool offset of its copy, what a top level built from the table holds
/// ([`Holds`]), and the copies' ranges.
struct Live {
    table: Vec<u64>,
    offsets: Vec<u32>,
    holds: Arc<Holds>,
    ranges: Arc<Vec<Arc<Range>>>,
}
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Live {}
// SAFETY: as above.
unsafe impl Sync for Live {}

/// [`Live`]s made, for the report.
static TABLES: AtomicU64 = AtomicU64::new(0);

/// Traces bound to an earlier version of their top level (its newest on a list not submitted
/// yet), and traces that found no version submitted or of their own list ([`structure`]).
static EARLIER_BOUND: AtomicU64 = AtomicU64::new(0);
static UNSEEN: AtomicU64 = AtomicU64::new(0);

/// The last [`Live`] made and the count of [`BOTTOMS`] it was made at.
static LIVE: Mutex<Option<(u64, Arc<Live>)>> = Mutex::new(None);

/// The bottom levels alive now ([`Live`]): the one made last while no bottom level changed
/// since, else made here (the map is locked for the reading of its entries only).
fn live() -> Arc<Live> {
    let mut kept = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    let (at, table, offsets, buffers, leases, spans, ranges) = {
        let m = map_read();
        let at = BOTTOMS.load(Ordering::Acquire);
        if let Some((made_at, live)) = kept.as_ref()
            && *made_at == at
        {
            return live.clone();
        }
        // Build the persistent arrays directly, in the order of title addresses.
        let count = m.as_ref().map_or(0, |m| m.values().filter(|s| !s.top).count());
        let items = m
            .as_ref()
            .into_iter()
            .flat_map(|m| m.iter())
            .map(|(&address, s)| {
                (
                    s.top,
                    address,
                    s.gpu,
                    s.range.as_ref().map_or(NONE, |r| r.at as u32),
                    &s.resource,
                    s.lease.as_ref(),
                    s.span.as_ref(),
                    s.range.as_ref(),
                )
            });
        let (table, offsets, buffers, leases, spans, ranges) =
            live_parts(items, count, |r| r.as_raw() as usize);
        (at, table, offsets, buffers, leases, spans, ranges)
    };
    let live = Arc::new(Live {
        table,
        offsets,
        ranges: Arc::new(ranges),
        holds: Arc::new(Holds { buffers, leases, spans }),
    });
    TABLES.fetch_add(1, Ordering::Relaxed);
    *kept = Some((at, live.clone()));
    live
}

/// What a top level holds of the bottom levels alive when it was built ([`Live`]): the buffers
/// they lie in, each once (the arena's [`Block`], the [`Slab`]s), the prebuilt ones'
/// ranges ([`Lease`]) and the spans of the others' bytes in a reserved block ([`Span`]), so
/// that no buffer a top level's instances may name is released, no slab range is another
/// structure's, and no chunk of a bottom level's memory is unmapped, while the top level stands
/// or a list that built or used it is not reset (a top-level build may read its bottom levels).
/// (A range of the arena is the title's to hand out again, by its own order.)
struct Holds {
    #[allow(dead_code)]
    buffers: Vec<ID3D12Resource>,
    #[allow(dead_code)]
    leases: Vec<Arc<Lease>>,
    #[allow(dead_code)]
    spans: Vec<Arc<Span>>,
}
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Holds {}
// SAFETY: as above.
unsafe impl Sync for Holds {}

/// What a top level holds, held by a list as one thing.
struct Held(#[allow(dead_code)] Arc<Holds>);
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Held {}

/// `list` keeps what a top level holds until it is reset: the set once, whatever its
/// length.
fn keep_holds(list: &HostList, holds: &Arc<Holds>) {
    if list.first(Arc::as_ptr(holds) as usize) {
        list.hold(Box::new(Held(holds.clone())));
    }
}

/// `list` keeps the span of a structure's bytes (if it has one) until it is reset: once.
fn keep_span(list: &HostList, span: &Option<Arc<Span>>) {
    if let Some(span) = span
        && list.first(Arc::as_ptr(span) as usize)
    {
        list.hold(Box::new(span.clone()));
    }
}

/// The record at `at` ends, as the title gives the memory there back (counted: a structure
/// was there, or none was).
fn end_at(at: u64) {
    let mut edits = HeapEdits::default();
    let gone = map().as_mut().and_then(|m| gone(m, at, &mut edits));
    C[if gone.is_some() { C_FREED } else { C_FREED_OTHER }].fetch_add(1, Ordering::Relaxed);
    ended(at, gone);
}

/// The structure at `at`, taken out of the map, ends: the heap slots that show it stop, and the
/// diagnostics' records of it. Dropped here, with no lock of this module held: its buffer, and
/// its range of a [`Slab`], live on while a top level or a list holds them.
fn ended(at: u64, gone: Option<Structure>) {
    #[cfg(not(feature = "diagnostics"))]
    let _ = at;
    #[cfg(feature = "diagnostics")]
    {
        with(&MADE, |m| m.remove(&at));
        with(&TOPS, |m| m.remove(&at));
    }
    drop(gone);
}

/// The streaming allocator takes back `[at, at + len)` of its arena (`crate::pager`, a block or
/// a small page's slots, beside `crate::pieces::released`): the structures named in it end, as
/// [`freed`] ends one. On the console a prebuilt structure is bytes of its resource's memory
/// and goes with it; the title frees none. A structure the title
/// allocates is named by a card address, which never lies in streamed memory's range
/// ([`structure_buffer`]), so only prebuilt ones are found here (any other is counted).
///
/// Called under the title's pager lock and the allocator's, from a title thread: this module's
/// MAP may nest HEAP_SLOTS to cancel publication. The diagnostics' maps, descriptor
/// remakes and the drops of slabs and pool ranges happen after releasing MAP.
pub(crate) fn released(at: usize, len: usize) {
    let mut edits = HeapEdits::default();
    if made().is_none() || len == 0 {
        return;
    }
    let (from, to) = (at as u64, at as u64 + len as u64);
    let ended_here: Vec<(u64, Structure)> = {
        let mut m = map();
        let Some(m) = m.as_mut() else { return };
        let names: Vec<u64> = m.range(from..to).map(|(&a, _)| a).collect();
        names.into_iter().filter_map(|a| gone(m, a, &mut edits).map(|s| (a, s))).collect()
    };
    for (name, s) in ended_here {
        C[C_ENDED_WITH_MEMORY].fetch_add(1, Ordering::Relaxed);
        if s.lease.is_none() {
            C[C_ENDED_UNLEASED].fetch_add(1, Ordering::Relaxed);
        }
        #[cfg(feature = "diagnostics")]
        with(&ENDED, |e| e.insert(name, ()));
        ended(name, Some(s));
    }
}

/// The host GPU address of the top level a structure view names, for a translated query
/// (`draw.rs`): the host structure mapped at `title`, else our empty one; kept alive with
/// what it holds until `list` is reset. `None` before [`Ready`] is made: the dispatch is
/// dropped. Counted for the program `hash` (as logs name it), whose structure view `view`
/// (its slot: `sites::view_slot` for a program of the table, the `k` a replacement's
/// declaration gives otherwise) this is.
///
/// Beside it, from the same look-up, the address of that top level's instance array
/// ([`SLOT_INSTANCES`]): for the empty top level, or one with no instances, the pool's start
/// (a top level with no instances has no hit, so it is not read).
pub(crate) fn structure(list: &HostList, title: Option<u64>, hash: &str, view: u32) -> Option<(u64, u64)> {
    // Keep the usual readiness / unbuilt guards, holds and companion UAVs.
    // DXR "Additional SRV type": explicitly binding a TLAS GPUVA of zero
    // forces a miss for TraceRayInline (root SRV and heap SRV alike).
    let (gpu, array) = bound_structure(list, title, hash, view)?;
    Some((tlas_location(gpu, crate::shader_replace::null_root_tlas(hash)), array))
}

fn tlas_location(gpu: u64, force_miss: bool) -> u64 {
    if force_miss { 0 } else { gpu }
}

#[test]
fn rt_parts_bind_explicit_null_only_for_disabled_queries() {
    assert_eq!(tlas_location(0x1234_5600, false), 0x1234_5600);
    assert_eq!(tlas_location(0x1234_5600, true), 0);
}

fn bound_structure(list: &HostList, title: Option<u64>, hash: &str, view: u32) -> Option<(u64, u64)> {
    #[cfg(feature = "diagnostics")]
    if let (Some(t), Some(k)) = (title, u64::from_str_radix(hash, 16).ok().and_then(cinder_shader::emit::sites::program)) {
        with(&BOUND_TOPS, |m| m.insert((k, view), t));
    }
    #[cfg(not(feature = "diagnostics"))]
    let _ = view;
    let loading_hold = held();
    let safe_unbuilt_drop = drop_unbuilt();
    if loading_hold && safe_unbuilt_drop {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            tracing::info!(
                "host ray tracing: loading hold uses per-structure unbuilt filtering; already-built structures remain active"
            );
        });
    }
    if hold_blocks_dispatch(loading_hold, safe_unbuilt_drop) {
        count(hash, P_DROPPED);
        return None;
    }
    let ready = made();
    let Some(ready) = ready else {
        count(hash, P_DROPPED);
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            tracing::warn!(
                "host ray tracing: a program translated with ray queries is dispatched before the host side is ready \
                 (no builder call yet, the builder not hooked, or the tier refused): its dispatches are dropped until it is"
            );
        });
        return None;
    };
    list.note_rt_read();
    let pool = ready.copies.gpu;
    let map = map_read();
    let mapped = title.and_then(|title| map.as_ref()?.get(&title)).filter(|s| s.top);
    // The version of it this list may see: its own, or one submitted (vodka #3295 / vodka-rdna 55445547).
    let version = mapped.and_then(|s| visible_version(list.id(), &s.recorded, &s.earlier, |e| &e.recorded));
    // What the current version holds stays held either way: an in-place rebuild shares its
    // address, and its list, submitted after this one was recorded, may still run first.
    let keep_current = |s: &Structure| {
        list.keep(&s.resource);
        keep_span(list, &s.span);
        keep_span(list, &s.prev_span);
        if let Some(holds) = &s.holds {
            keep_holds(list, holds);
        }
        if let Some(prev) = &s.prev_holds {
            keep_holds(list, prev);
        }
        if let Some(r) = &s.ranges {
            list.hold(Box::new(r.clone()));
        }
    };
    if let (Some(s), Some(Some(i))) = (mapped, version) {
        keep_current(s);
        let e = &s.earlier[i];
        list.keep(&e.resource);
        keep_span(list, &e.span);
        if let Some(holds) = &e.holds {
            keep_holds(list, holds);
        }
        if let Some(r) = &e.ranges {
            list.hold(Box::new(r.clone()));
        }
        let array = match &e.range {
            Some(r) => {
                list.hold(Box::new(r.clone()));
                pool + r.at
            }
            None => pool,
        };
        EARLIER_BOUND.fetch_add(1, Ordering::Relaxed);
        count(hash, P_BOUND_HOST);
        return Some((e.gpu, array));
    }
    if let (Some(s), Some(None)) = (mapped, version) {
        keep_current(s);
        let array = match &s.range {
            Some(r) => {
                list.hold(Box::new(r.clone()));
                pool + r.at
            }
            None => pool,
        };
        count(hash, P_BOUND_HOST);
        return Some((s.gpu, array));
    }
    // Every version mapped is on lists not submitted yet: treat as not built yet.
    let unseen = mapped.is_some();
    drop(map);
    if unseen {
        UNSEEN.fetch_add(1, Ordering::Relaxed);
    }
    // A top level in the title's structure memory whose first build has not been submitted
    // yet: drop the dispatch on AMD (default on for AMD, `CINDER_RT_DROP_UNBUILT=0` restores
    // binding the empty TLAS) so far-structure gathers like `3592426e3e9142d8`
    // (`Primary_GatherVBuffer_WithFar`) do not hang on the empty TLAS (0x887A0006).
    if safe_unbuilt_drop
        && let Some(t) = title.filter(|&t| t != 0 && in_structure_memory(t))
    {
        count(hash, P_DROPPED);
        dropped_unbuilt(hash, t, "a top level in the title's structure memory not built yet");
        return None;
    }
    list.keep(&ready.empty);
    count(hash, P_BOUND_EMPTY);
    Some((ready.empty_gpu, pool))
}

/// Whether `at` lies in a block of the title's structure memory ([`Block`], named by its card
/// address): a top level the title allocated, built or not.
fn in_structure_memory(at: u64) -> bool {
    let b = blocks();
    b.by_gpu.range(..=at).next_back().is_some_and(|(&gpu, block)| at < gpu + block.width)
}

/// Pure policy for [`drop_unbuilt`]: explicit switch wins, else default ON on AMD.
fn drop_unbuilt_for(asked: Option<bool>, amd: bool) -> bool {
    asked.unwrap_or(amd)
}

/// Whether a dispatch over an unbuilt top level in structure memory is dropped
/// (`CINDER_RT_DROP_UNBUILT`; default ON on AMD GPUs, OFF elsewhere).
fn drop_unbuilt() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    if let Some(&on) = ON.get() {
        return on;
    }
    let asked = cinder_core::switch::asked("CINDER_RT_DROP_UNBUILT");
    let Some(host) = crate::host::host_if_initialized() else {
        return drop_unbuilt_for(asked, false);
    };
    *ON.get_or_init(|| {
        let amd = host.is_amd();
        let on = drop_unbuilt_for(asked, amd);
        tracing::info!(
            on,
            amd,
            "host ray tracing: drop dispatches over unbuilt structure-memory top levels \
             (CINDER_RT_DROP_UNBUILT; default on for AMD)"
        );
        on
    })
}

/// A dispatch of the program `hash` dropped by [`drop_unbuilt`]'s rule: said once per program.
fn dropped_unbuilt(hash: &str, title: u64, why: &str) {
    thread_local! {
        static SEEN_LOCAL: std::cell::RefCell<crate::host::FastSet<String>> = Default::default();
    }
    if SEEN_LOCAL.with(|s| s.borrow().contains(hash)) {
        return;
    }
    SEEN_LOCAL.with(|s| {
        s.borrow_mut().insert(hash.to_owned());
    });
    static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if !said.iter().any(|h| h == hash) {
        said.push(hash.to_owned());
        tracing::warn!(
            hash,
            title = format_args!("{title:#x}"),
            why,
            "host ray tracing: a dispatch over structures nothing has built is dropped (CINDER_RT_DROP_UNBUILT=0 runs it)"
        );
    }
}

// ---- the prebuilt structures' buffers ----

/// The size of a [`Slab`]. Structures are ranges of it on 256 bytes, so a structure costs its
/// own bytes and not the 64 KiB a buffer of its own is placed on; one slab is one piece of a heap of
/// `crate::heaps` (made and released without the kernel's allocation). Not measured: the sizes
/// of the prebuilt structures alive (the report gives their bytes against the slabs').
const SLAB: u64 = 4 << 20;

/// A structure over this many bytes has a slab of its own, of its size: one over half a slab
/// would leave the rest of it to smaller ones only (as `crate::pieces` gives a piece over half
/// a large buffer a buffer of its own).
const SLAB_OWN: u64 = SLAB / 2;

/// A buffer of the layer's in the structures' state that prebuilt structures lie in, several to
/// it, each in a range on 256 bytes (D3D12's alignment of a structure's address) ([`Lease`]).
struct Slab {
    resource: ID3D12Resource,
    gpu: u64,
    len: u64,
    free: Runs,
    /// Bytes leased.
    used: u64,
}

/// The slabs by the order they were made in, which is the order a range is looked for in: the
/// oldest fill first, and the newest are the first to empty and go.
struct Slabs {
    by_id: BTreeMap<u64, Slab>,
    next: u64,
    /// Leases alive and their bytes, for the report.
    #[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
    leases: u64,
    #[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
    leased: u64,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Slabs {}

static SLABS: Mutex<Slabs> = Mutex::new(Slabs { by_id: BTreeMap::new(), next: 0, leases: 0, leased: 0 });

fn slabs() -> std::sync::MutexGuard<'static, Slabs> {
    SLABS.lock().unwrap_or_else(|e| e.into_inner())
}

/// A structure's range of a [`Slab`]: its bytes are free again when its last holder drops it.
/// The holders are the structure and every top level built while the structure was alive
/// ([`Holds`]), with the lists that built or bound such a top level until their reset. So a
/// range is another structure's only once no top level that could name the first stands or is
/// in a list not yet run: when the title takes a resource's memory back relative to the last
/// top level that named its structure was not read in the title, so the layer does not rest on
/// it (the positions' copies are held the same way, [`Range`]).
///
/// A slab whose last range is given back leaves [`SLABS`] and its buffer is let go once the
/// submissions in flight have run (`crate::host::retire`).
struct Lease {
    slab: u64,
    at: u64,
    len: u64,
    resource: ID3D12Resource,
    /// The range's card address.
    gpu: u64,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Lease {}

impl Lease {
    /// A range for a structure of `size` bytes: in the first slab with room, else in a new one;
    /// over [`SLAB_OWN`] bytes, a slab of its own. `None` when no buffer could be made (counted).
    fn take(size: u64) -> Option<Lease> {
        let len = size.max(1).next_multiple_of(256);
        let mut s = slabs();
        let found = if len > SLAB_OWN {
            None
        } else {
            s.by_id.iter_mut().find_map(|(&id, b)| b.free.take(len).map(|at| (id, at)))
        };
        let (id, at) = match found {
            Some(f) => f,
            None => {
                let whole = if len > SLAB_OWN { len } else { SLAB };
                let (resource, _) = structure_buffer(whole, "ray tracing prebuilt structures", false)?;
                crate::host::name(&resource, || "host ray tracing: prebuilt structures".into());
                // SAFETY: a live buffer.
                let gpu = unsafe { resource.GetGPUVirtualAddress() };
                let mut free = Runs::new(whole);
                let at = free.take(len)?;
                let id = s.next;
                s.next += 1;
                s.by_id.insert(id, Slab { resource, gpu, len: whole, free, used: 0 });
                C[C_SLABS_MADE].fetch_add(1, Ordering::Relaxed);
                (id, at)
            }
        };
        let b = s.by_id.get_mut(&id)?;
        b.used += len;
        let (resource, gpu) = (b.resource.clone(), b.gpu + at);
        s.leases += 1;
        s.leased += len;
        Some(Lease { slab: id, at, len, resource, gpu })
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let emptied = {
            let mut s = slabs();
            s.leases -= 1;
            s.leased -= self.len;
            match s.by_id.get_mut(&self.slab) {
                Some(b) => {
                    b.free.give(self.at, self.len);
                    b.used -= self.len;
                    if b.used == 0 { s.by_id.remove(&self.slab) } else { None }
                }
                None => None,
            }
        };
        if let Some(b) = emptied {
            C[C_SLABS_RELEASED].fetch_add(1, Ordering::Relaxed);
            crate::host::retire_as(crate::host::Retiring::RtPrebuilt, b.len, b.resource);
        }
    }
}

/// The slabs now: (leases, their bytes, slabs, their bytes, slabs of one structure each).
#[cfg(feature = "diagnostics")]
fn slab_counts() -> (u64, u64, usize, u64, usize) {
    let s = slabs();
    let own = s.by_id.values().filter(|b| b.len != SLAB).count();
    (s.leases, s.leased, s.by_id.len(), s.by_id.values().map(|b| b.len).sum(), own)
}

// ---- the title's structure memory ----
//
// Lock order: the title's arena lock (taken inside its size and owns entries, `crate::bvh`)
// is never taken while a lock of this module is held; [`BLOCKS`] is taken alone, or before
// [`MAP`]'s ([`range_at`] lets it go first; [`freed`] takes them one after the other); the
// slabs' lock ([`SLABS`]) is held while a structure buffer is made, which takes no other lock
// of this module. A structure dropped under [`MAP`]'s lock gives its range back ([`SLABS`], the
// positions' pool): those are taken after [`MAP`]'s there and never before it. The reserved
// buffers' lock (`crate::sparse`) comes after every lock of this module: a span is taken or
// dropped under any of them or none (a record, a range, what a top level holds or a heap slot
// shows dropped under its lock; [`placed`] takes one with [`BLOCKS`] let go), and that module
// takes none of this one's.

/// A block of structure memory the title asked for (`xmem_alloc_wc_256_or_break`): a host
/// buffer in the structures' state, named by its card address ([`BLOCKS`]). It is a reserved
/// buffer ([`Sparse`], chunks of [`BLOCK_CHUNK`]) mapped where structures lie ([`placed`]):
/// the title sizes the arena's block for all it may hold and a top level's for its capacity,
/// not its instance count, and a structure in it is named by its address there. Where a
/// reserved buffer cannot be made the block is made whole.
struct Block {
    resource: ID3D12Resource,
    /// The reserved buffer it is; `None` for a block made whole.
    sparse: Option<Arc<Sparse>>,
    /// The size the title asked for.
    len: u64,
    /// The buffer's bytes (the size on D3D12's or a heap piece's step, or on a reserved
    /// buffer's chunk).
    width: u64,
    /// The title's arena lies over it (seen when a build or copy was given a range of it).
    #[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
    arena: bool,
}

/// The blocks alive by card address, and the addresses of blocks the title's own function made
/// where no buffer could be made (title memory: no structure is built there, and their free is
/// the title's).
struct Blocks {
    by_gpu: BTreeMap<u64, Block>,
    title: BTreeSet<u64>,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Blocks {}

static BLOCKS: Mutex<Blocks> = Mutex::new(Blocks { by_gpu: BTreeMap::new(), title: BTreeSet::new() });

fn blocks() -> std::sync::MutexGuard<'static, Blocks> {
    BLOCKS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Buffers made one after another that met streamed memory's range, at most, before the
/// making is given up (a block or slab then has no buffer).
const ASIDE_MOST: usize = 16;

/// A device-local buffer of `size` bytes in the structures' state (`what` it is for, as
/// [`buffer`] logs it) whose card range does not meet the address range of streamed memory
/// (`crate::pager::meets_window`): one that does is kept aside until another is made, then
/// released (never named by anything, it goes at once), so that the next is not the same
/// range again. A structure in such a buffer is named by its card address, a prebuilt one by
/// its address in streamed memory: so no name is both, and the title's window test on a top
/// level's view address (`xmem_bvh_tlas_srv_init_q`, which rebases an address inside window
/// A) is never true. With `reserved`, a reserved buffer ([`Sparse`], chunks of
/// [`BLOCK_CHUNK`]; its card range is its whole size, and one set aside costs no memory) where
/// one can be made, else a whole one. `None` when no buffer could be made, or every one tried
/// met the range.
fn structure_buffer(size: u64, what: &'static str, reserved: bool) -> Option<(ID3D12Resource, Option<Arc<Sparse>>)> {
    const STATE: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE;
    let mut aside = Vec::new();
    loop {
        let sparse = if reserved { Sparse::new(size, BLOCK_CHUNK, STATE, Class::Structures) } else { None };
        let made = match sparse {
            Some(s) => {
                crate::host::note_buffer(what, s.resource(), size);
                (s.resource().clone(), Some(s))
            }
            None => {
                if reserved {
                    crate::sparse::whole(Class::Structures);
                }
                (buffer(size, STATE, what)?, None)
            }
        };
        // SAFETY: a live buffer.
        let (gpu, width) = unsafe { (made.0.GetGPUVirtualAddress(), made.0.GetDesc().Width) };
        if !crate::pager::meets_window(gpu, width) {
            return Some(made);
        }
        C[C_ASIDE].fetch_add(1, Ordering::Relaxed);
        if aside.len() >= ASIDE_MOST {
            tracing::warn!(
                tries = ASIDE_MOST + 1,
                size,
                "host ray tracing: every structure buffer made met streamed memory's address range; none is made"
            );
            return None;
        }
        aside.push(made);
    }
}

/// In place of `xmem_alloc_wc_256_or_break(size)`: a host buffer of `size` bytes in the
/// structures' state ([`structure_buffer`]), and its card address, the name the title uses for
/// the block from now on. The title's own function (`title`) makes it without host ray tracing
/// ([`ready`]), and where no buffer could be made: rather than a null the title breaks on,
/// title memory, in which every build is then refused as in no block of ours (counted, said
/// once), and whose free is the title's.
pub(crate) fn block(size: u64, title: impl FnOnce(u64) -> u64) -> u64 {
    if ready().is_none() {
        return title(size);
    }
    let Some((resource, sparse)) = structure_buffer(size, "ray tracing structure memory", true) else {
        C[C_BLOCKS_TITLE].fetch_add(1, Ordering::Relaxed);
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(
                size,
                "host ray tracing: no buffer for a block of the title's structure memory; the title's function makes it \
                 in title memory, and no structure is built in it"
            );
        });
        let at = title(size);
        if at != 0 {
            blocks().title.insert(at);
        }
        return at;
    };
    crate::host::name(&resource, || format!("host ray tracing: structure memory, {size} bytes"));
    // SAFETY: a live buffer.
    let (gpu, width) = unsafe { (resource.GetGPUVirtualAddress(), resource.GetDesc().Width) };
    blocks().by_gpu.insert(gpu, Block { resource, sparse, len: size, width, arena: false });
    C[C_BLOCKS_MADE].fetch_add(1, Ordering::Relaxed);
    tracing::trace!(at = format_args!("{gpu:#x}"), size, "host ray tracing: a block of the title's structure memory made");
    gpu
}

/// In place of `xmem_free_bvh(at)`: what the title gives back. True: the title's own function
/// runs after (it gives the address to the arena or the write-combined heap).
///
/// - A range the title's arena handed out (its owns entry, then its size entry not 0): the
///   record there ends, and the arena has the range back by the title's own free.
/// - A block of ours: the records in it end and its buffer is released once the submissions in
///   flight have run (`crate::host::retire`; a list or top level holding it keeps it until
///   then). The arena's block has the address of the first range the arena can hand out: the
///   arena's size entry tells them apart, 0 for its base when nothing is handed out there,
///   which is so whenever the title frees the block (at a re-creation after everything was
///   evicted, while the old arena is current; at the device's end, with the arena gone).
/// - A block the title's function made (no buffer): the title's.
/// - Anything else (no caller was found to pass one: a prebuilt entry's +0x20 is freed only
///   when the write-combined heap owns it, `xmem_bvh_deferred_free_list_flush_q`): counted,
///   its record (if any) ends, and the title's function does what it does with it.
///
/// Without host ray tracing nothing here was made, and the title's function runs.
pub(crate) fn freed(at: u64) -> bool {
    let mut edits = HeapEdits::default();
    if at == 0 || made().is_none() {
        return true;
    }
    // The title's arena first: its entries take a lock of the title's.
    if crate::bvh::in_arena(at) && crate::bvh::handed_out(at) != 0 {
        end_at(at);
        arrays_end(at, 1);
        return true;
    }
    let (block, title) = {
        let mut b = blocks();
        match b.by_gpu.remove(&at) {
            Some(block) => (Some(block), false),
            None => (None, b.title.remove(&at)),
        }
    };
    if let Some(block) = block {
        let ended_here: Vec<(u64, Structure)> = {
            let mut m = map();
            m.as_mut().map_or_else(Vec::new, |m| {
                let names: Vec<u64> = m.range(at..at + block.len).map(|(&a, _)| a).collect();
                names.into_iter().filter_map(|a| gone(m, a, &mut edits).map(|s| (a, s))).collect()
            })
        };
        for (name, s) in ended_here {
            ended(name, Some(s));
        }
        arrays_end(at, block.len);
        C[C_BLOCKS_RELEASED].fetch_add(1, Ordering::Relaxed);
        // (a reserved block's memory goes once no span of it is left either)
        crate::host::retire_as(crate::host::Retiring::RtStructure, block.width, (block.resource, block.sparse));
        return false;
    }
    if !title {
        C[C_FREED_NEITHER].fetch_add(1, Ordering::Relaxed);
        static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        if SAID.fetch_add(1, Ordering::Relaxed) < 8 {
            tracing::warn!(
                at = format_args!("{at:#x}"),
                "host ray tracing: the title frees structure memory at an address that is neither a range its arena \
                 handed out nor a block; the title's function frees it (the first 8 are said)"
            );
        }
        end_at(at);
        arrays_end(at, 1);
    }
    true
}

struct BlockRange {
    resource: ID3D12Resource,
    range: u64,
    sparse: Option<(Arc<Sparse>, u64)>,
}

impl BlockRange {
    /// Acquire backing at the original sparse block and offset without calling the title's arena.
    fn sparse_span(&self, bytes: u64) -> Option<Arc<Span>> {
        let (sparse, offset) = self.sparse.as_ref()?;
        sparse.span(*offset, bytes).map(Arc::new)
    }
}

/// The block a structure the title allocated at `dest` lies in, and the size of the range the
/// title gave it: the arena's size entry for an address in the arena's block (0 for one it did
/// not hand out), the block's size for a block's own address, else 0; with the block's
/// reserved buffer and `dest`'s offset in it. `None`: in no block of ours. Calls the arena's
/// entries, which take a lock of the title's: with no lock of the layer held.
fn range_at(dest: u64) -> Option<BlockRange> {
    let in_arena = crate::bvh::in_arena(dest);
    let handed = if in_arena { crate::bvh::handed_out(dest) } else { 0 };
    let mut b = blocks();
    let (&base, block) = b.by_gpu.range_mut(..=dest).next_back()?;
    if dest >= base + block.len {
        return None;
    }
    let range = if in_arena {
        block.arena = true;
        handed
    } else if dest == base {
        block.len
    } else {
        0
    };
    Some(BlockRange { resource: block.resource.clone(), range, sparse: block.sparse.clone().map(|s| (s, dest - base)) })
}

/// Where a build or copy of the title's at `dest` goes: its block's buffer, when the host's
/// size `need` fits the range the title gave it ([`range_at`]), with the span of its `need`
/// bytes in a reserved block: taken here, so that they are mapped before the list that writes
/// them runs (a chunk is mapped before the first build into it: mapping a tile into an
/// acceleration structure invalidates its contents). Else refused and counted. The caller ends
/// the record at `dest` in submission order. Refused too where no heap memory can
/// be had for the span (counted by `crate::sparse`). `what`: the kind of call, for the line.
/// With the block and the span, the range itself: a build is checked against it again where it
/// is recorded ([`build_room`]), with no lock of the title's taken there.
fn placed(
    dest: u64,
    need: u64,
    what: &'static str,
) -> Option<(BlockRange, Option<Arc<Span>>)> {
    let refuse = |why: Option<usize>| {
        if let Some(why) = why {
            C[why].fetch_add(1, Ordering::Relaxed);
        }
        None
    };
    match range_at(dest) {
        None | Some(BlockRange { range: 0, .. }) => refuse(Some(C_UNPLACED)),
        Some(block) if need > block.range => {
            let range = block.range;
            static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            if SAID.fetch_add(1, Ordering::Relaxed) < 8 {
                tracing::warn!(
                    at = format_args!("{dest:#x}"),
                    host = need,
                    range,
                    what,
                    "host ray tracing: a structure's host size is larger than the range the title gave it; refused \
                     (the first 8 are said)"
                );
            }
            refuse(Some(C_LARGER))
        }
        Some(block) if block.sparse.is_none() => Some((block, None)),
        Some(block) => match block.sparse_span(need) {
            Some(span) => Some((block, Some(span))),
            None => refuse(None),
        },
    }
}

/// Streamed memory's range `[base, base + len)` was reserved (`crate::pager::open`): a
/// structure buffer made before it, whose card range meets it, is counted and said (none is
/// expected: the title makes its structure memory after its pager's).
pub(crate) fn window_opened(base: u64, len: u64) {
    let meets = |gpu: u64, width: u64| gpu < base + len && base < gpu + width;
    let blocks = blocks().by_gpu.iter().filter(|(g, b)| meets(**g, b.width)).count();
    let slabs = slabs().by_id.values().filter(|b| meets(b.gpu, b.len)).count();
    let n = (blocks + slabs) as u64;
    if n > 0 {
        MET_AT_OPEN.fetch_add(n, Ordering::Relaxed);
        tracing::warn!(
            n,
            "host ray tracing: structure buffers made before streamed memory's range was reserved meet it"
        );
    }
}

/// The blocks alive: (the arena's: blocks, bytes; the others': blocks, bytes).
#[cfg(feature = "diagnostics")]
fn block_counts() -> (u64, u64, u64, u64) {
    let b = blocks();
    let (arena, other): (Vec<&Block>, Vec<&Block>) = b.by_gpu.values().partition(|b| b.arena);
    let bytes = |v: &[&Block]| v.iter().map(|b| b.width).sum::<u64>();
    (arena.len() as u64, bytes(&arena), other.len() as u64, bytes(&other))
}

// ---- heap slots ----
//
// Title view-heap slots that hold a structure view show, at the same host index, the host top
// level at that view's address: for programs that pick their structure from the heap by an
// index they read from memory. A top level's name is its card address and never changes, so
// a slot shows our empty top level until the first build there has run ([`Remake`], once per
// top level), and that address from then on; a build afterwards is in place and changes only
// what the slot keeps ([`shown_built`]). (Before the first build the address holds no
// structure D3D12 may trace; the title's window test leaves the view's address as it is.)

/// A top level, as a heap slot shows it and keeps it: its buffer, the span of its bytes in a
/// reserved block, and the bottom levels it holds.
#[derive(Clone)]
struct Shown<R = ID3D12Resource, S = Arc<Span>, H = Arc<Holds>> {
    resource: R,
    gpu: u64,
    span: Option<S>,
    holds: Option<H>,
}

/// The slots, by the title slot's handle: the title address of the top level its view names,
/// and what it shows (`None`: a null view, made before [`Ready`]).
struct Slots<R = ID3D12Resource, S = Arc<Span>, H = Arc<Holds>> {
    by_handle: HashMap<u64, Binding<Shown<R, S, H>>>,
    revision: u64,
    /// By title address, the newest top level whose build has finished: what a slot shows.
    built: HashMap<u64, Shown<R, S, H>>,
    pending: PendingTops,
}

impl<R, S, H> Default for Slots<R, S, H> {
    fn default() -> Self {
        Self {
            by_handle: HashMap::new(),
            revision: 0,
            built: HashMap::new(),
            pending: PendingTops::default(),
        }
    }
}

// Begin/cancel under MAP -> HEAP_SLOTS. A callback takes only HEAP_SLOTS.
// Keep a lower bound per live address: a later recording must not starve a
// completed first build, but an older callback must never undo a newer one.
#[derive(Default)]
struct PendingTops {
    next: u64,
    floor: HashMap<u64, u64>,
}

impl PendingTops {
    fn begin(&mut self, dest: u64) -> u64 {
        self.next += 1;
        self.floor.entry(dest).or_insert(self.next);
        self.next
    }

    fn accept(&mut self, dest: u64, token: u64) -> bool {
        let Some(floor) = self.floor.get_mut(&dest) else { return false };
        if token < *floor {
            return false;
        }
        *floor = token + 1;
        true
    }

    fn invalidate<T>(&mut self, dest: u64, built: &mut HashMap<u64, T>) -> Option<T> {
        self.floor.remove(&dest);
        built.remove(&dest)
    }
}

struct Binding<T> {
    title: u64,
    revision: u64,
    shown: Option<T>,
}

// The descriptor lookup runs without HEAP_SLOTS. Even the same handle and title
// can be a different binding by the time cleanup reacquires the lock.
fn remove_binding<T>(bindings: &mut HashMap<u64, Binding<T>>, handle: u64, revision: u64) -> Option<T> {
    if bindings.get(&handle)?.revision != revision {
        return None;
    }
    bindings.remove(&handle)?.shown
}

impl<R, S: Clone, H: Clone> Slots<R, S, H> {
    #[must_use]
    fn bind(&mut self, handle: u64, title: u64, shown: Option<Shown<R, S, H>>) -> Option<Shown<R, S, H>> {
        self.revision += 1;
        let binding = Binding { title, revision: self.revision, shown };
        self.by_handle.insert(handle, binding).and_then(|b| b.shown)
    }

    /// Replaces the held bottom-level lifetimes (`holds`/`span`) for an in-place top-level
    /// rebuild at `(dest, gpu)`, returning all replaced guards so the caller retires them
    /// after releasing [`HEAP_SLOTS`].
    fn swap_in_place_fields(
        &mut self,
        dest: u64,
        gpu: u64,
        holds: &Option<H>,
        span: &Option<S>,
    ) -> (Vec<H>, Vec<S>) {
        let mut retired_holds = Vec::new();
        let mut retired_spans = Vec::new();
        let views = self.built.get_mut(&dest).into_iter().chain(
            self.by_handle.values_mut().filter(|b| b.title == dest).filter_map(|b| b.shown.as_mut()),
        );
        for now in views.filter(|n| n.gpu == gpu) {
            if let Some(old) = std::mem::replace(&mut now.holds, holds.clone()) {
                retired_holds.push(old);
            }
            if let Some(old) = std::mem::replace(&mut now.span, span.clone()) {
                retired_spans.push(old);
            }
        }
        (retired_holds, retired_spans)
    }

    /// Applies a deferred in-place swap once its building submission has completed on the GPU,
    /// guarded by [`PendingTops::accept`] so stale or invalidated callbacks cannot regress
    /// lifetimes. Returns the replaced guards to retire outside [`HEAP_SLOTS`].
    fn apply_deferred_swap(
        &mut self,
        dest: u64,
        token: u64,
        gpu: u64,
        holds: &Option<H>,
        span: &Option<S>,
    ) -> (Vec<H>, Vec<S>) {
        if self.built.get(&dest).is_some_and(|b| b.gpu == gpu) && self.pending.accept(dest, token) {
            self.swap_in_place_fields(dest, gpu, holds, span)
        } else {
            (Vec::new(), Vec::new())
        }
    }
}

#[derive(Default)]
struct HeapEdits(Vec<(u64, Shown)>);

impl HeapEdits {
    fn invalidate(&mut self, dest: u64) {
        if let Some(s) = heap_slots().as_mut()
            && let Some(old) = s.pending.invalidate(dest, &mut s.built)
        {
            self.0.push((dest, old));
        }
    }
}

impl Drop for HeapEdits {
    fn drop(&mut self) {
        // retire() can run Drop immediately. Never remake a descriptor while MAP is held.
        for (dest, old) in self.0.drain(..) {
            crate::host::retire(Remake { dest, publish: None });
            crate::host::retire_as(crate::host::Retiring::RtStructure, 0, old);
        }
    }
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Slots {}

static HEAP_SLOTS: Mutex<Option<Slots>> = Mutex::new(None);

fn heap_slots() -> std::sync::MutexGuard<'static, Option<Slots>> {
    HEAP_SLOTS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Counts: remakes retired (at a build's submission), remakes run (when it finished), slots made
/// while the host side was not ready, dispatches of programs that read heap structures, those
/// dispatched while no slot showed a structure.
const H_RETIRED: usize = 0;
const H_RUN: usize = 1;
const H_UNREADY: usize = 2;
const H_DISPATCHES: usize = 3;
const H_NONE_SHOWN: usize = 4;
static H: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

/// Makes the host slot at `at` for the title slot `handle`, which holds a structure view of the
/// top level at `title`: a structure view of the newest top level built there, else of our empty
/// one. What the slot keeps; `None` before [`Ready`] is made (the slot is made null, and made
/// again at the first bind of a program that reads it).
pub(crate) fn show(handle: u64, title: u64, at: D3D12_CPU_DESCRIPTOR_HANDLE) -> Option<ID3D12Resource> {
    let mut retired_old = None;
    let resource = {
        let mut s = heap_slots();
        let s = s.get_or_insert_with(Slots::default);
        let shown = s.built.get(&title).cloned().or_else(|| {
            made().map(|r| Shown {
                resource: r.empty.clone(),
                gpu: r.empty_gpu,
                span: None,
                holds: None,
            })
        });
        if let Some(shown) = shown {
            let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: DXGI_FORMAT_UNKNOWN,
                ViewDimension: D3D12_SRV_DIMENSION_RAYTRACING_ACCELERATION_STRUCTURE,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    RaytracingAccelerationStructure: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_SRV {
                        Location: tlas_location(shown.gpu, crate::shader_replace::null_heap_tlas()),
                    },
                },
            };
            if let Some(host) = host() {
                // SAFETY: a slot of our heap; a structure view names no resource.
                unsafe { host.device.CreateShaderResourceView(None::<&ID3D12Resource>, Some(&desc), at) };
                crate::shows::wrote(at, None, "as a structure's view");
                let resource = shown.resource.clone();
                // What it showed before goes once the submissions running now have finished.
                retired_old = s.bind(handle, title, Some(shown));
                Some(resource)
            } else {
                None
            }
        } else {
            H[H_UNREADY].fetch_add(1, Ordering::Relaxed);
            retired_old = s.bind(handle, title, None);
            None
        }
    };
    if let Some(old) = retired_old {
        crate::host::retire_as(crate::host::Retiring::RtStructure, 0, old);
    }
    resource
}

// Called under MAP before a later refusal or rebuild can overtake this publication.
fn pending_top(dest: u64, s: &Structure) -> (u64, u64, Shown, u64) {
    let token = heap_slots().get_or_insert_with(Slots::default).pending.begin(dest);
    let shown = Shown { resource: s.resource.clone(), gpu: s.gpu, span: s.span.clone(), holds: s.holds.clone() };
    (dest, token, shown, s.build_gen)
}

/// The top level at `dest` was built on `l`: if the slots of `dest` do not show it yet (its
/// first build), they show it once `l`'s submission has finished ([`Remake`]); else they keep
/// what it held before until `l`'s submission has finished ([`SwapShown`]), then swap to the
/// new bottom-level holds and retire the old ones. Deferring the in-place swap avoids dropping
/// or retiring the previous TLAS's BLAS buffers/heaps while lists recorded before `l` executes
/// still trace the old TLAS (vodka-rdna 9cd83d07).
fn shown_built(l: &HostList, (dest, token, shown, build_gen): (u64, u64, Shown, u64)) {
    let in_place = heap_slots()
        .as_ref()
        .is_some_and(|s| s.built.get(&dest).is_some_and(|b| b.gpu == shown.gpu));
    if in_place {
        let gpu = shown.gpu;
        let span = shown.span;
        let holds = shown.holds;
        l.defer_host(move || {
            crate::host::retire(SwapShown {
                dest,
                token,
                gpu,
                span: span.clone(),
                holds: holds.clone(),
                build_gen,
            });
        });
        return;
    }
    l.defer_host(move || {
        H[H_RETIRED].fetch_add(1, Ordering::Relaxed);
        crate::host::retire(Remake { dest, publish: Some((token, shown.clone(), build_gen)) });
    });
}

/// Clears `prev_holds`/`prev_span` from `MAP[dest]` when its `build_gen` still matches,
/// returning them to be retired outside [`MAP`]'s lock.
fn take_prev_lifetimes(dest: u64, build_gen: u64) -> Option<(Option<Arc<Holds>>, Option<Arc<Span>>)> {
    map().as_mut().and_then(|m| {
        let entry = m.get_mut(&dest)?;
        (entry.build_gen == build_gen)
            .then(|| (entry.prev_holds.take(), entry.prev_span.take()))
    })
}

/// Dropped when the submission that rebuilt an in-place top level has finished on the GPU:
/// swaps `HEAP_SLOTS` to the new BLAS holds/span, retires the previous ones behind any
/// still-in-flight submissions, and releases `prev_holds`/`prev_span` on `MAP[dest]`.
struct SwapShown {
    dest: u64,
    token: u64,
    gpu: u64,
    span: Option<Arc<Span>>,
    holds: Option<Arc<Holds>>,
    build_gen: u64,
}

impl Drop for SwapShown {
    fn drop(&mut self) {
        let (retired_holds, retired_spans) = {
            let mut slots = heap_slots();
            match slots.as_mut() {
                Some(s) => s.apply_deferred_swap(self.dest, self.token, self.gpu, &self.holds, &self.span),
                None => (Vec::new(), Vec::new()),
            }
        };
        let prev = take_prev_lifetimes(self.dest, self.build_gen);
        for old in retired_holds {
            crate::host::retire_as(crate::host::Retiring::RtStructure, 0, old);
        }
        for old in retired_spans {
            crate::host::retire_as(crate::host::Retiring::RtStructure, 0, old);
        }
        if let Some((old_h, old_s)) = prev
            && (old_h.is_some() || old_s.is_some())
        {
            crate::host::retire_as(crate::host::Retiring::RtStructure, 0, (old_h, old_s));
        }
    }
}

// A removal re-resolves the descriptor against the latest built map. It must never
// erase a newer publication, even when the retiring submission ran out of order.
struct Remake {
    dest: u64,
    publish: Option<(u64, Shown, u64)>,
}

impl Drop for Remake {
    fn drop(&mut self) {
        let mut retired_shown = None;
        let mut retired_holds = Vec::new();
        let mut retired_spans = Vec::new();
        let mut clear_gen = None;
        let handles: Option<Vec<(u64, u64)>> = {
            let mut slots = heap_slots();
            let Some(s) = slots.as_mut() else { return };
            if let Some((token, shown, build_gen)) = self.publish.take() {
                if !s.pending.accept(self.dest, token) {
                    return;
                }
                H[H_RUN].fetch_add(1, Ordering::Relaxed);
                clear_gen = Some(build_gen);
                if s.built.get(&self.dest).is_some_and(|b| b.gpu == shown.gpu) {
                    (retired_holds, retired_spans) =
                        s.swap_in_place_fields(self.dest, shown.gpu, &shown.holds, &shown.span);
                    None
                } else {
                    retired_shown = s.built.insert(self.dest, shown);
                    Some(
                        s.by_handle
                            .iter()
                            .filter(|(_, b)| b.title == self.dest)
                            .map(|(&h, b)| (h, b.revision))
                            .collect(),
                    )
                }
            } else if s.built.contains_key(&self.dest) {
                return;
            } else {
                Some(
                    s.by_handle
                        .iter()
                        .filter(|(_, b)| b.title == self.dest)
                        .map(|(&h, b)| (h, b.revision))
                        .collect(),
                )
            }
        };
        let prev = clear_gen.and_then(|build_gen| take_prev_lifetimes(self.dest, build_gen));
        if let Some(old) = retired_shown {
            crate::host::retire_as(crate::host::Retiring::RtStructure, 0, old);
        }
        for old in retired_holds {
            crate::host::retire_as(crate::host::Retiring::RtStructure, 0, old);
        }
        for old in retired_spans {
            crate::host::retire_as(crate::host::Retiring::RtStructure, 0, old);
        }
        if let Some((old_h, old_s)) = prev
            && (old_h.is_some() || old_s.is_some())
        {
            crate::host::retire_as(crate::host::Retiring::RtStructure, 0, (old_h, old_s));
        }
        let Some(handles) = handles else { return };
        // Only a slot that still holds a view of this top level: one the title wrote with
        // another view since leaves the registry.
        let (now, stale): (Vec<_>, Vec<_>) =
            handles.into_iter().partition(|&(h, _)| crate::descriptor::structure_view_at(h) == Some(self.dest));
        if !stale.is_empty() {
            let mut retired_stale = Vec::new();
            {
                let mut s = heap_slots();
                if let Some(s) = s.as_mut() {
                    for (h, revision) in stale {
                        if let Some(old) = remove_binding(&mut s.by_handle, h, revision) {
                            retired_stale.push(old);
                        }
                    }
                }
            }
            for old in retired_stale {
                crate::host::retire_as(crate::host::Retiring::RtStructure, 0, old);
            }
        }
        for (handle, _) in now {
            crate::descriptor::remake(handle, crate::descriptor::host::By::Write);
        }
    }
}

/// At a bind of a program that picks structures from the view heap (`shader_replace`, a
/// `.views` file's `heap` line) on `list`: the slots made before the host side was ready are
/// made, and the list keeps what every slot shows and the structure at its title address now
/// (an in-place rebuild changes what a top level holds). False before [`Ready`] is made: the
/// dispatch is dropped (counted for `hash`).
pub(crate) fn heap_structures(list: &HostList, hash: &str) -> bool {
    if made().is_none() {
        count(hash, P_DROPPED);
        return false;
    }
    list.note_rt_read();
    H[H_DISPATCHES].fetch_add(1, Ordering::Relaxed);
    // A slot the title wrote with another view since is let go of here.
    let entries: Vec<(u64, u64, u64)> = heap_slots()
        .as_ref()
        .map(|s| s.by_handle.iter().map(|(&h, b)| (h, b.title, b.revision)).collect())
        .unwrap_or_default();
    let stale: Vec<_> = entries
        .into_iter()
        .filter(|&(h, t, _)| crate::descriptor::structure_view_at(h) != Some(t))
        .map(|(h, _, revision)| (h, revision))
        .collect();
    let unmade: Vec<u64> = {
        let mut s = heap_slots();
        let s = s.get_or_insert_with(Slots::default);
        for (h, revision) in stale {
            if let Some(old) = remove_binding(&mut s.by_handle, h, revision) {
                crate::host::retire_as(crate::host::Retiring::RtStructure, 0, old);
            }
        }
        s.by_handle.iter().filter(|(_, b)| b.shown.is_none()).map(|(&h, _)| h).collect()
    };
    for handle in unmade {
        crate::descriptor::remake(handle, crate::descriptor::host::By::Write);
    }
    let mut titles: Vec<u64> = Vec::new();
    let mut shown = 0usize;
    if let Some(s) = heap_slots().as_ref() {
        for Binding { title, shown: now, .. } in s.by_handle.values() {
            if let Some(now) = now {
                shown += 1;
                list.keep(&now.resource);
                keep_span(list, &now.span);
                if let Some(holds) = &now.holds {
                    keep_holds(list, holds);
                }
            }
            if !titles.contains(title) {
                titles.push(*title);
            }
        }
    }
    if let Some(m) = map_read().as_ref() {
        for title in &titles {
            if let Some(s) = m.get(title).filter(|s| s.top) {
                list.keep(&s.resource);
                keep_span(list, &s.span);
                keep_span(list, &s.prev_span);
                if let Some(holds) = &s.holds {
                    keep_holds(list, holds);
                }
                if let Some(prev) = &s.prev_holds {
                    keep_holds(list, prev);
                }
            }
        }
    }
    if shown == 0 {
        H[H_NONE_SHOWN].fetch_add(1, Ordering::Relaxed);
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            tracing::warn!(
                hash,
                "host ray tracing: a program that picks structures from the view heap is dispatched while no heap slot \
                 shows a structure: a slot its records name holds no structure view of the layer's"
            );
        });
    }
    true
}

/// The slots showing a host top level and the empty one, and the [`H`] counts.
#[cfg(feature = "diagnostics")]
fn heap_counts() -> [u64; 7] {
    let (mut host, mut empty) = (0u64, 0u64);
    let empty_gpu = made().map(|r| r.empty_gpu);
    if let Some(s) = heap_slots().as_ref() {
        for binding in s.by_handle.values() {
            match &binding.shown {
                Some(n) if Some(n.gpu) == empty_gpu => empty += 1,
                Some(_) => host += 1,
                None => {}
            }
        }
    }
    let h = |i: usize| H[i].load(Ordering::Relaxed);
    [host, empty, h(H_RETIRED), h(H_RUN), h(H_UNREADY), h(H_DISPATCHES), h(H_NONE_SHOWN)]
}

/// The pool's address ([`SLOT_POOL`]); `None` before [`Ready`] is made.
pub(crate) fn pool() -> Option<u64> {
    Some(made()?.copies.gpu)
}

/// The host address of the sites' counters (`cinder_shader::emit::sites::SLOT_RT_COUNTS`).
pub(crate) fn counters() -> Option<u64> {
    made().map(|r| r.counts_gpu)
}

/// A listed program bound with its walks (its translation without queries).
pub(crate) fn walks_bound(hash: &str) {
    count(hash, P_WALKS_BOUND);
    thread_local! {
        static SEEN_LOCAL: std::cell::RefCell<crate::host::FastSet<String>> = Default::default();
    }
    if SEEN_LOCAL.with(|s| s.borrow().contains(hash)) {
        return;
    }
    SEEN_LOCAL.with(|s| {
        s.borrow_mut().insert(hash.to_owned());
    });
    static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if !said.iter().any(|h| h == hash) {
        said.push(hash.to_owned());
        tracing::warn!(hash, "host ray tracing: a program with query sites runs with its walks (its translation says why)");
    }
}

/// A program that reads title memory by address and traces no host structure is bound for a
/// dispatch: one of the title's programs with a node test that is neither in the site table
/// nor replaced, whose walks read title memory where nothing
/// builds a structure. The first of each program is said once; diagnostics builds count the
/// dispatches by program for the report.
/// Return false when the dispatch should be dropped.
pub(crate) fn should_run_walks_unbuilt(hash: &str) -> bool {
    let run = !drop_unbuilt();
    if !run {
        dropped_unbuilt(hash, 0, "its walks of the console's structures, which nothing builds");
    } else {
        thread_local! {
            static SEEN_LOCAL: std::cell::RefCell<crate::host::FastSet<String>> = Default::default();
        }
        if !SEEN_LOCAL.with(|s| s.borrow().contains(hash)) {
            SEEN_LOCAL.with(|s| {
                s.borrow_mut().insert(hash.to_owned());
            });
            static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
            let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
            if !said.iter().any(|h| h == hash) {
                said.push(hash.to_owned());
                tracing::warn!(
                    hash,
                    "host ray tracing: a program runs with its walks of the console's structures, which nothing builds"
                );
            }
        }
    }
    #[cfg(feature = "diagnostics")]
    {
        let mut u = UNBUILT.lock().unwrap_or_else(|e| e.into_inner());
        match u.iter_mut().find(|e| e.0 == hash) {
            Some(e) => e.1 += 1,
            None => u.push((hash.to_owned(), 1)),
        }
    }
    run
}

/// [`should_run_walks_unbuilt`]'s dispatches since the last report: program, count.
#[cfg(feature = "diagnostics")]
static UNBUILT: Mutex<Vec<(String, u64)>> = Mutex::new(Vec::new());

// ---- the hooks ----

/// Reads a `T` of title memory.
fn read<T: Copy + Default>(at: u64) -> Option<T> {
    if at == 0 {
        return None;
    }
    let mut v = T::default();
    // SAFETY: `v` is plain data of that many bytes.
    let bytes = unsafe { std::slice::from_raw_parts_mut((&raw mut v).cast::<u8>(), size_of::<T>()) };
    crate::host::read_into(at as *const u8, bytes).then_some(v)
}

/// One structure of a call, as the host builds it.
#[derive(Default)]
struct Job {
    dest: u64,
    /// An ordered removal only. No inputs or resources are prepared for this entry.
    refused: bool,
    top: bool,
    flags: u32,
    count: u32,
    /// Bottom level: the geometry descriptions (host addresses).
    geometries: Vec<D3D12_RAYTRACING_GEOMETRY_DESC>,
    /// Bottom level: packed index buffers to decode (geometry, source, triangles, corner swap, ib bytes).
    decodes: Vec<(usize, (u64, u64), u32, bool, u32)>,
    /// Snapshot of an update source's packed indices. Install only after revalidating the source.
    cached: Option<Arc<Kept>>,
    /// The indices this job actually records and publishes for later updates.
    kept: Option<Arc<Kept>>,
    /// Bottom level: quantised positions (vertex format 16) to decode (geometry, source of the
    /// header and vertices, vertices, stride).
    positions: Vec<(usize, (u64, u64), u32, u32)>,
    /// Bottom level: each geometry's 3x4 transform (geometry, title address, its 48 bytes as
    /// read at the call), put in the list's upload memory where the build reads it
    /// ([`place_transforms`]). The title writes a transform only where it makes the record
    /// that holds it (`rt_MakeBvhRecord_Prebuild`, `rt_make_blob_bvh_record`,
    /// `rt_bvh_record_copy`), before it hands the record to the call, in memory of the
    /// coherent heap no object holds; nothing on the GPU but the builder reads it.
    transforms: Vec<(usize, u64, [u32; 12])>,
    /// Top level: the title's instance array (host address, its bias from 16 bytes).
    instances: Option<(u64, u32)>,
    /// Top level: its instance array's range ([`instance_array`]).
    array: Option<Arc<Range>>,
    // Capacity hint only. Rehydration must still allocate its own lease.
    instance_grant: u64,
    /// The host's sizes of the structure, built in full ([`size_job`]).
    info: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO,
    /// Signature of the prebuild inputs, including transforms awaiting upload.
    geom_sig: u64,
    /// A build's: the [`BlockRange`] its destination lies in ([`placed`]). `None` for a
    /// rehydrate's (a prebuilt structure, in a [`Slab`]).
    block: Option<BlockRange>,
    /// A build's in a reserved block: the span of its destination's bytes ([`placed`]).
    span: Option<Arc<Span>>,
    /// Bytes reserved for this job, including when a later job in the batch updates it.
    placed_bytes: u64,
    /// A build's: its range of the title's scratch buffer, the host address and the bytes
    /// ([`title_scratch`]). `None` for a rehydrate's: the title gives a rehydrate no scratch,
    /// and the layer's own is used.
    scratch: Option<(u64, u64)>,
    /// Where the title asks for the structure's compacted size (its post-build
    /// descriptions' destinations).
    posts: Vec<u64>,
    /// Top level: the title's instance descriptions as read at the call, for the report.
    #[cfg(feature = "diagnostics")]
    described: Vec<[u32; 16]>,
    /// Bottom level: where each geometry's triangles are in title memory, for the report.
    #[cfg(feature = "diagnostics")]
    sources: Vec<Source>,
}

impl Job {
    fn refusal(dest: u64) -> Self {
        Self { dest, refused: true, ..Default::default() }
    }

    fn index_len(&self) -> u64 {
        if self.decodes.is_empty() {
            return 0;
        }
        // Even an all-empty indexed build needs a live, aligned index buffer.
        self.decodes.iter().map(|d| decoded_indices(d.2)).sum::<u64>().max(256)
    }

    /// An earlier build at this destination supersedes the map snapshot for this reservation.
    fn reservation(&self, earlier: &[Job], mapped: impl FnOnce() -> Option<BuildSource>) -> BuildPlan {
        let current = if self.flags & 0x20 == 0 || !self.positions.is_empty() {
            None
        } else if let Some(prior) = earlier.iter().rev().find(|j| j.dest == self.dest) {
            (!prior.refused).then_some(BuildSource {
                layout: (
                    prior.top,
                    built_updatable(prior.flags, !prior.positions.is_empty()),
                    prior.flags & !0x20,
                    prior.geom_sig,
                ),
                bytes: prior.placed_bytes,
                gpu: self.dest,
            })
        } else {
            mapped()
        };
        self.plan(current, self.dest)
    }

    fn plan(&self, current: Option<BuildSource>, gpu: u64) -> BuildPlan {
        // Never PERFORM_UPDATE a BLAS built from sanitized quantised positions: its active
        // triangle set is decided dynamically on the GPU (larpcity-neo 46b4dc1e).
        let flags = if self.positions.is_empty() { self.flags } else { self.flags & !0x20 };
        plan_build(current, self.top, flags, self.geom_sig, gpu, self.info.ResultDataMaxSizeInBytes)
    }
}

fn clear_destination(dest: u64) {
    let mut edits = HeapEdits::default();
    let old = map().as_mut().and_then(|m| gone(m, dest, &mut edits));
    drop(old);
}

/// Clears `dest` from [`MAP`] and keeps any replaced [`Structure`] alive until `l` finishes
/// on the GPU (dropping COM objects outside [`MAP`]'s write lock).
fn clear_destination_on(l: &HostList, dest: u64) {
    let mut edits = HeapEdits::default();
    let old = map().as_mut().and_then(|m| gone(m, dest, &mut edits));
    if let Some(old) = old {
        l.hold(Box::new(old));
    }
}

/// A later refusal must not evict an earlier update's source or a bottom level
/// an earlier instance table may still name.
fn refuse_build(jobs: &mut Vec<Job>, dest: u64, clear: impl FnOnce(u64)) {
    if jobs.iter().any(|j| j.dest == dest || j.instances.is_some()) {
        jobs.push(Job::refusal(dest));
    } else {
        clear(dest);
    }
}

/// The structures the updates of one build call stand on, by the place of the
/// build in the call, read from [`MAP`] under one lock for the whole call. Only
/// what the call's space is reserved by: [`record_jobs`] looks each up again
/// where it records the build.
#[derive(Default)]
struct UpdateSources(Vec<Option<(u64, BuildSource)>>);

impl UpdateSources {
    /// `builds`: each build's destination and whether it is an update. `lock`
    /// is not called for a call with no update.
    fn read<M>(
        builds: impl Iterator<Item = (u64, bool)> + Clone,
        lock: impl FnOnce() -> M,
        find: impl Fn(&M, u64) -> Option<BuildSource>,
    ) -> Self {
        if !builds.clone().any(|(_, update)| update) {
            return Self::default();
        }
        let mut entries = Vec::with_capacity(builds.clone().count());
        {
            let map = lock();
            for (dest, update) in builds {
                entries.push(update.then(|| find(&map, dest)).flatten().map(|s| (dest, s)));
            }
        }
        Self(entries)
    }

    fn of(&self, build: usize) -> Option<BuildSource> {
        self.0.get(build).copied().flatten().map(|(_, s)| s)
    }

    /// `clear` takes the structure at `dest` out of the map: the call's later
    /// updates of it have none to stand on either.
    fn clear(&mut self, dest: u64, clear: impl FnOnce(u64)) {
        clear(dest);
        self.0.iter_mut().filter(|s| s.is_some_and(|(at, _)| at == dest)).for_each(|s| *s = None);
    }
}

/// Keep the original indices for tables, copies and post-build slots.
fn recording_jobs(jobs: &mut [Job], mut clear: impl FnMut(u64)) -> impl Iterator<Item = (usize, &mut Job)> {
    jobs.iter_mut().enumerate().filter_map(move |(k, job)| {
        if job.refused {
            clear(job.dest);
            None
        } else {
            Some((k, job))
        }
    })
}

/// In place of the DLL's `BuildRaytracingAccelerationStructureBatched2X(list, count, descs)`:
/// the title's asks for compacted sizes (the descriptions' post-build information) are
/// answered from the host structures.
///
/// Each structure is built at its destination, in the block of the title's structure memory
/// it lies in, when its host size fits the range the title gave it ([`placed`], decided here,
/// where no lock of the layer is held: the arena's entries take a lock of the title's), with
/// the scratch the title gave it ([`title_scratch`]).
pub(crate) fn built(list: usize, count: u32, descs: *const u8) {
    let Some(ready) = ready() else { return };
    C[C_CALL_BUILDS].fetch_add(1, Ordering::Relaxed);
    let count = u64::from(count.min(4096));
    // Every description's scratch address (+0x28): each build's range ends where the next of
    // the call begins.
    let mut scratches: Vec<u64> = (0..count).map(|i| read::<u64>(descs as u64 + i * 80 + 0x28).unwrap_or(0)).collect();
    let entries: Vec<_> = (0..count).filter_map(|i| {
        let d = descs as u64 + i * 80;
        let dest = read::<u64>(d).filter(|&a| a != 0)?;
        Some((scratches[i as usize], dest, header(d + 8), post_asks(d)))
    }).collect();
    let mut sources = UpdateSources::read(
        entries.iter().map(|(_, dest, hdr, _)| (*dest, hdr.as_ref().is_ok_and(|h| h.flags & 0x20 != 0))),
        map_read,
        |m, dest| m.as_ref().and_then(|m| m.get(&dest)).map(BuildSource::from),
    );
    let mut jobs: Vec<Job> = Vec::new();
    // The entries own their original addresses. Skipped entries also
    // delimit ranges, but never change the order of builds.
    let scratches = ScratchStarts::new(&mut scratches);
    for (k, (scratch_at, dest, hdr, posts)) in entries.into_iter().enumerate() {
        if let Some(mut job) = job_with_header(dest, hdr) {
            job.posts = posts;
            if !size_job(ready, &mut job) {
                refuse_build(&mut jobs, dest, |d| sources.clear(d, clear_destination));
                continue;
            }
            // An update writes where its source stands and needs the source's bytes (D3D12: "the
            // memory requirement for the output acceleration structure is the same as in the
            // input"), not a full build's: the title updates a compacted structure in the range
            // it allocated at the compacted size. An update with no structure to update is made
            // a full build ([`record_jobs`]) and needs a full build's.
            let plan = job.reservation(&jobs, || sources.of(k));
            let need = plan.bytes;
            let what = match (plan.updating(), job.flags & 0x20 != 0) {
                (true, _) => "an update",
                (_, true) => "an incompatible update, a full build",
                _ => "a build",
            };
            let Some((block, span)) = placed(dest, need, what) else {
                refuse_build(&mut jobs, dest, |d| sources.clear(d, clear_destination));
                continue;
            };
            let Some(scratch) = title_scratch(scratch_at, &scratches) else {
                refuse_build(&mut jobs, dest, |d| sources.clear(d, clear_destination));
                continue;
            };
            job.instance_grant = block.range;
            job.block = Some(block);
            job.span = span;
            job.placed_bytes = need;
            job.scratch = Some(scratch);
            jobs.push(job);
        } else {
            refuse_build(&mut jobs, dest, |d| sources.clear(d, clear_destination));
        }
    }
    record(list, jobs, false);
}

enum ScratchStarts<'a> {
    Sorted(&'a [u64]),
    Original(&'a [u64]),
}

impl<'a> ScratchStarts<'a> {
    fn new(starts: &'a mut [u64]) -> Self {
        if starts.len() > 16 {
            starts.sort_unstable();
            Self::Sorted(starts)
        } else {
            Self::Original(starts)
        }
    }

    fn range(&self, at: u64, left: u64) -> u64 {
        let next = match self {
            Self::Sorted(all) => all.get(all.partition_point(|&s| s <= at)),
            Self::Original(all) => all.iter().filter(|&&s| s > at).min(),
        };
        next.map_or(left, |&end| (end - at).min(left))
    }
}

#[test]
fn scratch_index_matches_linear_scan_with_duplicate_and_skipped_addresses() {
    for n in [0, 1, 16, 17, 4096] {
        let original: Vec<u64> = (0..n).map(|i| ((n - i) * 7 % 29) * 256).collect();
        let mut sorted = original.clone();
        let index = ScratchStarts::new(&mut sorted);
        for at in (0..32).map(|i| i * 256).chain([u64::MAX]) {
            for left in [0, 100, 8000] {
                assert_eq!(index.range(at, left), ScratchStarts::Original(&original).range(at, left));
            }
        }
    }
}

/// The scratch the title gave the build: its address `at` in the
/// title's scratch buffer (`rt_BuildBvhBatch_dup` hands each build of a batch the next range
/// of it, on 256 bytes, of the size its prebuild returned, the host's), as the host address
/// of the buffer's copy, and the bytes to the next build's range in the same call (`all`, the
/// call's scratch addresses) or to the buffer's end. The title's buffer is memory the card
/// owns (`gbuf_new_rw_transient`: the alias pool or the write-combined heap), whose copy is a
/// buffer in the card's memory with unordered access that nothing copies in or out
/// (`crate::shadow`, `owned_copy`), kept by the list it is used on; between batches that
/// reuse the buffer the title puts an unordered access barrier, as on the console. Refused,
/// counted, when the description names no scratch, the address
/// is in no memory the card owns, or its host address is not on 256 bytes.
fn title_scratch(at: u64, all: &ScratchStarts<'_>) -> Option<(u64, u64)> {
    let refuse = |why: usize| {
        C[why].fetch_add(1, Ordering::Relaxed);
        None
    };
    if at == 0 {
        return refuse(C_SCRATCH_NONE);
    }
    let Some(copy) = crate::shadow::find(at, 1).filter(|c| c.owned()) else {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(
                at = format_args!("{at:#x}"),
                "host ray tracing: a build's scratch is not in memory the card owns; refused"
            );
        });
        return refuse(C_SCRATCH_NOT_OWNED);
    };
    let left = copy.left(at);
    let range = all.range(at, left);
    let gpu = copy.gpu(at);
    // D3D12 wants a build's scratch on 256 bytes; the title's are (its cursor steps by 256 from
    // its buffer's start), so the host's are when the copy begins where the title's buffer does.
    if !gpu.is_multiple_of(256) {
        return refuse(C_SCRATCH_UNALIGNED);
    }
    COPIES.with(|c| c.borrow_mut().push((copy, at, range)));
    Some((gpu, range))
}

/// The compacted-size asks of the 80-byte build description at `d`: its post-build
/// descriptions (count at +0x30, pointer at +0x38; each D3D12's 16 bytes, the destination
/// then the info type). Asks of another type are counted and not answered (the first of each
/// type said once).
fn post_asks(d: u64) -> Vec<u64> {
    let (Some(n), Some(at)) = (read::<u32>(d + 0x30), read::<u64>(d + 0x38)) else { return Vec::new() };
    let mut asks = Vec::new();
    for p in 0..u64::from(n.min(16)) {
        let (Some(dest), Some(kind)) = (read::<u64>(at + p * 16), read::<u32>(at + p * 16 + 8)) else { continue };
        if dest == 0 {
            continue;
        }
        if kind == D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_COMPACTED_SIZE.0 as u32 {
            C[C_POST_ASKED].fetch_add(1, Ordering::Relaxed);
            asks.push(dest);
            continue;
        }
        C[C_POST_OTHER_TYPE].fetch_add(1, Ordering::Relaxed);
        static SAID: Mutex<Vec<u32>> = Mutex::new(Vec::new());
        let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        if !said.contains(&kind) {
            said.push(kind);
            tracing::warn!(
                kind,
                dest = format_args!("{dest:#x}"),
                "host ray tracing: the title asks for post-build information of a type other \
                 than the compacted size; not answered"
            );
        }
    }
    asks
}

/// In place of the DLL's `RehydrateRaytracingAccelerationStructureBatched2X(list, count, descs,
/// cpu)`: full builds from the descriptions' inputs. Diagnostics builds also count the opaque
/// bits of the dehydrated leaves against the geometries' flags ([`leaf_flags`]).
pub(crate) fn rehydrated(list: usize, count: u32, descs: *const u8, cpu: *const u64) {
    let Some(ready) = ready() else { return };
    C[C_CALL_REHYDRATES].fetch_add(1, Ordering::Relaxed);
    #[cfg(not(feature = "diagnostics"))]
    let _ = cpu;
    let mut jobs = Vec::new();
    // (the description's index, its address, its destination)
    let dests: Vec<(u64, u64, u64)> = (0..u64::from(count.min(4096)))
        .filter_map(|i| {
            let d = descs as u64 + i * 48;
            read::<u64>(d).filter(|&a| a != 0).map(|dest| (i, d, dest))
        })
        .collect();
    // A rehydrate where a structure stands: the title rehydrates a blob again while its
    // resource is loaded (or names one where its memory was not seen taken back).
    let over = map_read().as_ref().map_or(0, |m| dests.iter().filter(|e| m.contains_key(&e.2)).count());
    C[C_REHYDRATE_OVER].fetch_add(over as u64, Ordering::Relaxed);
    for (i, d, dest) in dests {
        #[cfg(not(feature = "diagnostics"))]
        let _ = i;
        if let Some(mut job) = job(dest, d + 8) {
            job.flags &= !0x20;
            if job.top {
                job.instance_grant = range_at(dest).map_or(0, |b| b.range);
            } else if compact_prebuilt_enabled() && (job.flags & ALLOW_UPDATE) == 0 {
                job.flags |= ALLOW_COMPACTION;
            }
            if !size_job(ready, &mut job) {
                refuse_build(&mut jobs, dest, clear_destination);
                continue;
            }
            #[cfg(feature = "diagnostics")]
            leaf_flags(&job, d, cpu as u64, i);
            jobs.push(job);
        } else {
            refuse_build(&mut jobs, dest, clear_destination);
        }
    }
    record(list, jobs, true);
}

/// A clone or compaction onto its own source must leave the live entry
/// alone. Even asking for placement can evict it before the GPU copy.
fn needs_structure_copy(dest: u64, source: u64) -> bool {
    dest != source
}

/// In place of the DLL's `CopyRaytracingAccelerationStructure(list, dest, source, mode)`: a
/// copy in the compacting mode (D3D12's, 1) of a source built with `ALLOW_COMPACTION` whose
/// compacted size the card has written compacts the host structure to that size; any other
/// copy is a clone, counted by why. The copy is made at its destination, in its block, when
/// its size fits the range the title gave it ([`placed`]).
pub(crate) fn copied(list: usize, dest: u64, source: u64, mode: u32) {
    let mut edits = HeapEdits::default();
    let Some(ready) = ready() else { return };
    const COMPACT: u32 = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_COMPACT.0 as u32;
    C[C_CALL_COPIES].fetch_add(1, Ordering::Relaxed);
    if !needs_structure_copy(dest, source) {
        return;
    }
    if mode != COMPACT && mode != D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_CLONE.0 as u32 {
        C[C_COPY_OTHER_MODE].fetch_add(1, Ordering::Relaxed);
        static SAID: Mutex<Vec<u32>> = Mutex::new(Vec::new());
        let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        if !said.contains(&mode) {
            said.push(mode);
            tracing::warn!(
                mode,
                "host ray tracing: a structure copy of a mode other than clone and compact; made as a clone"
            );
        }
    }
    // The compacted size when this copy compacts, read once (the card writes it), and the
    // bytes the copy needs: the map is not held over the title's arena entries ([`placed`]).
    let sized = map_read().as_ref().and_then(|m| m.get(&source)).map(|from| {
        let compact = (mode == COMPACT)
            .then(|| {
                if !from.compactable {
                    C[C_COMPACT_UNFLAGGED].fetch_add(1, Ordering::Relaxed);
                    return None;
                }
                let n = from.compacted_size();
                if n.is_none() {
                    C[C_COMPACT_UNREAD].fetch_add(1, Ordering::Relaxed);
                }
                n
            })
            .flatten();
        (compact, compact.unwrap_or(from.size), from.build_gen, from.gpu)
    });
    let Some((compact, size, source_gen, source_gpu)) = sized else {
        C[C_COPY_WITHOUT].fetch_add(1, Ordering::Relaxed);
        let old = map().as_mut().and_then(|m| gone(m, dest, &mut edits));
        drop(old);
        return;
    };
    // At the destination, in its block, when it fits the range the title gave it.
    let Some((placement, span)) = placed(dest, size, if compact.is_some() { "a compaction copy" } else { "a copy" }) else {
        clear_destination(dest);
        return;
    };
    let block = placement.resource;
    let done = crate::list::with_recording(list as crate::object::This, |l, state| {
        let mut m_guard = map();
        let m = m_guard.get_or_insert_with(BTreeMap::new);
        // Placement ran unlocked. A different generation (or a completed
        // prebuilt compaction) invalidates both the copy mode and byte count.
        let Some(from) = m.get(&source).filter(|s| s.build_gen == source_gen && s.gpu == source_gpu) else {
            C[C_COPY_WITHOUT].fetch_add(1, Ordering::Relaxed);
            let old = gone(m, dest, &mut edits);
            drop(m_guard);
            if let Some(old) = old {
                l.hold(Box::new(old));
            }
            return;
        };
        let (from_gpu, top, holds) = (from.gpu, from.top, from.holds.clone());
        let (build_flags, geom_sig) = (from.build_flags, from.geom_sig);
        // A compacted structure takes updates as its source did (D3D12 keeps in it what an
        // update needs while ALLOW_UPDATE is set, and an update's output needs its input's
        // bytes: the title updates it in place, in the range of the compacted size) and is not
        // compacted again; a clone keeps the source's flags and compacted size.
        let (updatable, compactable, compacted, updated) = match compact {
            Some(_) => (from.updatable, false, None, None),
            None => (from.updatable, from.compactable, from.compacted.clone(), from.updated.clone()),
        };
        if let Some(n) = compact {
            C[C_COMPACTED].fetch_add(1, Ordering::Relaxed);
            C[C_COMPACTED_FROM].fetch_add(from.size, Ordering::Relaxed);
            C[C_COMPACTED_TO].fetch_add(n, Ordering::Relaxed);
        }
        let (from_resource, from_span) = (from.resource.clone(), from.span.clone());
        let from_indices = from.indices.clone();
        let (from_range, ranges) = (from.range.clone(), from.ranges.clone());
        let Ok(l4) = l.list.cast::<ID3D12GraphicsCommandList4>() else {
            let old = gone(m, dest, &mut edits);
            drop(m_guard);
            if let Some(old) = old {
                l.hold(Box::new(old));
            }
            return;
        };
        let (resource, gpu) = (block, dest);
        // The copy's positions: the destination's own range again where it holds them, else a
        // new one.
        let fits = |s: &Structure| s.range.as_ref().zip(from_range.as_ref()).is_some_and(|(d, f)| d.len >= f.len);
        let range = from_range.as_ref().and_then(|f| {
            let own = m.get(&dest).filter(|s| s.top == top && fits(s)).and_then(|s| s.range.clone());
            own.or_else(|| allocate(f.len, f.triangles, f.array))
        });
        if top && from_range.is_some() && range.is_none() {
            // No room for the instance array: no host structure.
            let old = gone(m, dest, &mut edits);
            drop(m_guard);
            if let Some(old) = old {
                l.hold(Box::new(old));
            }
            return;
        }
        let how = if compact.is_some() {
            D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_COMPACT
        } else {
            D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_CLONE
        };
        let copy_positions = from_range.is_some() && range.is_some();
        let (pre_targets, pre_len) = pre_copy_uav_targets(
            &from_resource,
            &resource,
            copy_positions.then_some(&ready.copies._pool),
        );
        let pre_barriers = pre_targets.map(uav_barrier_for);
        l.note_rt_write();
        l.noted_barrier();
        // SAFETY: an open list; both structures (and the process-lifetime positions pool)
        // live while the list holds them.
        unsafe {
            l4.ResourceBarrier(&pre_barriers[..pre_len]);
            l4.CopyRaytracingAccelerationStructure(gpu, from_gpu, how);
        }
        if let (Some(f), Some(r)) = (&from_range, &range) {
            let copies = &ready.copies;
            copies.copy.bind(l);
            let quads = (f.len / 16) as u32;
            let groups = quads.div_ceil(64).clamp(1, MOST_GROUPS);
            // SAFETY: an open list; the pool lives as long as the process, both ranges while
            // the list holds them.
            unsafe {
                let constants = [f.at as u32, r.at as u32, quads, groups * 64];
                l.list.SetComputeRoot32BitConstants(0, 4, constants.as_ptr().cast(), 0);
                l.list.SetComputeRootUnorderedAccessView(1, copies.gpu);
                l.list.Dispatch(groups, 1, 1);
            }
            l.hold(Box::new([f.clone(), r.clone()]));
            state.host_compute_lost();
            POS[X_COPIED].fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: an open list; targeted UAV barriers on the written AS (and positions pool if copied).
        unsafe {
            if copy_positions {
                l4.ResourceBarrier(&[uav_barrier_for(&resource), uav_barrier_for(&ready.copies._pool)]);
            } else {
                l4.ResourceBarrier(&[uav_barrier_for(&resource)]);
            }
        }
        l.keep(&from_resource);
        if let Some(lease) = &from.lease {
            l.hold(Box::new(lease.clone()));
        }
        l.keep(&resource);
        keep_span(l, &from_span);
        keep_span(l, &span);
        let build_gen = BUILD_GEN.fetch_add(1, Ordering::Relaxed);
        let (prev_holds, prev_span) = if top {
            m.get(&dest)
                .filter(|s| s.top && s.gpu == gpu)
                .map_or((None, None), |s| (s.holds.clone(), s.span.clone()))
        } else {
            (None, None)
        };
        let earlier = if top { earlier_of(m.get(&dest)) } else { Vec::new() };
        let old = put(
            m,
            dest,
            Structure {
                resource,
                gpu,
                size,
                lease: None,
                span,
                top,
                updatable,
                build_flags,
                geom_sig,
                holds,
                prev_holds,
                prev_span,
                build_gen,
                range,
                ranges,
                compactable,
                prebuilt: None,
                compacted,
                updated,
                indices: from_indices,
                recorded: Recorded::on(l),
                earlier,
            },
            &mut edits,
        );
        let top_pending = top.then(|| pending_top(dest, &m[&dest]));
        drop(m_guard);
        if let Some(old) = old {
            l.hold(Box::new(old));
        }
        if let Some(top_pending) = top_pending {
            shown_built(l, top_pending);
        }
        C[C_COPIES].fetch_add(1, Ordering::Relaxed);
        #[cfg(feature = "diagnostics")]
        if top {
            with(&TOPS, |m| {
                if let Some(d) = m.get(&source).cloned() {
                    m.insert(dest, d);
                }
            });
        } else {
            with(&MADE, |m| {
                let geometries = m.get(&source).map(|f| f.geometries.clone()).unwrap_or_default();
                m.insert(dest, Made { how: format!("copied from {source:#x}"), geometries });
            });
        }
    });
    if done.is_none() {
        C[C_NO_LIST].fetch_add(1, Ordering::Relaxed);
    }
}

/// The host form of the D3D12 inputs at `inputs` (type, flags, count, layout, pointer) for a
/// structure at `dest`; on refusal the caller clears the destination in batch order.
fn job(dest: u64, inputs: u64) -> Option<Job> {
    job_with_header(dest, header(inputs))
}

fn job_with_header(dest: u64, hdr: Result<Header, Refusal>) -> Option<Job> {
    let refuse = |r: Refusal| -> Option<Job> {
        r.count();
        None
    };
    let Header { top, flags, count, descs: at } = match hdr {
        Ok(h) => h,
        Err(r) => return refuse(r),
    };
    let mut job = Job { dest, top, flags, count, ..Default::default() };
    if count == 0 {
        return Some(job);
    }
    if top {
        // 64-byte instance descriptions in title memory.
        let len = u64::from(count) * 64;
        let Some(copy) = crate::shadow::find(at, len).filter(|c| c.left(at) >= len) else {
            return refuse(Refusal::NoCopy);
        };
        let gpu = copy.gpu(at);
        if gpu % 4 != 0 {
            return refuse(Refusal::Alignment);
        }
        job.instances = Some((gpu, (gpu & 15) as u32));
        #[cfg(feature = "diagnostics")]
        {
            let mut d = vec![[0u32; 16]; count.min(1 << 16) as usize];
            // SAFETY: plain data of that many bytes.
            let bytes = unsafe { std::slice::from_raw_parts_mut(d.as_mut_ptr().cast::<u8>(), d.len() * 64) };
            // Title memory holds the descriptions as the CPU wrote them, which is
            // what the build reads, also when the ring member is a buffer the GPU
            // owns (its shader writes come after the build): not a stale read.
            if crate::host::read_title(at as *const u8, bytes) {
                job.described = d;
            }
        }
        COPIES.with(|c| c.borrow_mut().push((copy, at, len)));
        return Some(job);
    }
    let mut copies = Vec::new();
    for i in 0..u64::from(count.min(MOST_GEOMETRIES)) {
        match geometry(at + i * 56, &mut copies) {
            Ok((g, decode, positions, transform, seen)) => {
                if let Some((source, triangles, swap, ib_bytes)) = decode {
                    job.decodes.push((job.geometries.len(), source, triangles, swap, ib_bytes));
                }
                if let Some((source, stride)) = positions {
                    // SAFETY: triangle descriptions (`geometry` makes only those).
                    let vertices = unsafe { g.Anonymous.Triangles.VertexCount };
                    job.positions.push((job.geometries.len(), source, vertices, stride));
                }
                if let Some((at, bytes)) = transform {
                    job.transforms.push((job.geometries.len(), at, bytes));
                }
                job.geometries.push(g);
                #[cfg(feature = "diagnostics")]
                job.sources.push(seen);
                #[cfg(not(feature = "diagnostics"))]
                let () = seen;
            }
            Err(r) => return refuse(r),
        }
    }
    COPIES.with(|c| c.borrow_mut().extend(copies));
    Some(job)
}

/// The host's sizes of `job` built in full (an update's scratch beside them), into
/// [`Job::info`]: the prebuild of the inputs the build will take, with the addresses the
/// build sets later (transforms, decoded indices and positions, the instances) present.
fn size_job(ready: &Ready, job: &mut Job) -> bool {
    let stand_in = ready.empty_gpu;
    let mut geometries = job.geometries.clone();
    for g in job.transforms.iter().map(|t| t.0) {
        geometries[g].Anonymous.Triangles.Transform3x4 = stand_in;
    }
    for g in job.decodes.iter().map(|d| d.0) {
        geometries[g].Anonymous.Triangles.IndexBuffer = stand_in;
    }
    for g in job.positions.iter().map(|p| p.0) {
        geometries[g].Anonymous.Triangles.VertexBuffer.StartAddress = stand_in;
    }
    let instances = if job.top && job.count > 0 { stand_in } else { 0 };
    job.geom_sig = build_signature(job, &geometries);
    let inputs = host_inputs(job.top, job.flags & !0x20, job.count, &geometries, instances);
    // SAFETY: inputs whose descriptions live through the call; D3D12 reads no address.
    unsafe { ready.device.GetRaytracingAccelerationStructurePrebuildInfo(&inputs, &mut job.info) };
    has_result(&job.info)
}

// Zero scratch is legal. A zero result is how the device declines the inputs.
fn has_result(info: &D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO) -> bool {
    info.ResultDataMaxSizeInBytes != 0
}

#[test]
fn zero_result_refuses_the_build_but_zero_scratch_is_valid() {
    let mut info = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
    assert!(!has_result(&info));
    info.ScratchDataSizeInBytes = 1024;
    assert!(!has_result(&info));
    info.ScratchDataSizeInBytes = 0;
    info.ResultDataMaxSizeInBytes = 256;
    assert!(has_result(&info));
}

thread_local! {
    /// Host copies the jobs being made read, with the title range: brought up to date on the
    /// list the jobs are recorded on.
    static COPIES: std::cell::RefCell<Vec<(Arc<crate::shadow::Shadow>, u64, u64)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// The component bytes of a vertex format the host builds from (tier 1.1), `None` for
/// others.
fn component(format: u32) -> Option<u64> {
    match format {
        6 | 16 | 24 => Some(4),
        10 | 34 | 13 | 37 | 11 | 35 => Some(2),
        28 | 31 | 49 | 51 => Some(1),
        _ => None,
    }
}

/// The bytes of one vertex of a format [`component`] takes.
fn vertex_bytes(format: u32) -> u64 {
    match format {
        6 => 12,
        16 | 10 | 13 | 11 => 8,
        34 | 37 | 35 | 24 | 28 | 31 => 4,
        _ => 2,
    }
}

/// What [`geometry`] says of the title's side of a geometry: its [`Source`] in diagnostics
/// builds, nothing in others.
#[cfg(feature = "diagnostics")]
type Seen = Source;
#[cfg(not(feature = "diagnostics"))]
type Seen = ();

/// Geometries of one bottom level the host builds and sizes at most (the rest of a longer
/// list are not built).
const MOST_GEOMETRIES: u32 = 1 << 16;

/// The 24-byte D3D12 inputs at `at` (type, flags, count, layout, pointer) as the host takes
/// them: the level, the D3D12 build flags (the title's bits above them dropped), the count, the
/// title address of the instance or geometry descriptions. A layout other than an array is
/// refused (with descriptions to read).
struct Header {
    top: bool,
    flags: u32,
    count: u32,
    descs: u64,
}

fn header(at: u64) -> Result<Header, Refusal> {
    let (Some(kind), Some(flags), Some(count), Some(layout), Some(descs)) =
        (read::<u32>(at), read::<u32>(at + 4), read::<u32>(at + 8), read::<u32>(at + 12), read::<u64>(at + 16))
    else {
        return Err(Refusal::Unreadable);
    };
    if count > 0 && layout != 0 {
        return Err(Refusal::Layout);
    }
    if kind == 0 {
        dispatch_groups(count)?;
    }
    Ok(Header { top: kind == 0, flags: flags & 0x3F, count, descs })
}

/// A geometry description as the host builds it, from its 56 bytes alone ([`describe`]), and
/// the title's side of it that the build reads buffers by.
struct Described {
    desc: D3D12_RAYTRACING_GEOMETRY_DESC,
    /// The title's index and vertex formats, the description's transform field (an address, or
    /// at a prebuild a marker: 0 none, else one), index and vertex counts, index and vertex
    /// buffers (title addresses), stride (the low 15 bits), corner swap (stride bit 15).
    index_format: u32,
    vertex_format: u32,
    transform: u64,
    indices: u32,
    vertices: u32,
    ib: u64,
    vb: u64,
    stride: u64,
    swap: bool,
}

/// The geometry description (56 bytes: type, flags, transform, index format, vertex format,
/// index count, vertex count, index buffer, vertex buffer, stride) at `g` in host form, reading
/// no buffer: what the build takes ([`geometry`] sets its addresses) and the prebuild sizes
/// ([`prebuild`]), so that the title is told the sizes of what the host builds. The host's
/// formats: format 16 (quantised positions) decoded to R32G32B32_FLOAT with a stride of 12,
/// the packed index format 53 decoded to R16_UINT, three indices a triangle (what the title
/// tells its prebuilds: 57 and that count). D3D12's prebuild may look at whether an address is
/// null and at nothing behind it: each address the build will have (a transform where the
/// field is not 0, an index buffer where there is an index format, a vertex buffer where there
/// are vertices) is `stand_in` here, the others 0.
fn describe(g: u64, stand_in: u64) -> Result<Described, Refusal> {
    let r = |at: u64| read::<u32>(at).ok_or(Refusal::Unreadable);
    let r64 = |at: u64| read::<u64>(at).ok_or(Refusal::Unreadable);
    if r(g)? != 0 {
        return Err(Refusal::Procedural);
    }
    let flags = r(g + 4)?;
    let transform = r64(g + 8)?;
    let (index_format, vertex_format) = (r(g + 16)?, r(g + 20)?);
    let (indices, vertices) = (r(g + 24)?, r(g + 28)?);
    let (ib, vb) = (r64(g + 32)?, r64(g + 40)?);
    let stride_word = r64(g + 48)?;
    // The console's stride is the low 15 bits; bit 15 swaps corners 0 and 2 of a packed
    // index buffer's triangles.
    let stride = stride_word & 0x7FFF;
    let swap = stride_word & 0x8000 != 0;
    let comp = component(vertex_format).ok_or(Refusal::VertexFormat)?;
    if vertices > 0 && stride % comp != 0 {
        return Err(Refusal::Alignment);
    }
    // What the build reads: the decoded positions of format 16, else the title's vertices.
    if vertex_format == 16 {
        dispatch_groups(vertices)?;
    }
    let (vertex_host, stride_host) =
        if vertex_format == 16 { (DXGI_FORMAT_R32G32B32_FLOAT, 12) } else { (DXGI_FORMAT(vertex_format as i32), stride) };
    // Preserve the geometry index and its neighbours. Never copy or
    // decode an index buffer that cannot name a vertex. Unknown formats
    // must still be rejected by the match below.
    let (index_format, indices) = if index_format == 0 || (vertices == 0 && matches!(index_format, 42 | 53 | 57)) {
        (0, 0)
    } else {
        (index_format, indices)
    };
    let (index_host, count_host) = match index_format {
        0 => (DXGI_FORMAT_UNKNOWN, indices),
        57 | 42 => (DXGI_FORMAT(index_format as i32), indices),
        53 => {
            decode_groups(indices / 3)?;
            (DXGI_FORMAT_R16_UINT, indices / 3 * 3)
        }
        _ => return Err(Refusal::IndexFormat),
    };
    let present = |yes: bool| if yes { stand_in } else { 0 };
    let desc = D3D12_RAYTRACING_GEOMETRY_DESC {
        Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
        Flags: D3D12_RAYTRACING_GEOMETRY_FLAGS(flags as i32 & 3),
        Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 {
            Triangles: D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
                Transform3x4: present(transform != 0),
                IndexFormat: index_host,
                VertexFormat: vertex_host,
                IndexCount: count_host,
                VertexCount: vertices,
                IndexBuffer: present(index_format != 0),
                VertexBuffer: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE {
                    StartAddress: present(vertices > 0),
                    StrideInBytes: stride_host,
                },
            },
        },
    };
    Ok(Described { desc, index_format, vertex_format, transform, indices, vertices, ib, vb, stride, swap })
}

#[test]
fn empty_geometry_preserves_neighbours_and_rejects_unknown_formats() {
    let describe_one = |format: u32, vertices: u32| {
        let words: [u32; 14] = [0, 0, 0, 0, format, 6, 6, vertices, 0x2000, 0, 0x4000, 0, 12, 0];
        describe(words.as_ptr() as u64, 0x1000)
    };
    for format in [42, 53, 57] {
        let batch = [3, 0, 6].map(|n| describe_one(format, n).ok().unwrap());
        assert_eq!(batch.each_ref().map(|g| g.indices), [6, 0, 6]);
        // SAFETY: describe emits a triangle descriptor on success.
        let middle = unsafe { batch[1].desc.Anonymous.Triangles };
        assert_eq!((middle.IndexCount, middle.IndexBuffer, middle.IndexFormat), (0, 0, DXGI_FORMAT_UNKNOWN));
        assert_eq!(batch[1].index_format, 0);
    }
    assert_eq!(describe_one(0, 3).ok().unwrap().indices, 0);
    assert!(matches!(describe_one(99, 0), Err(Refusal::IndexFormat)));
}

/// D3D12 inputs of a structure: `count` instances at `instances` for a top level, `geometries`
/// for a bottom level. The prebuild and the build make theirs here.
fn host_inputs(
    top: bool,
    flags: u32,
    count: u32,
    geometries: &[D3D12_RAYTRACING_GEOMETRY_DESC],
    instances: u64,
) -> D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
    D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
        Type: if top {
            D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL
        } else {
            D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL
        },
        Flags: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAGS(flags as i32),
        NumDescs: if top { count } else { geometries.len() as u32 },
        DescsLayout: D3D12_ELEMENTS_LAYOUT_ARRAY,
        Anonymous: if top {
            D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { InstanceDescs: instances }
        } else {
            D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { pGeometryDescs: geometries.as_ptr() }
        },
    }
}

/// In place of the DLL's `GetRaytracingAccelerationStructurePrebuildInfo(inputs, stream,
/// info)`: the sizes (result, scratch, update scratch) the title is told for a structure of the
/// 24-byte D3D12 inputs at `inputs` (descriptions as the build's, [`header`] and [`describe`]),
/// the host device's prebuild of them; 0 for inputs the layer does not build by their
/// description (counted by why), which the title takes as no structure. `None` without host
/// ray tracing ([`ready`]): the console library answers ([`crate::bvh`]). The stream
/// description (the console's, of a dehydrated structure) is null at every call the title
/// makes; one that is not is said once, counted and not read.
pub(crate) fn prebuild(inputs: u64, stream: u64) -> Option<[u64; 3]> {
    let Some(ready) = ready() else {
        C[C_PREBUILD_CONSOLE].fetch_add(1, Ordering::Relaxed);
        return None;
    };
    if stream != 0 {
        C[C_PREBUILD_STREAM].fetch_add(1, Ordering::Relaxed);
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(
                stream = format_args!("{stream:#x}"),
                "host ray tracing: a prebuild with a stream description; answered with the host's sizes of its \
                 inputs, the description not read"
            );
        });
    }
    let stand_in = ready.empty_gpu;
    let sized = header(inputs).and_then(|h| {
        let mut geometries = Vec::new();
        if !h.top {
            for i in 0..u64::from(h.count.min(MOST_GEOMETRIES)) {
                geometries.push(describe(h.descs + i * 56, stand_in)?.desc);
            }
        }
        let instances = if h.top && h.count > 0 { stand_in } else { 0 };
        let inputs = host_inputs(h.top, h.flags & !0x20, h.count, &geometries, instances);
        let mut info = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
        // SAFETY: inputs whose descriptions live through the call; D3D12 reads no address.
        unsafe { ready.device.GetRaytracingAccelerationStructurePrebuildInfo(&inputs, &mut info) };
        Ok((h.top, h.top.then_some(h.count), info))
    });
    match sized {
        Ok((top, top_count, info)) => {
            C[if top { C_PREBUILD_TOP } else { C_PREBUILD_BOTTOM }].fetch_add(1, Ordering::Relaxed);
            if !has_result(&info) {
                return Some([0; 3]);
            }
            if let Some(count) = top_count {
                let mut asked = top_asks();
                let most = asked.entry(info.ResultDataMaxSizeInBytes).or_insert(0);
                *most = (*most).max(count);
            }
            // A scratch of 0 is the title's word for no structure as much as a result of 0;
            // D3D12 may need none for a structure it builds: the title is told 256 bytes (the
            // scratch's alignment) for it.
            let result = info.ResultDataMaxSizeInBytes;
            let scratch = info.ScratchDataSizeInBytes.max(256);
            Some([result, scratch, info.UpdateScratchDataSizeInBytes])
        }
        Err(r) => {
            r.zero();
            Some([0; 3])
        }
    }
}

/// A geometry description (56 bytes) at `g` in host form ([`describe`], with the build's
/// addresses), the packed index buffer to decode for it: (host address and bias, triangles,
/// corner swap), the quantised positions to decode for it: (host address and bias of the
/// header, stride), its transform (title address, the 48 bytes there now; the description's
/// `Transform3x4` is set by [`place_transforms`]), and its title side.
#[allow(clippy::type_complexity)]
fn geometry(
    g: u64,
    copies: &mut Vec<(Arc<crate::shadow::Shadow>, u64, u64)>,
) -> Result<
    (
        D3D12_RAYTRACING_GEOMETRY_DESC,
        Option<((u64, u64), u32, bool, u32)>,
        Option<((u64, u64), u32)>,
        Option<(u64, [u32; 12])>,
        Seen,
    ),
    Refusal,
> {
    let Described { mut desc, index_format, vertex_format, transform, indices, vertices, ib, vb, stride, swap } =
        describe(g, 0)?;
    let comp = component(vertex_format).ok_or(Refusal::VertexFormat)?;
    let mut copy_of = |at: u64, len: u64| -> Result<u64, Refusal> {
        let c = crate::shadow::find(at, len).ok_or(Refusal::NoCopy)?;
        if c.left(at) < len {
            return Err(Refusal::NoCopy);
        }
        let gpu = c.gpu(at);
        copies.push((c, at, len));
        Ok(gpu)
    };
    // The title's bytes now: it wrote them before the call and does not again while the
    // record is in use ([`Job::transforms`]).
    let transform_bytes = if transform != 0 {
        Some((transform, read::<[u32; 12]>(transform).ok_or(Refusal::Unreadable)?))
    } else {
        None
    };
    // Vertex format 16, the console's quantised position ([`POSITIONS`]): its header, before
    // the vertex buffer, is read with the vertices from the same host copy.
    let quantised = vertex_format == 16;
    let mut positions = None;
    let vertex_gpu = if vertices > 0 {
        let len = u64::from(vertices - 1) * stride + vertex_bytes(vertex_format);
        let gpu = if quantised {
            let header = vb.checked_sub(HEADER).ok_or(Refusal::Header)?;
            // Readable title memory: a page that is not reads as zeros in a
            // copy. A piece's address is not memory: its system copy is
            // read (`crate::pieces`), and a header outside the vertex
            // buffer's piece is counted.
            crate::pieces::header(header, vb);
            read::<[u32; 8]>(crate::pieces::readable(header, HEADER, crate::pieces::Reader::Header)).ok_or(Refusal::Header)?;
            copy_of(header, HEADER + len)? + HEADER
        } else {
            copy_of(vb, len)?
        };
        if gpu % comp != 0 {
            return Err(Refusal::Alignment);
        }
        if quantised {
            let header = gpu - HEADER;
            // (the decoded buffer's address is set when it is made)
            positions = Some(((header & !15, header & 15), stride as u32));
            0
        } else {
            gpu
        }
    } else {
        0
    };
    let (index_gpu, decode) = match index_format {
        0 => (0, None),
        57 | 42 => {
            let size = if index_format == 57 { 2 } else { 4 };
            let gpu = copy_of(ib, u64::from(indices) * size)?;
            if gpu % size != 0 {
                return Err(Refusal::Alignment);
            }
            (gpu, None)
        }
        // 53 ([`describe`] takes no other)
        _ => {
            let len = crate::bvh::packed_indices(ib);
            if len == 0 {
                return Err(Refusal::Unreadable);
            }
            let ib_bytes = u32::try_from(len)
                .ok()
                .filter(|&n| n <= u32::MAX - 16)
                .ok_or(Refusal::Unreadable)?;
            let gpu = copy_of(ib, len)?;
            if gpu % 4 != 0 {
                return Err(Refusal::Alignment);
            }
            // (the decoded buffer's address is set when it is made)
            (0, Some(((gpu & !15, gpu & 15), indices / 3, swap, ib_bytes)))
        }
    };
    // SAFETY: triangle descriptions (`describe` makes only those).
    unsafe {
        let t = &mut desc.Anonymous.Triangles;
        t.Transform3x4 = 0;
        t.IndexBuffer = index_gpu;
        t.VertexBuffer.StartAddress = vertex_gpu;
    }
    #[cfg(feature = "diagnostics")]
    let seen = Source {
        vertices_at: vb,
        indices_at: ib,
        transform_at: transform,
        stride,
        vertex_format,
        index_format,
        swap,
        vertices,
        indices,
    };
    #[cfg(not(feature = "diagnostics"))]
    let seen = ();
    Ok((desc, decode, positions, transform_bytes, seen))
}

/// Puts the jobs' transforms ([`Job::transforms`]) in `l`'s upload memory, 48 bytes each (on
/// 16 bytes, as D3D12 asks), and points their geometries' `Transform3x4` there. Without
/// upload memory the jobs that have transforms are refused (counted: no buffer) and their
/// structures lose any host structure. In diagnostics builds the title's bytes are read again when the list is submitted, where the mirror read
/// them before, and compared ([`transforms_checked`]).
fn place_transforms(l: &HostList, jobs: &mut [Job]) {
    let n: usize = jobs.iter().map(|j| j.transforms.len()).sum();
    if n == 0 {
        return;
    }
    let Some((gpu, data)) = l.scratch(48 * n as u64) else {
        C[C_NO_MEMORY].fetch_add(1, Ordering::Relaxed);
        for job in jobs {
            if !job.transforms.is_empty() {
                *job = Job::refusal(job.dest);
            }
        }
        return;
    };
    let mut at = 0u64;
    for job in jobs.iter_mut() {
        for &(g, _, bytes) in &job.transforms {
            // SAFETY: `data` maps `48 * n` bytes of upload memory the list holds until it is
            // reset; `at` stays below that.
            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr().cast::<u8>(), data.add(at as usize), 48) };
            job.geometries[g].Anonymous.Triangles.Transform3x4 = gpu + at;
            at += 48;
        }
    }
    C[C_TRANSFORMS].fetch_add(n as u64, Ordering::Relaxed);
    #[cfg(feature = "diagnostics")]
    {
        let kept: Vec<(u64, [u32; 12])> =
            jobs.iter().flat_map(|j| j.transforms.iter().map(|&(_, at, bytes)| (at, bytes))).collect();
        l.defer_host(move || transforms_checked(&kept));
    }
}

/// The transforms' check (diagnostics builds), at the
/// submission of the list a call's builds were recorded on: the title's 48 bytes at each
/// transform's address against those read at the call ([`TRANSFORM_CHECK`]).
#[cfg(feature = "diagnostics")]
fn transforms_checked(kept: &[(u64, [u32; 12])]) {
    for &(at, bytes) in kept {
        let mut now = [0u32; 12];
        // SAFETY: plain data of 48 bytes.
        let to = unsafe { std::slice::from_raw_parts_mut(now.as_mut_ptr().cast::<u8>(), 48) };
        let i = if !crate::host::read_title(at as *const u8, to) {
            T_UNREADABLE
        } else if now != bytes {
            static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            if SAID.fetch_add(1, Ordering::Relaxed) < 8 {
                tracing::warn!(
                    at = format_args!("{at:#x}"),
                    "host ray tracing: a geometry transform changed in title memory between the title's build call and \
                     the submission of its list, the build used the bytes at the call (the first 8 are said)"
                );
            }
            T_CHANGED
        } else {
            T_SAME
        };
        TRANSFORM_CHECK[i].fetch_add(1, Ordering::Relaxed);
    }
}

/// The transforms' check since the last report: the same at the submission, changed, not
/// readable.
#[cfg(feature = "diagnostics")]
static TRANSFORM_CHECK: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
#[cfg(feature = "diagnostics")]
const T_SAME: usize = 0;
#[cfg(feature = "diagnostics")]
const T_CHANGED: usize = 1;
#[cfg(feature = "diagnostics")]
const T_UNREADABLE: usize = 2;

/// Each run snapshots its instance tables before recording its builds. Finish
/// preceding bottom-level builds and refusals first so those snapshots see the
/// published addresses, offsets and holds. Refusal markers have `top == false`.
fn build_runs(jobs: &mut [Job]) -> impl Iterator<Item = &mut [Job]> {
    jobs.chunk_by_mut(|a, b| a.top == b.top)
}

fn compact_ready_prebuilt(l: &HostList) {
    const MAX_PER_LIST: usize = 4;
    const MIN_SAVING: u64 = 4096;
    if !compact_prebuilt_enabled() {
        return;
    }
    let Ok(l4) = l.list.cast::<ID3D12GraphicsCommandList4>() else { return };
    let mut candidates = Vec::new();
    let mut retired = Vec::new();
    {
        let mut guard = map();
        let Some(m) = guard.as_mut() else { return };
        for (&key, s) in m.iter_mut() {
            match s.prebuilt.as_ref() {
                None => continue,
                Some(PrebuiltCompact::Building(build)) => match build.done() {
                    None => continue,
                    Some(false) => {
                        s.prebuilt = None;
                        continue;
                    }
                    Some(true) => s.prebuilt = Some(PrebuiltCompact::Ready),
                },
                Some(PrebuiltCompact::Reserving(token)) if token.upgrade().is_some() => continue,
                Some(PrebuiltCompact::Copying(copy, lease)) => match copy.done() {
                    None => continue,
                    Some(false) => s.prebuilt = Some(PrebuiltCompact::Ready),
                    Some(true) => {
                        let old_size = s.size;
                        s.resource = lease.resource.clone();
                        s.gpu = lease.gpu;
                        s.size = lease.len;
                        if let Some(old) = s.lease.replace(lease.clone()) {
                            retired.push((old_size, old));
                        }
                        s.compactable = false;
                        s.compacted = None;
                        s.prebuilt = None;
                        BOTTOMS.fetch_add(1, Ordering::Release);
                        C[C_COMPACTED].fetch_add(1, Ordering::Relaxed);
                        C[C_COMPACTED_FROM].fetch_add(old_size, Ordering::Relaxed);
                        C[C_COMPACTED_TO].fetch_add(s.size, Ordering::Relaxed);
                        continue;
                    }
                },
                _ => {}
            }
            if candidates.len() == MAX_PER_LIST {
                continue;
            }
            let Some(size) = s.compacted_size().filter(|n| s.size.saturating_sub(*n) >= MIN_SAVING) else {
                s.prebuilt = None;
                continue;
            };
            let Some(old) = s.lease.clone() else { continue };
            // Expiry on allocation failure / unwind makes this generation retryable.
            let token = Arc::new(());
            s.prebuilt = Some(PrebuiltCompact::Reserving(Arc::downgrade(&token)));
            candidates.push((key, old, size, token));
        }
    }
    for (bytes, old) in retired {
        crate::host::retire_as(crate::host::Retiring::RtPrebuilt, bytes, old);
    }
    for (key, old, size, token) in candidates {
        let Some(new) = Lease::take(size).map(Arc::new) else { continue };
        let copy = CompactRecording::on(l, Recorded::on(l));
        {
            let mut guard = map();
            let Some(s) = guard.as_mut().and_then(|m| m.get_mut(&key)) else { continue };
            if !matches!(&s.prebuilt, Some(PrebuiltCompact::Reserving(w)) if w.ptr_eq(&Arc::downgrade(&token))) {
                continue;
            }
            s.prebuilt = Some(PrebuiltCompact::Copying(copy, new.clone()));
        }
        l.hold(Box::new((old.clone(), new.clone())));
        l.note_rt_write();
        l.noted_barrier();
        // SAFETY: both non-overlapping ranges remain leased through every replay.
        // Two ranges may share a slab, in which case only one UAV barrier is needed.
        let (targets, len) = pre_copy_uav_targets(&old.resource, &new.resource, None);
        unsafe {
            l4.ResourceBarrier(&targets.map(uav_barrier_for)[..len]);
            l4.CopyRaytracingAccelerationStructure(
                new.gpu,
                old.gpu,
                D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE_COMPACT,
            );
            l4.ResourceBarrier(&[uav_barrier_for(&new.resource)]);
        }
    }
}

/// Records each run on the host list of the title's list `list`: the decodes and
/// instance passes, then the builds and the compacted sizes.
fn record(list: usize, mut jobs: Vec<Job>, rehydrate: bool) {
    let copies = COPIES.with(|c| std::mem::take(&mut *c.borrow_mut()));
    if jobs.is_empty() {
        return;
    }
    let Some(ready) = made() else { return };
    let done = crate::list::with_recording(list as crate::object::This, |l, state| {
        for (copy, at, len) in &copies {
            copy.refresh(l, *at, *len, Ask::sized(Who::RtRange, *len));
        }
        compact_ready_prebuilt(l);
        let mut passes = false;
        for run in build_runs(&mut jobs) {
            passes |= record_jobs(ready, l, run, rehydrate);
        }
        if passes {
            // Our passes set the compute root signature and pipeline.
            state.host_compute_lost();
        }
    });
    if done.is_none() {
        C[C_NO_LIST].fetch_add(1, Ordering::Relaxed);
        clear_refusals(&jobs);
    }
}

/// No list to record the preceding builds on. The refused destinations still end.
fn clear_refusals(jobs: &[Job]) {
    for job in jobs.iter().filter(|j| j.refused) {
        clear_destination(job.dest);
    }
}

/// Takes the next entry for a job index from an index-sorted table list.
#[inline]
fn next_indexed<'a, T>(items: &'a [(usize, T)], cursor: &mut usize, index: usize) -> Option<&'a T> {
    while items.get(*cursor).is_some_and(|(at, _)| *at < index) {
        *cursor += 1;
    }
    let (at, item) = items.get(*cursor)?;
    if *at != index {
        return None;
    }
    *cursor += 1;
    Some(item)
}

#[cfg(test)]
mod indexed_table_tests {
    use super::next_indexed;

    #[test]
    fn sorted_cursor_matches_linear_lookup_for_sparse_indices() {
        let tables = [(1usize, 10usize), (4, 40), (7, 70)];
        let mut cursor = 0;

        for index in 0..9 {
            let expected = tables
                .iter()
                .find(|(at, _)| *at == index)
                .map(|(_, value)| value);
            assert_eq!(next_indexed(&tables, &mut cursor, index), expected);
        }
        assert_eq!(cursor, tables.len());
    }

    #[test]
    #[ignore = "microbenchmark; run in release mode with --ignored --nocapture"]
    fn benchmark_sorted_table_cursor() {
        use std::{hint::black_box, time::Instant};

        for (jobs, rounds) in [(64usize, 1_000usize), (256, 250), (1_024, 50), (4_096, 5)] {
            // Half the jobs have a table, matching a sparse set of top-level builds.
            let tables: Vec<(usize, usize)> =
                (0..jobs).step_by(2).map(|index| (index, index)).collect();

            let begin = Instant::now();
            for _ in 0..rounds {
                for job in 0..jobs {
                    black_box(
                        tables
                            .iter()
                            .find(|(at, _)| *at == job)
                            .map(|(_, value)| value),
                    );
                }
            }
            let linear = begin.elapsed();

            let begin = Instant::now();
            for _ in 0..rounds {
                let mut cursor = 0;
                for job in 0..jobs {
                    black_box(next_indexed(&tables, &mut cursor, job));
                }
            }
            let sorted = begin.elapsed();

            println!(
                "rt_table_lookup jobs={jobs} tables={} rounds={rounds} linear_find={:.2} ms sorted_cursor={:.2} ms speedup={:.2}x",
                tables.len(),
                linear.as_secs_f64() * 1_000.0,
                sorted.as_secs_f64() * 1_000.0,
                linear.as_secs_f64() / sorted.as_secs_f64().max(1e-9),
            );
        }
    }
}

/// Decode the job's packed indices into the bound pass's output and install the addresses it wrote.
fn record_indices(
    l: &HostList,
    job: &mut Job,
    output: &mut (u64, u64),
    keep: Option<&ID3D12Resource>,
) -> Option<Arc<Kept>> {
    decode_indices(job, output, keep, |constants, source, to| {
        // SAFETY: geometry() supplied this triangle and its live input. The output has
        // decoded_indices(triangles) bytes reserved, and both buffers are kept by the list.
        unsafe {
            l.list.SetComputeRoot32BitConstants(0, 5, constants.as_ptr().cast(), 0);
            l.list.SetComputeRootShaderResourceView(1, source);
            l.list.SetComputeRootUnorderedAccessView(2, to);
            l.list.Dispatch(decode_groups(constants[0]).expect("validated packed geometry"), 1, 1);
        }
        C[C_DECODED].fetch_add(1, Ordering::Relaxed);
    })
}

fn decode_indices<R: Clone>(
    job: &mut Job,
    (base, offset): &mut (u64, u64),
    keep: Option<&R>,
    mut dispatch: impl FnMut([u32; 5], u64, u64),
) -> Option<Arc<Kept<R>>> {
    let mut at_kept = Vec::new();
    for &(g, (source, bias), triangles, swap, ib_bytes) in &job.decodes {
        // A trailing empty geometry may sit exactly at the end of the buffer. Its
        // zero-count indexed description and copy SRV can share the live base.
        let to = if triangles == 0 {
            *base
        } else {
            let to = *base + *offset;
            // SAFETY: triangle descriptions (`geometry` makes only those).
            let vertex_count = unsafe { job.geometries[g].Anonymous.Triangles.VertexCount };
            let constants = [triangles, u32::from(swap), bias as u32, vertex_count, ib_bytes];
            dispatch(constants, source, to);
            *offset += decoded_indices(triangles);
            to
        };
        job.geometries[g].Anonymous.Triangles.IndexBuffer = to;
        if keep.is_some() {
            at_kept.push((g, to, triangles, swap));
        }
    }
    keep.map(|r| Arc::new(Kept { resource: r.clone(), at: at_kept }))
}

fn post_slot<T: Clone>(post: Option<&T>, sizes: bool, slots: &mut u32) -> Option<(T, u32)> {
    post.filter(|_| sizes).map(|p| {
        *slots += 1;
        (p.clone(), *slots - 1)
    })
}

/// [`record`] on the host list `l`; whether a pass of ours ran.
fn record_jobs(ready: &Ready, l: &HostList, jobs: &mut [Job], rehydrate: bool) -> bool {
    let mut edits = HeapEdits::default();
    let _zone = cinder_tracy::zone!("ray tracing: host structure builds recorded");
    let Ok(l4) = l.list.cast::<ID3D12GraphicsCommandList4>() else {
        clear_refusals(jobs);
        return false;
    };
    place_transforms(l, jobs);
    let cache_enabled = rt_update_cache_enabled();
    // Defer decoding when a compatible source kept its indices. The final locked plan
    // checks this exact cache before installing any of its GPU addresses.
    if cache_enabled {
        let m = map_read();
        for i in 0..jobs.len() {
            let job = &jobs[i];
            if job.decodes.is_empty() || job.flags & 0x20 == 0 {
                continue;
            }
            let kept = m
                .as_ref()
                .and_then(|m| m.get(&job.dest))
                .filter(|s| standing(job, &jobs[..i], BuildSource::from(*s)))
                .and_then(|s| s.indices.as_ref())
                .filter(|k| k.takes(&job.decodes))
                .cloned();
            jobs[i].cached = kept;
        }
    }
    // A full build of a bottom level that takes updates decodes its indices into a buffer of
    // their own, kept with the structure for those updates; the rest of the call's decoded
    // indices ([`decoded_indices`]) and positions (12 bytes a vertex) go in one buffer for the
    // call, which only the list holds. Structures built from sanitized quantised positions are
    // never updatable, so they do not keep a persistent index buffer.
    let keeps = |j: &Job| {
        cache_enabled
            && j.cached.is_none()
            && !j.top
            && built_updatable(j.flags, !j.positions.is_empty())
            && !j.decodes.is_empty()
    };
    let keeping: u64 = jobs.iter().filter(|j| keeps(j)).map(Job::index_len).sum();
    let kept_out =
        (keeping > 0).then(|| buffer(keeping, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, "ray tracing kept indices")).flatten();
    // (without that buffer, a structure's decoded indices are not kept: the call's buffer has them)
    let in_call = |j: &Job| j.cached.is_none() && !(kept_out.is_some() && keeps(j));
    let decoded: u64 = jobs
        .iter()
        .map(|j| {
            let indices = if in_call(j) { j.index_len() } else { 0 };
            indices + j.positions.iter().map(|p| (u64::from(p.2) * 12).next_multiple_of(256)).sum::<u64>()
        })
        .sum();
    let out = (decoded > 0).then(|| buffer(decoded, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, "ray tracing decoded inputs")).flatten();
    let mut passes = false;
    let mut written: Vec<ID3D12Resource> = Vec::new();
    if decoded > 0 && out.is_none() {
        // No buffer: the structures with indices or quantised positions to decode in it get none.
        for job in jobs.iter_mut() {
            if (in_call(job) && !job.decodes.is_empty()) || !job.positions.is_empty() {
                *job = Job::refusal(job.dest);
            }
        }
    }
    // (a buffer and the next byte of it to write)
    let mut call = out.as_ref().map(|o| {
        // SAFETY: a live buffer.
        (unsafe { o.GetGPUVirtualAddress() }, 0u64)
    });
    let mut own = kept_out.as_ref().map(|o| {
        // SAFETY: a live buffer.
        (unsafe { o.GetGPUVirtualAddress() }, 0u64)
    });
    // Entry global UAV barrier (PengVIn d6ba8c77 / XboxBvhBuilder!BuildRaytracingAccelerationStructureBatched2X):
    // ensure prior title compute/transfer writes to skinned vertex, index, and instance buffers are
    // visible before any preparation pass (`DECODE`, `POSITIONS`, `INSTANCES`) reads them.
    let mut entry_uav_emitted = false;
    let mut ensure_entry_uav = || {
        if !entry_uav_emitted {
            // SAFETY: an open command list; null-resource UAV barrier orders prior GPU writes.
            unsafe { l.list.ResourceBarrier(&[uav_barrier()]) };
            entry_uav_emitted = true;
        }
    };
    if jobs.iter().any(|j| j.cached.is_none() && !j.decodes.is_empty()) {
        ensure_entry_uav();
        rt_mark(l, crate::cardzones::gpu1::INDEX);
        ready.decode.bind(l);
        passes = true;
    }
    for job in jobs.iter_mut() {
        if let Some(cache) = &job.cached {
            l.keep(&cache.resource);
            continue;
        }
        if job.decodes.is_empty() {
            continue;
        }
        let keep = kept_out.as_ref().filter(|_| keeps(job));
        if let Some(output) = if keep.is_some() { own.as_mut() } else { call.as_mut() } {
            job.kept = record_indices(l, job, output, keep);
        }
    }
    if let Some((base, at)) = call.as_mut() {
        if jobs.iter().any(|j| !j.positions.is_empty()) {
            ensure_entry_uav();
            rt_mark(l, crate::cardzones::gpu1::POSITION);
            ready.positions.bind(l);
            passes = true;
        }
        for job in jobs.iter_mut() {
            for &(g, (source, bias), vertices, stride) in &job.positions {
                // SAFETY: an open list, live buffers (the copy is held by the list).
                unsafe {
                    let constants = [vertices, stride, bias as u32, 0];
                    l.list.SetComputeRoot32BitConstants(0, 4, constants.as_ptr().cast(), 0);
                    l.list.SetComputeRootShaderResourceView(1, source);
                    l.list.SetComputeRootUnorderedAccessView(2, *base + *at);
                    l.list.Dispatch(dispatch_groups(vertices).expect("validated positions"), 1, 1);
                    job.geometries[g].Anonymous.Triangles.VertexBuffer.StartAddress = *base + *at;
                }
                *at += (u64::from(vertices) * 12).next_multiple_of(256);
                C[C_POSITIONS].fetch_add(1, Ordering::Relaxed);
                C[C_POSITION_VERTICES].fetch_add(u64::from(vertices), Ordering::Relaxed);
            }
        }
    }
    written.extend(out.into_iter().chain(kept_out));
    // Top levels: the instances with host addresses, and each instance's copy in the top
    // level's instance array. Entries stay in job-index order for the cursor below.
    type InstanceTable = (ID3D12Resource, Arc<Holds>, Arc<Vec<Arc<Range>>>);
    let mut tables: Vec<(usize, InstanceTable)> = Vec::new();
    for (k, job) in jobs.iter_mut().enumerate() {
        // (an empty top level has its array too: a list recorded while it was empty binds it, and
        // may run after a build with instances)
        if job.top {
            job.array = instance_array(job);
        }
        let Some((source, bias)) = job.instances else { continue };
        let Some(array) = job.array.clone() else {
            // No room for its instance array: the top level gets no host structure.
            continue;
        };
        let Some(out) = buffer(u64::from(job.count) * 64, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, "ray tracing instances")
        else {
            continue;
        };
        let live = live();
        let (table, offsets, holds) = (&live.table, &live.offsets, live.holds.clone());
        let ranges = live.ranges.clone();
        let bytes = (table.len() as u64 * 8).max(16);
        let Some((table_gpu, data)) = l.scratch(bytes) else { continue };
        // SAFETY: `bytes` of upload memory the list holds; the table fits.
        unsafe { std::ptr::copy_nonoverlapping(table.as_ptr().cast::<u8>(), data, table.len() * 8) };
        let bytes = (offsets.len() as u64 * 4).max(16);
        let Some((offsets_gpu, data)) = l.scratch(bytes) else { continue };
        // SAFETY: `bytes` of upload memory the list holds; the offsets fit.
        unsafe { std::ptr::copy_nonoverlapping(offsets.as_ptr().cast::<u8>(), data, offsets.len() * 4) };
        if tables.is_empty() {
            ensure_entry_uav();
            rt_mark(l, crate::cardzones::gpu1::INSTANCES);
        }
        ready.copies.instances.bind(l);
        l.hold(Box::new(array.clone()));
        #[cfg(feature = "diagnostics")]
        count_instances(&job.described, table, offsets);
        let array_gpu = ready.copies.gpu + array.at;
        // SAFETY: an open list, live buffers.
        unsafe {
            let constants = [job.count, (table.len() / 2) as u32, bias, 0];
            l.list.SetComputeRoot32BitConstants(0, 4, constants.as_ptr().cast(), 0);
            l.list.SetComputeRootShaderResourceView(1, source - u64::from(bias));
            l.list.SetComputeRootShaderResourceView(2, table_gpu);
            l.list.SetComputeRootShaderResourceView(3, offsets_gpu);
            l.list.SetComputeRootUnorderedAccessView(4, out.GetGPUVirtualAddress());
            l.list.SetComputeRootUnorderedAccessView(
                5,
                ready.counts_gpu + u64::from(cinder_shader::emit::sites::RT_COUNTS) * 4,
            );
            l.list.SetComputeRootUnorderedAccessView(6, array_gpu);
            // The array may be written again in place: after any dispatch on this list that
            // read it.
            l.list.ResourceBarrier(&[uav_barrier_for(&ready.copies._pool)]);
            l.list.Dispatch(dispatch_groups(job.count).expect("validated instances"), 1, 1);
        }
        l.keep(&ready.counts);
        POS[X_ARRAYS].fetch_add(1, Ordering::Relaxed);
        passes = true;
        tables.push((k, (out.clone(), holds, ranges)));
        written.push(out);
    }
    if !written.is_empty() {
        // Both successful and aborted batches end their last decode here.
        rt_mark(l, crate::cardzones::gpu1::TRANSITIONS);
        let mut barriers = Vec::with_capacity(written.len() + 2);
        barriers.push(uav_barrier_for(&ready.counts));
        barriers.push(uav_barrier_for(&ready.copies._pool));
        barriers.extend(written.iter().map(|w| {
            transition(w, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE)
        }));
        // SAFETY: an open list, live buffers in unordered access.
        unsafe { l.list.ResourceBarrier(&barriers) };
        for w in &written {
            l.keep(w);
        }
    }
    // The builds.
    let mut descs = Vec::new();
    // Each build's scratch: the title's (a host address) or a range of the layer's buffer (an
    // offset in it, for a rehydrate).
    // Each built structure's scratch position (Ok(title_gpu) or Err(layer_offset)),
    // scratch byte size, and destination byte size, paired with `descs`.
    let mut scratch_at: Vec<(Result<u64, u64>, u64, u64)> = Vec::new();
    let mut scratch_len = 0u64;
    // The bottom levels' copies to write (job, range).
    let mut writes: Vec<(usize, Arc<Range>)> = Vec::new();
    // Reserve room for every possible full-build fallback, but allocate only when a
    // recorded build actually needs a slot (compacted updates usually need none).
    let mut post_capacity = Some(jobs.iter().filter(|j| j.flags & ALLOW_COMPACTION != 0).count() as u64);
    let mut post = None;
    let mut slots = 0u32;
    let mut tops = Vec::new();
    {
        let mut table_cursor = 0;
        'jobs: for (k, job) in recording_jobs(jobs, |dest| clear_destination_on(l, dest)) {
            let instances = next_indexed(&tables, &mut table_cursor, k);
            if job.top && job.array.is_none() {
                // No room for its instance array (counted). An empty top can still build.
                clear_destination_on(l, job.dest);
                if job.count > 0 {
                    continue;
                }
            }
            if job.top && job.count > 0 && instances.is_none() {
                Refusal::NoCopy.count();
                let old = map().as_mut().and_then(|m| gone(m, job.dest, &mut edits));
                if let Some(old) = old {
                    l.hold(Box::new(old));
                }
                continue;
            }
            // SAFETY: the instance table owns a live buffer.
            let instance_descs = instances.map_or(0, |t| unsafe { t.0.GetGPUVirtualAddress() });
            let info = job.info;
            // (buffer, address, the structure's range of a slab) it is built into. One the
            // title allocated: at its destination, in its block ([`placed`]), the console's
            // structure the same bytes; an update is in place there. A rehydrate's (a prebuilt
            // structure, [`Lease`]): into the mapped one's range where that is one and large
            // enough (the console's rehydrate is in place too, at the same address), else into
            // a new range, and the mapped one's goes back when the new one replaces it.
            let destination = match &job.block {
                Some(block) => Some((block.resource.clone(), job.dest, None)),
                None => {
                    let mapped = map_read().as_ref().and_then(|m| m.get(&job.dest)).and_then(|s| {
                        // An old or replayed compaction copy must never see a
                        // different build with a larger compacted size at this VA.
                        if !s.top && compact_prebuilt_enabled() {
                            return None;
                        }
                        let lease = s.lease.as_ref()?;
                        (s.top == job.top && s.size >= info.ResultDataMaxSizeInBytes)
                            .then(|| (s.resource.clone(), s.gpu, Some(lease.clone())))
                    });
                    if mapped.is_some() {
                        C[C_IN_PLACE].fetch_add(1, Ordering::Relaxed);
                    }
                    mapped.or_else(|| {
                        Lease::take(info.ResultDataMaxSizeInBytes).map(|l| (l.resource.clone(), l.gpu, Some(Arc::new(l))))
                    })
                }
            };
            let Some((resource, gpu, lease)) = destination else {
                let old = map().as_mut().and_then(|m| gone(m, job.dest, &mut edits));
                if let Some(old) = old {
                    l.hold(Box::new(old));
                }
                continue;
            };
            // Earlier jobs in this batch have already published their entries. Keep the
            // decision and its replacement under the same lock, including after allocation.
            let mut span = job.span.take();
            let mut span_bytes = job.placed_bytes;
            let range = job.block.as_ref().map(|b| b.range);
            let mut may_grow = true;
            let (mut guard, plan, compactable, sizes) = loop {
                let Some((m, plan)) = lock_for_span(
                    || {
                        let m = map();
                        let source = m.as_ref().and_then(|m| m.get(&job.dest)).map(BuildSource::from);
                        let plan = job.plan(source, gpu);
                        (m, plan)
                    },
                    span.as_ref().map(|_| span_bytes),
                    range,
                    &mut may_grow,
                    |bytes| {
                        let Some(grown) = job.block.as_ref().and_then(|b| b.sparse_span(bytes)) else { return false };
                        span = Some(grown);
                        span_bytes = bytes;
                        true
                    },
                ) else {
                    let old = map().as_mut().and_then(|m| gone(m, job.dest, &mut edits));
                    if let Some(old) = old {
                        l.hold(Box::new(old));
                    }
                    continue 'jobs;
                };
                let current = m.as_ref().and_then(|m| m.get(&job.dest));
                let standing = current.filter(|_| plan.updating()).map(|s| s.compactable);
                let compactable = plan.flags & ALLOW_COMPACTION != 0 && standing.unwrap_or(true);
                let sizes = takes_size_with(plan.flags, standing, !job.posts.is_empty(), cache_enabled);
                if sizes && let Some(capacity) = post_capacity.take() {
                    drop(m);
                    post = post_build(capacity, &ready.post_zeros);
                    continue;
                }
                if let Some(snapshot) = job.cached.take() {
                    let standing_indices = current.and_then(|s| s.indices.as_ref());
                    if plan.install_cached_indices(&snapshot, standing_indices, &mut job.geometries) {
                        C[C_DECODES_KEPT].fetch_add(snapshot.at.len() as u64, Ordering::Relaxed);
                        job.kept = Some(snapshot);
                    } else {
                        // This job skipped the batch decode. Its source changed, so decode its own
                        // inputs outside the lock and select the build again before publishing it.
                        drop(m);
                        let Some(out) = buffer(
                            job.index_len(), D3D12_RESOURCE_STATE_UNORDERED_ACCESS, "ray tracing kept indices",
                        ) else {
                            let old = map().as_mut().and_then(|m| gone(m, job.dest, &mut edits));
                            if let Some(old) = old {
                                l.hold(Box::new(old));
                            }
                            continue 'jobs;
                        };
                        ensure_entry_uav();
                        ready.decode.bind(l);
                        // SAFETY: out is a live UAV buffer sized for every decode in this job.
                        let mut output = (unsafe { out.GetGPUVirtualAddress() }, 0);
                        job.kept = record_indices(l, job, &mut output, Some(&out));
                        let barrier = transition(
                            &out, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
                        );
                        // SAFETY: the decode pass wrote out on this open list. The build reads it after this transition.
                        unsafe { l.list.ResourceBarrier(&[barrier]) };
                        l.keep(&out);
                        passes = true;
                        continue;
                    }
                }
                break (m, plan, compactable, sizes);
            };
            let m = guard.get_or_insert_with(BTreeMap::new);
            let flags = plan.flags;
            let updating = plan.updating();
            if flags != job.flags {
                C[C_UPDATE_WITHOUT].fetch_add(1, Ordering::Relaxed);
            }
            if updating && !sizes && flags & ALLOW_COMPACTION != 0 {
                C[C_UPDATE_UNSIZED].fetch_add(1, Ordering::Relaxed);
            }
            let inputs = host_inputs(job.top, flags, job.count, &job.geometries, instance_descs);
            // The bytes a build writes must fit the range the title gave its destination, with or
            // without a span, and in a reserved block the span actually acquired as well
            // ([`plan_build`], [`build_room`]). An update the structure there no longer takes
            // is a full build here and may be larger than the range of a compacted structure.
            if crate::next::bounds::enabled() && job.block.is_some() {
                use crate::next::bounds::{self, Check};
                let writes = plan.bytes;
                bounds::observe(Check::RtFallback, (job.flags & 0x20 != 0) && !updating);
                if let Some(grant) = range {
                    bounds::observe(Check::RtGrant, writes > grant);
                }
                if span.is_some() {
                    bounds::observe(Check::RtSpan, writes > span_bytes);
                }
            }
            {
                let writes = plan.bytes;
                let room = build_room(span.as_ref().map(|_| span_bytes), range);
                if writes > room {
                    C[C_LARGER].fetch_add(1, Ordering::Relaxed);
                    static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
                    if SAID.fetch_add(1, Ordering::Relaxed) < 16 {
                        tracing::warn!(
                            at = format_args!("{:#x}", job.dest),
                            writes,
                            room,
                            "host ray tracing: a build writes past its span or range; refused (the first 16 are said)"
                        );
                    }
                    let old = gone(m, job.dest, &mut edits);
                    drop(guard);
                    if let Some(old) = old {
                        l.hold(Box::new(old));
                    }
                    continue;
                }
            }
            let mut removed_short = None;
            let Some(need) = plan.scratch_bytes(&info, job.scratch, || {
                C[C_SCRATCH_SHORT].fetch_add(1, Ordering::Relaxed);
                removed_short = gone(m, job.dest, &mut edits);
            }) else {
                drop(guard);
                if let Some(old) = removed_short {
                    l.hold(Box::new(old));
                }
                continue;
            };
            let scratch_pos = match job.scratch {
                Some((at, _)) => Ok(at),
                None => {
                    let offset = scratch_len;
                    scratch_len += need.max(1).next_multiple_of(256);
                    Err(offset)
                }
            };
            // (a range of a slab keeps its size; an update keeps the structure's)
            let size = lease.as_ref().map_or(plan.bytes, |l| l.len);
            scratch_at.push((scratch_pos, need.max(1), size.max(1)));
            l.keep(&resource);
            keep_span(l, &span);
            // (a prebuilt structure's range: not handed out again before this list has run,
            // should its memory be taken back first)
            if let Some(lease) = &lease {
                l.hold(Box::new(lease.clone()));
            }
            let holds = instances.map(|t| t.1.clone());
            if let Some(h) = &holds {
                keep_holds(l, h);
            }
            let ranges = instances.map(|t| t.2.clone());
            if let Some(r) = &ranges {
                l.hold(Box::new(r.clone()));
            }
            // A bottom level's copy: in its own range again where its structure is built in
            // place (an update always is) and the range is large enough, else in a new one. A
            // top level built before keeps the range it was built with, so a structure built
            // in place whose copy moved is read through its old copy until the next top-level
            // build: positions of before, bounded by that copy's own counts.
            let range = if job.top {
                job.array.clone()
            } else {
                let (len, triangles) = copy_len(&job.geometries);
                let own = m
                    .get(&job.dest)
                    .filter(|s| s.gpu == gpu)
                    .and_then(|s| s.range.clone())
                    .filter(|r| r.len >= len);
                let range = if triangles == 0 {
                    None
                } else if let Some(own) = own {
                    POS[X_IN_PLACE].fetch_add(1, Ordering::Relaxed);
                    Some(own)
                } else {
                    allocate(len, triangles, false)
                };
                if let Some(r) = &range {
                    writes.push((k, r.clone()));
                }
                range
            };
            // Its compacted size's qword.
            let slot = post_slot(post.as_ref().map(|p| &p.mapped), sizes, &mut slots);
            let at = slot.as_ref().map(|s| s.1);
            // (an update keeps the full build's qword of the structure it updates, and its own
            // is its newest update's, [`Structure::compacted_size`])
            if updating && m.get(&job.dest).is_some_and(Structure::resized) {
                C[C_UPDATE_RESIZED].fetch_add(1, Ordering::Relaxed);
            }
            let (compacted, updated) =
                if updating { (m.get(&job.dest).and_then(|s| s.compacted.clone()), slot) } else { (slot, None) };
            let build_gen = BUILD_GEN.fetch_add(1, Ordering::Relaxed);
            let (prev_holds, prev_span) = if job.top {
                m.get(&job.dest)
                    .filter(|s| s.top && s.gpu == gpu)
                    .map_or((None, None), |s| (s.holds.clone(), s.span.clone()))
            } else {
                (None, None)
            };
            let earlier = if job.top { earlier_of(m.get(&job.dest)) } else { Vec::new() };
            let recorded = Recorded::on(l);
            let prebuilt = (lease.is_some() && !job.top && flags & ALLOW_UPDATE == 0
                && compactable && compacted.is_some() && compact_prebuilt_enabled())
                .then(|| PrebuiltCompact::Building(CompactRecording::on(l, recorded.clone())));
            let old = put(
                m,
                job.dest,
                Structure {
                    resource,
                    gpu,
                    size,
                    lease,
                    span,
                    top: job.top,
                    updatable: built_updatable(flags, !job.positions.is_empty()),
                    build_flags: flags & !0x20,
                    geom_sig: job.geom_sig,
                    holds,
                    prev_holds,
                    prev_span,
                    build_gen,
                    range,
                    ranges,
                    compactable,
                    prebuilt,
                    compacted,
                    updated,
                    indices: job.kept.clone(),
                    recorded,
                    earlier,
                },
                &mut edits,
            );
            if job.top {
                tops.push(pending_top(job.dest, &m[&job.dest]));
            }
            drop(guard);
            if let Some(old) = old {
                l.hold(Box::new(old));
            }
            descs.push((
                D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
                    DestAccelerationStructureData: gpu,
                    Inputs: inputs,
                    SourceAccelerationStructureData: plan.source,
                    ScratchAccelerationStructureData: 0,
                },
                k,
                at,
            ));
            let counter = match (rehydrate, job.top, updating) {
                (true, ..) => C_REHYDRATES,
                (_, true, _) => C_TOPS,
                (_, _, true) => C_UPDATES,
                _ => C_BUILDS,
            };
            C[counter].fetch_add(1, Ordering::Relaxed);
            if matches!(counter, C_BUILDS | C_REHYDRATES) {
                WORLD_BUILDS.fetch_add(1, Ordering::Relaxed);
            }
            #[cfg(feature = "diagnostics")]
            if job.top {
                let described = Arc::new(std::mem::take(&mut job.described));
                with(&TOPS, |m| {
                    let builds = m.entry(job.dest).or_default();
                    builds.push_front(described);
                    builds.truncate(KEPT_BUILDS);
                });
            } else {
                let how = match (rehydrate, updating, job.flags & 0x20 != 0) {
                    (true, ..) => "rehydrated",
                    (_, true, _) => "updated",
                    (_, false, true) => "built (an update without a structure)",
                    _ => "built",
                };
                let geometries = job
                    .geometries
                    .iter()
                    .enumerate()
                    .map(|(g, d)| {
                        // SAFETY: triangle descriptions (`geometry` makes only those).
                        let t = unsafe { d.Anonymous.Triangles };
                        Geometry {
                            vertex_format: t.VertexFormat.0 as u32,
                            stride: t.VertexBuffer.StrideInBytes,
                            vertices: t.VertexCount,
                            index_format: t.IndexFormat.0 as u32,
                            indices: t.IndexCount,
                            transform: t.Transform3x4 != 0,
                            packed: job.decodes.iter().any(|x| x.0 == g),
                            quantised: job.positions.iter().any(|x| x.0 == g),
                            opaque: d.Flags.0 & 1 != 0,
                            source: job.sources[g],
                        }
                    })
                    .collect();
                with(&MADE, |m| m.insert(job.dest, Made { how: how.to_owned(), geometries }));
            }
        }
    }
    if descs.is_empty() {
        return passes;
    }
    // The layer's scratch, for a rehydrate call's builds.
    SCRATCH_MOST.fetch_max(scratch_len, Ordering::Relaxed);
    let scratch = if scratch_len == 0 {
        None
    } else {
        let Some(scratch) = buffer(scratch_len, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, "ray tracing scratch") else {
            // The structures stay mapped but unbuilt this time: they are taken out.
            let removed: Vec<Structure> = {
                let mut m = map();
                descs
                    .iter()
                    .filter_map(|(_, k, _)| m.as_mut().and_then(|m| gone(m, jobs[*k].dest, &mut edits)))
                    .collect()
            };
            for old in removed {
                l.hold(Box::new(old));
            }
            return passes;
        };
        Some(scratch)
    };
    // SAFETY: a live buffer.
    let base = scratch.as_ref().map_or(0, |s| unsafe { s.GetGPUVirtualAddress() });
    // One barrier for the builds and the copies of the positions: both read what shaders
    // wrote earlier on this list (skinned vertices), and a copy written again in place may
    // have been read by a dispatch before it.
    let mut before = vec![uav_barrier()];
    if let Some(p) = &post {
        before.push(p.before(&l.list, slots));
    }
    // SAFETY: an open list; the post-build buffer is new, in the common state.
    unsafe { l4.ResourceBarrier(&before) };
    l.note_rt_write();
    l.used_pipeline("[layer: host ray-tracing builds]");
    // The copies of the positions, from what the builds read.
    if !writes.is_empty() {
        write_copies(&ready.copies, l, jobs, &writes);
        passes = true;
        // Order position-copy dispatches before AS builds only on RDNA 2 / NVIDIA Wine
        // (VODKA #4910, #4979: prevents hangs on RDNA 3/4).
        if host().is_some_and(|h| h.order_rt_position_copies()) {
            // SAFETY: open list between position copies and AS builds.
            unsafe { l4.ResourceBarrier(&[uav_barrier()]) };
        }
    }
    crate::cardzones::own(l, "layer: ray-tracing structure builds");
    // SAFETY: an open list; the structures, scratch and inputs live while the list holds
    // them; the geometry descriptions live through the calls.
    unsafe {
        // (the post-build buffer's GPU address: staging VRAM on RDNA 2, else mapped buffer)
        let post_gpu = post.as_ref().map_or(0, |p| p.gpu().GetGPUVirtualAddress());
        let max_batch = host().map_or(0, |h| h.rt_max_concurrent_builds());
        let mut active_scratch: Vec<(u64, u64)> = Vec::new();
        let mut active_dest: Vec<(u64, u64)> = Vec::new();
        let mut ends = (0, 0);
        let mut in_batch = 0usize;
        for ((desc, _, slot), &(at, need, dest_size)) in descs.iter_mut().zip(&scratch_at) {
            let s_addr = match at {
                Ok(title) => title,
                Err(offset) => base + offset,
            };
            let s_range = (s_addr, s_addr.saturating_add(need));
            let d_addr = desc.DestAccelerationStructureData;
            let d_range = (d_addr, d_addr.saturating_add(dest_size));
            let batch_full = max_batch > 0 && in_batch >= max_batch;
            if batch_needs_barrier(&mut active_scratch, &mut active_dest, &mut ends, s_range, d_range, batch_full) {
                in_batch = 0;
                l4.ResourceBarrier(&[uav_barrier()]);
            }
            in_batch += 1;
            desc.ScratchAccelerationStructureData = s_addr;
            let info = slot.map(|s| D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_DESC {
                DestBuffer: post_gpu + 8 * u64::from(s),
                InfoType: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_COMPACTED_SIZE,
            });
            l4.BuildRaytracingAccelerationStructure(desc, info.as_ref().map(std::slice::from_ref));
        }
        l4.ResourceBarrier(&[uav_barrier()]);
    }
    rt_mark(l, crate::cardzones::gpu1::AFTER);
    for top in tops {
        shown_built(l, top);
    }
    give_sizes(l, post.as_ref(), slots, jobs, &descs);
    if let Some(scratch) = &scratch {
        l.keep(scratch);
    }
    passes
}

// Keep Tracy-only and ordinary recording unchanged. A label starts a new
// stretch on this list, never a second, overlapping pair of timestamps.
#[inline]
fn rt_mark(l: &HostList, name: &'static str) {
    if crate::cardzones::times() {
        crate::cardzones::own(l, name);
    }
}

/// D3D12's (and the title's build descriptions') `ALLOW_COMPACTION` build flag.
const ALLOW_COMPACTION: u32 = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_ALLOW_COMPACTION.0 as u32;
/// D3D12's (and the title's build descriptions') `ALLOW_UPDATE` build flag.
const ALLOW_UPDATE: u32 = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_ALLOW_UPDATE.0 as u32;

/// A [`PostBuildOutput`] of `qwords` qwords, zeroed; `None` (counted: no buffer) when it cannot be
/// made, and then the call's structures have no compacted size.
fn post_build<'a>(qwords: u64, zeros: &'a ID3D12Resource) -> Option<PostBuildOutput<'a>> {
    let h = host()?;
    let bytes = qwords * 8;
    // RDNA 2 only by default (`CINDER_RT_STAGE_POST_BUILD=0|1`, VODKA #4910/#4979).
    if h.stage_post_build_in_vram()
        && let Some(staging) = buffer(bytes, D3D12_RESOURCE_STATE_COMMON, "host ray tracing: size queries")
        && let Some(resource) = h.read_back_buffer(crate::hostmem::Pool::RayTracing, bytes)
    {
        let mut ptr = std::ptr::null_mut();
        // SAFETY: persistently map the readback buffer for its lifetime.
        if unsafe { resource.Map(0, None, Some(&mut ptr)) }.is_ok() {
            let data = ptr.cast::<u8>();
            // Zero the host readback mirror before GPU copies land.
            unsafe { std::ptr::write_bytes(data, 0, bytes as usize) };
            crate::host::name(&resource, || "host ray tracing: compacted sizes".into());
            return Some(PostBuildOutput {
                mapped: Arc::new(PostBuild { resource, data }),
                staging: Some(QueryStaging { buffer: staging, zeros }),
            });
        }
    }
    let (resource, data) = h.shared_scratch(crate::hostmem::Pool::RayTracing, bytes).or_else(|| {
        C[C_NO_MEMORY].fetch_add(1, Ordering::Relaxed);
        None
    })?;
    crate::host::name(&resource, || "host ray tracing: compacted sizes".into());
    // SAFETY: the mapping of a buffer of that many bytes.
    unsafe { std::ptr::write_bytes(data, 0, bytes as usize) };
    Some(PostBuildOutput {
        mapped: Arc::new(PostBuild { resource, data }),
        staging: None,
    })
}

/// After the builds of [`record_jobs`] on `l` (their post-build information
/// written into `post`, in unordered access), each title ask for a compacted size of a
/// structure built here is answered: the qword copied from `post` into the host copy of the
/// title's destination, declared written, so that the layer puts it back into title memory
/// after the submission, where the title reads it (`gbuf_readback_size_qword_then_alloc_q`,
/// two BVH frames later). As a title copy into that memory is (`list.rs` `copy_owned`): a
/// buffer object there leaves its class first; a destination whose copy is the GPU's own
/// memory, or that has no copy, is not answered (counted).
fn give_sizes(
    l: &HostList,
    post: Option<&PostBuildOutput<'_>>,
    slots: u32,
    jobs: &[Job],
    descs: &[(D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC, usize, Option<u32>)],
) {
    if let Some(post) = post {
        // SAFETY: an open list; `record_jobs` already ended the build passes
        // on this list with a UAV barrier. Transition only `post.gpu()` to
        // COPY_SOURCE so any READBACK buffer remains permanently in COPY_DEST.
        unsafe {
            l.list.ResourceBarrier(&[transition(
                post.gpu(),
                D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                D3D12_RESOURCE_STATE_COPY_SOURCE,
            )]);
        }
        post.finish(&l.list, slots, |r| l.keep(r));
    }
    let mut post_barriers = PostCopyBarriers::new(uav_barrier);
    for (_, k, slot) in descs {
        let job = &jobs[*k];
        if job.posts.is_empty() {
            continue;
        }
        let (Some(post), Some(slot)) = (post, slot) else {
            // Built without ALLOW_COMPACTION, or the call's post-build buffer could not be
            // made.
            let why = if job.flags & ALLOW_COMPACTION == 0 { C_POST_UNFLAGGED } else { C_POST_NO_BUFFER };
            C[why].fetch_add(job.posts.len() as u64, Ordering::Relaxed);
            continue;
        };
        for &dest in &job.posts {
            // At a piece's address (`crate::pieces`): not memory; refused.
            if crate::pieces::holds(dest, 8) {
                crate::pieces::refused(crate::pieces::Refused::PostBuild, dest, 8);
                continue;
            }
            crate::bufobj::destination(dest as usize, 8);
            // The destination is a slot of the title's staging buffer, memory the GPU owns
            // (the write-combined heap): the size is stored there when the list has run, and
            // the slot remembers its answer for the title's own copy of it into the entry's
            // readback buffer ([`size_copied`]), which is what its CPU reads.
            if crate::regions::owned(dest as usize, 8) {
                let from = post.mapped.data as usize + 8 * *slot as usize;
                l.defer_write(dest as *mut u8, crate::queue::Written::Mapped(from), 8);
                SLOTS.lock().unwrap_or_else(|e| e.into_inner()).insert(dest, (post.mapped.clone(), from));
                continue;
            }
            let Some(copy) = crate::shadow::find(dest, 8).filter(|c| c.left(dest) >= 8 && !c.owned() && !c.uploaded())
            else {
                C[C_POST_NO_COPY].fetch_add(1, Ordering::Relaxed);
                continue;
            };
            copy.refresh(l, dest, 8, Ask::sized(Who::RtRange, 8));
            copy.gpu_writes(l, dest, 8);
            // SAFETY: an open list; both buffers live while the list holds them (`post.gpu()`
            // is in COPY_SOURCE and kept by `post.finish`).
            unsafe { l.list.CopyBufferRegion(&copy.buffer, copy.offset(dest), post.gpu(), 8 * u64::from(*slot), 8) };
            post_barriers.push(
                copy.buffer.as_raw() as usize,
                || uav_barrier_for(&copy.buffer),
                uav_barrier,
            );
            C[C_POST_GIVEN].fetch_add(1, Ordering::Relaxed);
        }
    }
    let barriers = post_barriers.as_slice();
    if !barriers.is_empty() {
        // SAFETY: an open list; every destination buffer is kept alive for the command list's
        // lifetime via its `Arc<Shadow>` in `copy.refresh` / `copy.gpu_writes`, and
        // `uav_barrier_for` borrows its raw pointer without taking ownership.
        unsafe { l.list.ResourceBarrier(barriers) };
    }
}

struct PostCopyBarriers<B> {
    inline_keys: [usize; 8],
    inline_len: usize,
    overflow_keys: Option<HashSet<usize>>,
    inline_barriers: [B; 8],
    overflow_barriers: Vec<B>,
}

impl<B> PostCopyBarriers<B> {
    fn new(mut make_empty: impl FnMut() -> B) -> Self {
        Self {
            inline_keys: [0; 8],
            inline_len: 0,
            overflow_keys: None,
            inline_barriers: std::array::from_fn(|_| make_empty()),
            overflow_barriers: Vec::new(),
        }
    }

    fn push(
        &mut self,
        key: usize,
        make_barrier: impl FnOnce() -> B,
        mut make_empty: impl FnMut() -> B,
    ) {
        if let Some(set) = self.overflow_keys.as_mut() {
            if set.insert(key) {
                self.overflow_barriers.push(make_barrier());
            }
            return;
        }
        if self.inline_keys[..self.inline_len].contains(&key) {
            return;
        }
        if self.inline_len < self.inline_keys.len() {
            self.inline_keys[self.inline_len] = key;
            self.inline_barriers[self.inline_len] = make_barrier();
            self.inline_len += 1;
            return;
        }
        let mut keys = HashSet::with_capacity(16);
        let mut barriers = Vec::with_capacity(16);
        for i in 0..self.inline_len {
            keys.insert(self.inline_keys[i]);
            barriers.push(std::mem::replace(&mut self.inline_barriers[i], make_empty()));
        }
        keys.insert(key);
        barriers.push(make_barrier());
        self.overflow_keys = Some(keys);
        self.overflow_barriers = barriers;
    }

    fn as_slice(&self) -> &[B] {
        if self.overflow_keys.is_some() {
            &self.overflow_barriers
        } else {
            &self.inline_barriers[..self.inline_len]
        }
    }
}

/// Thread groups a pass of ours dispatches at most in x; its threads step by the threads
/// dispatched (D3D12's limit is 65535).
const MOST_GROUPS: u32 = 65535;

// Non-striding passes: header() and describe() validate both prebuild and recording.
fn decode_groups(triangles: u32) -> Result<u32, Refusal> {
    dispatch_groups(triangles.div_ceil(2))
}

fn dispatch_groups(threads: u32) -> Result<u32, Refusal> {
    let groups = threads.div_ceil(64);
    (groups <= MOST_GROUPS).then_some(groups).ok_or(Refusal::DispatchLimit)
}

/// The instance counts the title asked top-level sizes for ([`prebuild`]): the host's size to
/// the largest count answered with it. The title sizes a top level's memory once, by a
/// prebuild of its capacity (`xmem_bvh_tlas_prebuild`), and builds any count up to that there.
static TOP_ASKS: Mutex<BTreeMap<u64, u32>> = Mutex::new(BTreeMap::new());

fn top_asks() -> std::sync::MutexGuard<'static, BTreeMap<u64, u32>> {
    TOP_ASKS.lock().unwrap_or_else(|e| e.into_inner())
}

/// The top levels' instance arrays by the structure's name, from its first build until the
/// title gives the memory at that name back ([`arrays_end`]). Taken with no other lock of this
/// module held but the pool's inside it.
static ARRAYS: Mutex<BTreeMap<u64, Arc<Range>>> = Mutex::new(BTreeMap::new());

fn arrays() -> std::sync::MutexGuard<'static, BTreeMap<u64, Arc<Range>>> {
    ARRAYS.lock().unwrap_or_else(|e| e.into_inner())
}

/// The title gives `len` bytes of structure memory at `at` back: the instance arrays of the
/// top levels named there go (a list or record that holds one keeps it until it is reset or
/// replaced).
fn arrays_end(at: u64, len: u64) {
    let ended: Vec<Arc<Range>> = {
        let mut a = arrays();
        let names: Vec<u64> = a.range(at..at + len.max(1)).map(|(&n, _)| n).collect();
        names.into_iter().filter_map(|n| a.remove(&n)).collect()
    };
    drop(ended);
}

/// The range of top-level `job`'s instance array: one for the structure's name, at one place
/// from its first build on. The structure is built in place at its name, so a list recorded
/// before a build and run after it traces the new structure: the array it bound when it was
/// recorded ([`structure`]) must be the one that build writes, in the same list order. So the
/// array is made for every count the title can build there: the largest count it asked a
/// top-level size for that fits the range it gave the structure ([`TOP_ASKS`]: its capacity),
/// and no less than this build's. A build of more instances than the array holds gets a new
/// one at another place (counted: must be 0; a list recorded before then reads the old one,
/// which is short of the new structure's instances). `None` when the pool has no room
/// (counted): only an empty top level can still build.
fn instance_array(job: &Job) -> Option<Arc<Range>> {
    let len = u64::from(job.count) * 4;
    if let Some(r) = arrays().get(&job.dest).filter(|r| r.len >= len) {
        return Some(r.clone());
    }
    // with_recording holds list.state. Only use the pre-lock grant, never enter the title here.
    let capacity = instance_capacity(&top_asks(), job.instance_grant, job.count);
    let made = allocate(u64::from(capacity) * 4, 0, true)?;
    if arrays().insert(job.dest, made.clone()).is_some() {
        POS[X_ARRAYS_MOVED].fetch_add(1, Ordering::Relaxed);
    }
    Some(made)
}

fn instance_capacity(asks: &BTreeMap<u64, u32>, grant: u64, count: u32) -> u32 {
    asks.range(..=grant).map(|(_, &n)| n).max().unwrap_or(0).max(count)
}

fn pool_write_barrier(written: &mut HashSet<u64>, at: u64) -> bool {
    if written.insert(at) {
        return false;
    }
    written.clear();
    written.insert(at);
    true
}

fn copy_view(address: u64) -> (u64, u32) {
    (address & !15, (address & 15) as u32)
}

/// Records [`TRIANGLES`] for each bottom level of `writes` (its job in `jobs`, its range):
/// one dispatch a geometry, from the geometry descriptions as the build takes them (the
/// decoded indices and positions in place of the console's formats).
fn write_copies(copies: &Copies, l: &HostList, jobs: &[Job], writes: &[(usize, Arc<Range>)]) {
    l.used_pipeline("[layer: position copies]");
    crate::cardzones::own(l, "layer: position copies for the builds");
    copies.triangles.bind(l);
    // Live Range allocations are disjoint, but an in-place update can reuse the same
    // allocation. Build barriers come after these dispatches and cannot order them.
    let mut written = HashSet::new();
    for (k, range) in writes {
        if writes.len() > 1 && pool_write_barrier(&mut written, range.at) {
            // SAFETY: the pool is live, and the next dispatch overwrites an earlier range.
            unsafe { l.list.ResourceBarrier(&[uav_barrier_for(&copies._pool)]) };
        }
        let job = &jobs[*k];
        let geometries = job.geometries.len() as u32;
        let mut first = 0u32;
        for (g, d) in job.geometries.iter().enumerate() {
            let triangles = triangles_of(d);
            // SAFETY: triangle descriptions (`geometry` makes only those).
            let t = unsafe { d.Anonymous.Triangles };
            let index_size = match t.IndexFormat {
                DXGI_FORMAT_R16_UINT => 2,
                DXGI_FORMAT_R32_UINT => 4,
                _ => 0,
            };
            // (a view nothing reads, where a geometry has no such buffer: the vertices', or the
            // pool's)
            let any = if t.VertexBuffer.StartAddress != 0 { t.VertexBuffer.StartAddress } else { copies.gpu };
            let (vb, vbias) = copy_view(any);
            let (ib, ibias) = copy_view(if index_size != 0 && t.IndexBuffer != 0 { t.IndexBuffer } else { any });
            let (tf, tbias) = copy_view(if t.Transform3x4 != 0 { t.Transform3x4 } else { any });
            let groups = triangles.div_ceil(64).clamp(1, MOST_GROUPS);
            let constants = [
                triangles,
                first,
                g as u32,
                geometries,
                t.VertexFormat.0 as u32,
                t.VertexBuffer.StrideInBytes as u32,
                t.VertexCount,
                vbias,
                index_size,
                ibias,
                u32::from(t.Transform3x4 != 0),
                tbias,
                groups * 64,
                0,
                0,
                0,
            ];
            // SAFETY: an open list; the inputs live while the list holds them (their copies, the
            // call's decode buffer), the pool as long as the process.
            unsafe {
                l.list.SetComputeRoot32BitConstants(0, constants.len() as u32, constants.as_ptr().cast(), 0);
                l.list.SetComputeRootShaderResourceView(1, vb);
                l.list.SetComputeRootShaderResourceView(2, ib);
                l.list.SetComputeRootShaderResourceView(3, tf);
                l.list.SetComputeRootUnorderedAccessView(4, copies.gpu + range.at);
                l.list.Dispatch(groups, 1, 1);
            }
            first += triangles;
        }
        l.hold(Box::new(range.clone()));
        POS[X_WRITTEN].fetch_add(1, Ordering::Relaxed);
        POS[X_TRIANGLES].fetch_add(u64::from(first), Ordering::Relaxed);
    }
}

/// Counts (diagnostics) the instances of a top-level build (`described`, as the call read them)
/// whose bottom level has a copy, and those whose bottom level has a host structure without
/// one, by the instance pass's table of (title, host) pairs and the copies' offsets beside it;
/// and those that name no host structure at an address whose structure ended with its memory
/// ([`ENDED`]).
#[cfg(feature = "diagnostics")]
fn count_instances(described: &[[u32; 16]], table: &[u64], offsets: &[u32]) {
    let (mut with, mut without) = (0u64, 0u64);
    let mut unnamed: Vec<u64> = Vec::new();
    for d in described {
        let bottom = u64::from(d[14]) | u64::from(d[15]) << 32;
        if bottom == 0 {
            continue;
        }
        // (the table's title addresses are sorted, as the pass searches them)
        let (mut lo, mut hi) = (0, offsets.len());
        while lo < hi {
            let mid = (lo + hi) / 2;
            if table[2 * mid] < bottom {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        if lo < offsets.len() && table[2 * lo] == bottom {
            if offsets[lo] != NONE {
                with += 1;
            } else {
                without += 1;
            }
        } else {
            unnamed.push(bottom);
        }
    }
    POS[X_WITH].fetch_add(with, Ordering::Relaxed);
    POS[X_WITHOUT].fetch_add(without, Ordering::Relaxed);
    if !unnamed.is_empty() {
        let n = self::with(&ENDED, |e| unnamed.iter().filter(|a| e.contains_key(a)).count());
        C[C_NAMED_ENDED].fetch_add(n as u64, Ordering::Relaxed);
    }
}

#[inline]
fn ranges_overlap((a0, a1): (u64, u64), (b0, b1): (u64, u64)) -> bool {
    a0 < b1 && b0 < a1
}

/// Returns `true` when the batch is full or the next build overlaps a scratch or
/// destination interval written since the previous UAV barrier, resetting the active sets to this
/// build so callers emit a `uav_barrier()` before recording it.
fn batch_needs_barrier(
    active_scratch: &mut Vec<(u64, u64)>,
    active_dest: &mut Vec<(u64, u64)>,
    ends: &mut (u64, u64),
    scratch: (u64, u64),
    dest: (u64, u64),
    full: bool,
) -> bool {
    // A forward range cannot overlap. For out-of-order builds the
    // maximum is only a rejection test: keep every interval until reset.
    let overlaps = full
        || (scratch.0 < ends.0 && active_scratch.iter().any(|&r| ranges_overlap(scratch, r)))
        || (dest.0 < ends.1 && active_dest.iter().any(|&r| ranges_overlap(dest, r)));
    if overlaps {
        active_scratch.clear();
        active_dest.clear();
        *ends = (0, 0);
    }
    ends.0 = ends.0.max(scratch.1);
    ends.1 = ends.1.max(dest.1);
    active_scratch.push(scratch);
    active_dest.push(dest);
    overlaps
}

/// Checks whether an existing structure `(top, updatable, build_flags, geom_sig)` can legally be
/// updated in place with `PERFORM_UPDATE` (`flags` and `geom_sig`).
///
/// D3D12 and Vulkan (`VK_BUILD_ACCELERATION_STRUCTURE_MODE_UPDATE_KHR`, including
/// `VUID-vkCmdBuildAccelerationStructuresKHR-primitiveCount-03769`) require the non-update build
/// flags, level, geometry count/types/flags/formats/counts, transform presence, and primitive or
/// instance counts to match the original build.
#[inline]
fn update_compatible(existing: (bool, bool, u32, u64), top: bool, flags: u32, geom_sig: u64) -> bool {
    existing.0 == top && existing.1 && existing.2 == (flags & !0x20) && existing.3 == geom_sig
}

/// Whether a structure built with `flags` may be updated in place later: structures built from
/// sanitized quantised positions (`POSITIONS`) decide their active triangle set dynamically on
/// the GPU and must never be updated with `PERFORM_UPDATE` (larpcity-neo 46b4dc1e).
#[inline]
fn built_updatable(flags: u32, sanitized_positions: bool) -> bool {
    flags & ALLOW_UPDATE != 0 && !sanitized_positions
}

// The host descriptor has already lost packed-vs-plain and winding information.
fn build_signature(job: &Job, geometries: &[D3D12_RAYTRACING_GEOMETRY_DESC]) -> u64 {
    use std::hash::{Hash, Hasher};
    let signature = geom_signature(job.top, job.count, geometries);
    if job.decodes.is_empty() {
        return signature;
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    signature.hash(&mut h);
    for &(geometry, _, _, swap, _) in &job.decodes {
        (geometry, swap).hash(&mut h);
    }
    h.finish()
}

#[derive(Clone, Copy)]
struct BuildSource {
    layout: (bool, bool, u32, u64),
    bytes: u64,
    gpu: u64,
}

impl From<&Structure> for BuildSource {
    fn from(s: &Structure) -> Self {
        Self { layout: (s.top, s.updatable, s.build_flags, s.geom_sig), bytes: s.size, gpu: s.gpu }
    }
}

impl BuildSource {
    fn can_update(self, top: bool, flags: u32, sig: u64, gpu: u64) -> bool {
        flags & 0x20 != 0 && self.gpu == gpu && update_compatible(self.layout, top, flags, sig)
    }
}

struct BuildPlan {
    flags: u32,
    source: u64,
    bytes: u64,
}

impl BuildPlan {
    fn updating(&self) -> bool {
        self.flags & 0x20 != 0
    }

    /// A matching layout permits an update, but only this immutable cache carries its index values.
    fn install_cached_indices<R>(
        &self,
        snapshot: &Arc<Kept<R>>,
        standing: Option<&Arc<Kept<R>>>,
        geometries: &mut [D3D12_RAYTRACING_GEOMETRY_DESC],
    ) -> bool {
        if !self.updating() || !standing.is_some_and(|s| Arc::ptr_eq(s, snapshot)) {
            return false;
        }
        for &(g, at, ..) in &snapshot.at {
            geometries[g].Anonymous.Triangles.IndexBuffer = at;
        }
        true
    }

    fn scratch_bytes(
        &self,
        info: &D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO,
        scratch: Option<(u64, u64)>,
        refuse: impl FnOnce(),
    ) -> Option<u64> {
        let bytes = if self.updating() { info.UpdateScratchDataSizeInBytes } else { info.ScratchDataSizeInBytes };
        if scratch.is_some_and(|(_, range)| bytes > range) {
            refuse();
            return None;
        }
        Some(bytes)
    }
}

/// Select under the map lock. Retake the lock after acquiring a larger span. One attempt per
/// job bounds concurrent changes even if allocating a post-build slot or decoding also retries.
fn lock_for_span<G>(
    mut select: impl FnMut() -> (G, BuildPlan),
    span: Option<u64>,
    range: Option<u64>,
    may_grow: &mut bool,
    grow: impl FnOnce(u64) -> bool,
) -> Option<(G, BuildPlan)> {
    let (guard, plan) = select();
    if *may_grow && span.is_some_and(|bytes| plan.bytes > bytes) && range.is_some_and(|bytes| plan.bytes <= bytes) {
        drop(guard);
        *may_grow = false;
        return grow(plan.bytes).then(select);
    }
    Some((guard, plan))
}

/// The command mode and destination extent for the source currently at this address.
fn plan_build(current: Option<BuildSource>, top: bool, flags: u32, sig: u64, gpu: u64, full: u64) -> BuildPlan {
    match current {
        Some(s) if s.can_update(top, flags, sig, gpu) => BuildPlan { flags, source: gpu, bytes: s.bytes },
        _ => BuildPlan { flags: flags & !0x20, source: 0, bytes: full },
    }
}

/// The most bytes a build may write at its destination: the span taken for it in a reserved
/// block (`span`) and the range the title gave the destination (`range`, a build into a block),
/// whichever is smaller. Neither (a rehydrate's): not limited here, its lease's size is.
#[inline]
fn build_room(span: Option<u64>, range: Option<u64>) -> u64 {
    span.unwrap_or(u64::MAX).min(range.unwrap_or(u64::MAX))
}

/// Can the job take a cached update source before the batch records? A preceding build at
/// this destination supersedes the snapshot. The GPU address must equal the title destination:
/// a slab lease can map that same title address to different host storage.
fn standing(job: &Job, earlier: &[Job], source: BuildSource) -> bool {
    job.positions.is_empty()
        && source.can_update(job.top, job.flags, job.geom_sig, job.dest)
        && !earlier.iter().any(|j| j.dest == job.dest)
}

/// Whether a build with `flags` writes its compacted size (D3D12 post-build information) into
/// a qword of the call's [`PostBuild`]: built with `ALLOW_COMPACTION`, and, for an update
/// (`standing`: whether the structure it updates may still be compacted), only while that
/// structure may be compacted, whose copy reads its newest size ([`Structure::compacted_size`]),
/// or where the title asks (or when `CINDER_OPT_RT_UPDATE_CACHE` is disabled).
fn takes_size_with(flags: u32, standing: Option<bool>, asked: bool, cache_enabled: bool) -> bool {
    flags & ALLOW_COMPACTION != 0 && (!cache_enabled || standing.unwrap_or(true) || asked)
}

#[cfg_attr(not(test), allow(dead_code))]
fn takes_size(flags: u32, standing: Option<bool>, asked: bool) -> bool {
    takes_size_with(flags, standing, asked, true)
}

/// Stable signature of an RT structure's geometry/instance layout for validating in-place
/// `PERFORM_UPDATE` compatibility.
fn geom_signature(top: bool, count: u32, geometries: &[D3D12_RAYTRACING_GEOMETRY_DESC]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    top.hash(&mut h);
    count.hash(&mut h);
    if !top {
        geometries.len().hash(&mut h);
        for d in geometries {
            d.Type.0.hash(&mut h);
            d.Flags.0.hash(&mut h);
            if d.Type == D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES {
                // SAFETY: `d.Type` is `D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES`.
                let t = unsafe { d.Anonymous.Triangles };
                t.VertexFormat.0.hash(&mut h);
                t.VertexCount.hash(&mut h);
                t.IndexFormat.0.hash(&mut h);
                t.IndexCount.hash(&mut h);
                (t.Transform3x4 != 0).hash(&mut h);
            } else if d.Type == D3D12_RAYTRACING_GEOMETRY_TYPE_PROCEDURAL_PRIMITIVE_AABBS {
                // SAFETY: `d.Type` is `D3D12_RAYTRACING_GEOMETRY_TYPE_PROCEDURAL_PRIMITIVE_AABBS`.
                let a = unsafe { d.Anonymous.AABBs };
                a.AABBCount.hash(&mut h);
            }
        }
    }
    h.finish()
}

fn uav_barrier() -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER { pResource: std::mem::ManuallyDrop::new(None) }),
        },
    }
}

fn uav_barrier_for(resource: &ID3D12Resource) -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER {
                // SAFETY: borrowed pointer; barrier does not release it (same as host::transition).
                pResource: unsafe { std::mem::transmute_copy(resource) },
            }),
        },
    }
}

/// Deduplicated resources that need a UAV barrier ahead of
/// `CopyRaytracingAccelerationStructure` and its accompanying positions-pool
/// copy dispatch in [`copied`] (larp #5484): always `from`, `dest` when distinct
/// from `from` (ordering against prior reads/writes to a reused destination
/// buffer on the same list), and `pool` when the positions copy dispatch runs.
fn pre_copy_uav_targets<T: Copy + Eq>(from: T, dest: T, pool: Option<T>) -> ([T; 3], usize) {
    let mut out = [from; 3];
    let mut len = 1;
    if dest != from {
        out[len] = dest;
        len += 1;
    }
    if let Some(p) = pool
        && !out[..len].contains(&p)
    {
        out[len] = p;
        len += 1;
    }
    (out, len)
}

// ---- our passes ----

/// A compute pass of ours.
struct Pass {
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
}

impl Pass {
    fn bind(&self, l: &HostList) {
        // SAFETY: an open list; the objects live as long as the process.
        unsafe {
            l.list.SetComputeRootSignature(&self.root);
            l.list.SetPipelineState(&self.pso);
        }
    }
}

/// Root parameters: `constants` constants at b0, then root SRVs and UAVs from register 0 each.
struct RootShape {
    constants: u32,
    srvs: u32,
    uavs: u32,
}

const DECODE_ROOT: RootShape = RootShape { constants: 5, srvs: 1, uavs: 1 };
const POSITIONS_ROOT: RootShape = RootShape { constants: 4, srvs: 1, uavs: 1 };
/// [`INSTANCES`]: the copies' offsets beside the table (t2), the instance array (u2).
const INSTANCES_ROOT: RootShape = RootShape { constants: 4, srvs: 3, uavs: 3 };
const TRIANGLES_ROOT: RootShape = RootShape { constants: 16, srvs: 3, uavs: 1 };
const COPY_ROOT: RootShape = RootShape { constants: 4, srvs: 0, uavs: 1 };

/// One of our passes, `source` compiled for a root signature of `shape`.
fn pass(device: &ID3D12Device, what: &str, source: &str, shape: &RootShape) -> Option<Pass> {
    let mut code: Option<ID3DBlob> = None;
    let mut errors: Option<ID3DBlob> = None;
    // SAFETY: the source and names live through the call; out pointers ours.
    let compiled = unsafe {
        D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            PCSTR::null(),
            None,
            None,
            s!("main"),
            s!("cs_5_1"),
            0,
            0,
            &mut code,
            Some(&mut errors),
        )
    };
    if compiled.is_err() {
        let text = errors.map(|e| {
            // SAFETY: the blob's own bytes.
            let b = unsafe { std::slice::from_raw_parts(e.GetBufferPointer().cast::<u8>(), e.GetBufferSize()) };
            String::from_utf8_lossy(b).into_owned()
        });
        tracing::warn!(what, errors = text.unwrap_or_default(), "host ray tracing: a pass of ours does not compile");
        return None;
    }
    let code = code?;
    let mut params = vec![crate::host::root_param_constants(0, shape.constants)];
    params.extend((0..shape.srvs).map(|r| crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, r)));
    params.extend((0..shape.uavs).map(|r| crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, r)));
    let root = crate::host::root_signature_from_params(device, &params).ok()?;
    // SAFETY: the blob's own bytes; the root signature outlives the call.
    let pso = unsafe {
        let bytes = std::slice::from_raw_parts(code.GetBufferPointer().cast::<u8>(), code.GetBufferSize());
        device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::transmute_copy(&root),
            CS: D3D12_SHADER_BYTECODE { pShaderBytecode: bytes.as_ptr().cast(), BytecodeLength: bytes.len() },
            ..Default::default()
        })
    };
    match pso {
        Ok(pso) => Some(Pass { root, pso }),
        Err(e) => {
            tracing::warn!(what, error = %e, "host ray tracing: a pass of ours has no pipeline");
            None
        }
    }
}

/// The bytes [`DECODE`] writes for `triangles` triangles, on 256 bytes: 12 a pair.
fn decoded_indices(triangles: u32) -> u64 {
    (u64::from(triangles.div_ceil(2)) * 12).next_multiple_of(256)
}

/// The console's packed index buffer (DXGI format 53) as 16-bit
/// indices (R16_UINT, what the title's prebuilds are told; an index is one of the buffer's
/// 16-bit values), in triangle order, one pair of triangles a thread: the pair's six indices are
/// three whole dwords at 12 bytes a pair, so no two threads write one dword (a store to a
/// `RWByteAddressBuffer` is of dwords). The last pair of an odd count has a second triangle of
/// 0 0 0, past the build's index count. At `bias` bytes into t0: a 12-byte header (dword 0 bits
/// 16:0 the block records, dword 1 the triangle dwords), the 16-byte block records, a dword per
/// triangle (corners in bits 6:0, 13:7, 20:14, block in 31:21), then the 16-bit indices; a
/// block's base in indices is its record's dword 0 bit 14 << 16 | dword 1 bits 15:0. A triangle
/// past the triangle dwords is 0 0 0. `swap`: corners 0 and 2 change places (the geometry's
/// stride bit 15).
const DECODE: &str = r"
cbuffer C : register(b0) { uint triangles; uint swap; uint bias; uint vertex_count; uint ib_bytes; };
ByteAddressBuffer ib : register(t0);
RWByteAddressBuffer outb : register(u0);
uint u16at(uint o) {
    uint a = bias + o;
    uint w = ib.Load(a & ~3u);
    return (w >> ((a & 2u) * 8u)) & 0xFFFFu;
}
uint3 corners(uint t, uint first, uint words, uint blocks, uint at) {
    if (t >= triangles || t >= words) return uint3(0u, 0u, 0u);
    uint tri = ib.Load(bias + first + 4u * t);
    uint id = tri >> 21;
    if (id >= blocks) return uint3(0u, 0u, 0u);
    uint2 rec = ib.Load2(bias + 12u + 16u * id);
    uint base = (((rec.x >> 14) & 1u) << 16) | (rec.y & 0xFFFFu);
    uint c0 = tri & 0x7Fu;
    uint c1 = (tri >> 7) & 0x7Fu;
    uint c2 = (tri >> 14) & 0x7Fu;
    if (swap != 0u) { uint c = c0; c0 = c2; c2 = c; }
    uint max_c = max(c0, max(c1, c2));
    uint max_off = 2u * (base + max_c);
    uint stream_bytes = ib_bytes - at;
    if (stream_bytes < 4u || (max_off & ~3u) > stream_bytes - 4u) return uint3(0u, 0u, 0u);
    uint3 v = uint3(u16at(at + 2u * (base + c0)), u16at(at + 2u * (base + c1)), u16at(at + 2u * (base + c2)));
    if (v.x >= vertex_count || v.y >= vertex_count || v.z >= vertex_count) {
        return uint3(0u, 0u, 0u);
    }
    return v;
}
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint p = id.x;
    if (2u * p >= triangles) return;
    uint blocks = ib.Load(bias) & 0x1FFFFu;
    uint words = ib.Load(bias + 4u);
    uint first = 12u + 16u * blocks;
    if (vertex_count == 0u || first > ib_bytes || words > ((ib_bytes - first) >> 2)) {
        outb.Store3(12u * p, uint3(0u, 0u, 0u));
        return;
    }
    uint at = first + 4u * words;
    uint3 a = corners(2u * p, first, words, blocks, at);
    uint3 b = corners(2u * p + 1u, first, words, blocks, at);
    outb.Store3(12u * p, uint3(a.x | (a.y << 16), a.z | (b.x << 16), b.y | (b.z << 16)));
}
";

/// Bytes of vertex format 16's header before the vertex buffer ([`POSITIONS`]).
const HEADER: u64 = 32;

/// [`POSITIONS`] on the CPU, for the report: one vertex (dwords `d0`, `d1`) with its geometry's
/// header (8 dwords).
#[cfg(feature = "diagnostics")]
fn quantised(header: &[u32; 8], d0: u32, d1: u32) -> [f64; 3] {
    let q = [d0 >> 8, ((d1 & 0xFFFF) << 8) | (d0 & 0xFF), d1 >> 16];
    let p: [f32; 3] = std::array::from_fn(|i| q[i] as f32 * f32::from_bits(header[4 + i]) + f32::from_bits(header[i]));
    let p = p.map(f64::from);
    match header[3] {
        0 => [p[2], p[1], p[0]],
        1 => [p[1], p[2], p[0]],
        _ => p,
    }
}

/// The console's vertex format 16, a quantised position of 8 bytes, as the console's builder
/// decodes it (`LeafRehydration` block 404), written as R32G32B32_FLOAT
/// for every vertex of a geometry, one vertex a thread. [`HEADER`] bytes before the vertex
/// buffer (at `bias` bytes into t0): the offset (3 floats) and a mode dword, then the scale (3
/// floats) at -16. A vertex is two dwords d0, d1 at the stride's step: a = d0 bits 31:8, b = d1
/// bits 15:0 << 8 | d0 bits 7:0, c = d1 bits 31:16, as unsigned integers;
/// p = (a, b, c) * scale + offset per component. The mode orders p's components as x, y, z:
/// 0 (p2, p1, p0), 1 (p1, p2, p0), any other (p0, p1, p2).
const POSITIONS: &str = r"
cbuffer C : register(b0) { uint vertices; uint stride; uint bias; uint unused; };
ByteAddressBuffer vb : register(t0);
RWByteAddressBuffer outb : register(u0);
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint v = id.x;
    if (v >= vertices) return;
    uint4 head = vb.Load4(bias);
    float3 offset = asfloat(head.xyz);
    float3 scale = asfloat(vb.Load3(bias + 16u));
    uint2 d = vb.Load2(bias + 32u + stride * v);
    float3 q = float3(float(d.x >> 8), float(((d.y & 0xFFFFu) << 8) | (d.x & 0xFFu)), float(d.y >> 16));
    float3 p = q * scale + offset;
    float3 o = head.w == 0u ? p.zyx : (head.w == 1u ? p.yzx : p);
    uint3 u = asuint(o);
    uint3 m = u & 0x7FFFFFFFu;
    // Map NaN, +/-Inf, or |coord| > 1e10 (0x501502F9) to quiet NaN (DXR inactive triangle).
    if (m.x > 0x501502F9u || m.y > 0x501502F9u || m.z > 0x501502F9u) {
        u = uint3(0x7FC00000u, 0x7FC00000u, 0x7FC00000u);
    }
    outb.Store3(12u * v, u);
}
";

/// The title's instance descriptions (64 bytes, the bottom level's title address at +56) with
/// that address replaced by its host structure's, found in the table of (title, host) pairs
/// sorted by title address, and with the flags byte (+55) cut to the four D3D12 instance flags
/// (the title's `rt_instance_flags_to_d3d12` can set 0xC0 there, which is no D3D12 flag). An instance whose structure is not there gets mask 0 and no
/// structure (it stays in its place, so instance indices do not move), and is counted.
///
/// Beside the table, a dword an entry (t2), the pool
/// offset of the entry's copy or [`NONE`]; instance i's goes to dword i of the instance array
/// (u2), [`NONE`] for an instance that names no bottom level or one with no host structure.
const INSTANCES: &str = r"
cbuffer C : register(b0) { uint count; uint entries; uint bias; uint unused; };
ByteAddressBuffer src : register(t0);
ByteAddressBuffer table : register(t1);
RWByteAddressBuffer outb : register(u0);
RWByteAddressBuffer misses : register(u1);
ByteAddressBuffer copies : register(t2);
RWByteAddressBuffer arrayb : register(u2);
bool before(uint2 a, uint2 b) { return a.y < b.y || (a.y == b.y && a.x < b.x); }
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint i = id.x;
    if (i >= count) return;
    uint at = bias + 64u * i;
    uint4 d0 = src.Load4(at);
    uint4 d1 = src.Load4(at + 16u);
    uint4 d2 = src.Load4(at + 32u);
    uint4 d3 = src.Load4(at + 48u);
    // Of the flags byte only the four D3D12 instance flags: the title's can hold 0xC0.
    d3.y &= 0x0FFFFFFFu;
    uint2 blas = d3.zw;
    uint copy = 4294967295u;
    if (blas.x != 0u || blas.y != 0u) {
        uint lo = 0u;
        uint hi = entries;
        while (lo < hi) {
            uint mid = (lo + hi) / 2u;
            if (before(table.Load2(16u * mid), blas)) lo = mid + 1u; else hi = mid;
        }
        bool found = false;
        if (lo < entries) {
            uint2 k = table.Load2(16u * lo);
            found = k.x == blas.x && k.y == blas.y;
        }
        if (found) {
            d3.zw = table.Load2(16u * lo + 8u);
            copy = copies.Load(4u * lo);
        } else {
            d3.x &= 0x00FFFFFFu;
            d3.zw = uint2(0u, 0u);
            uint was;
            misses.InterlockedAdd(0, 1u, was);
        }
    }
    outb.Store4(64u * i, d0);
    outb.Store4(64u * i + 16u, d1);
    outb.Store4(64u * i + 32u, d2);
    outb.Store4(64u * i + 48u, d3);
    arrayb.Store(4u * i, copy);
}
";

/// A bottom level's copy of its triangles' positions ([`Range`]), one geometry a dispatch,
/// from the inputs its build reads: vertices at `vbias` bytes into t0 (stride, count, the DXGI
/// format the build takes: the decoded format 16 is R32G32B32_FLOAT), indices at `ibias` into
/// t1 (2 or 4 bytes; 0: none, the vertices in threes), the Transform3x4 at `tbias` into t2
/// (when `transform`), into u0 from the range's start. A vertex is decoded as D3D12 reads it:
/// UNORM n / (2^b - 1), SNORM max(n / (2^(b-1) - 1), -1), a two-component format's z 0, a
/// fourth component not read. An index past the vertices reads the last vertex (a root view
/// has no bounds). Thread 0 writes the geometry's dword of the header (and the first
/// geometry's the count, the last's the total); the threads step by `threads`.
const TRIANGLES: &str = r"
cbuffer C : register(b0) {
    uint triangles; uint first; uint geometry; uint geometries;
    uint format; uint stride; uint vertices; uint vbias;
    uint index_size; uint ibias; uint transform; uint tbias;
    uint threads; uint unused0; uint unused1; uint unused2;
};
ByteAddressBuffer vb : register(t0);
ByteAddressBuffer ib : register(t1);
ByteAddressBuffer tf : register(t2);
RWByteAddressBuffer outb : register(u0);
uint byte_at(uint a) { return (vb.Load(a & ~3u) >> ((a & 3u) * 8u)) & 0xFFu; }
uint half_at(uint a) { return (vb.Load(a & ~3u) >> ((a & 2u) * 8u)) & 0xFFFFu; }
float unorm16(uint h) { return float(h) / 65535.0; }
float snorm16(uint h) { return max(float(asint(h << 16u) >> 16) / 32767.0, -1.0); }
float unorm8(uint b) { return float(b) / 255.0; }
float snorm8(uint b) { return max(float(asint(b << 24u) >> 24) / 127.0, -1.0); }
float3 vertex(uint v) {
    uint a = vbias + stride * min(v, vertices - 1u);
    if (format == 6u) return asfloat(vb.Load3(a));
    if (format == 10u) return f16tof32(uint3(half_at(a), half_at(a + 2u), half_at(a + 4u)));
    if (format == 34u) return float3(f16tof32(uint2(half_at(a), half_at(a + 2u))), 0.0);
    if (format == 13u) return float3(snorm16(half_at(a)), snorm16(half_at(a + 2u)), snorm16(half_at(a + 4u)));
    if (format == 37u) return float3(snorm16(half_at(a)), snorm16(half_at(a + 2u)), 0.0);
    if (format == 11u) return float3(unorm16(half_at(a)), unorm16(half_at(a + 2u)), unorm16(half_at(a + 4u)));
    if (format == 35u) return float3(unorm16(half_at(a)), unorm16(half_at(a + 2u)), 0.0);
    if (format == 24u) {
        uint w = vb.Load(a);
        return float3(float(w & 0x3FFu), float((w >> 10) & 0x3FFu), float((w >> 20) & 0x3FFu)) / 1023.0;
    }
    if (format == 28u) return float3(unorm8(byte_at(a)), unorm8(byte_at(a + 1u)), unorm8(byte_at(a + 2u)));
    if (format == 31u) return float3(snorm8(byte_at(a)), snorm8(byte_at(a + 1u)), snorm8(byte_at(a + 2u)));
    if (format == 49u) return float3(unorm8(byte_at(a)), unorm8(byte_at(a + 1u)), 0.0);
    if (format == 51u) return float3(snorm8(byte_at(a)), snorm8(byte_at(a + 1u)), 0.0);
    return float3(0.0, 0.0, 0.0);
}
uint index_of(uint k) {
    if (index_size == 0u) return k;
    if (index_size == 2u) {
        uint a = ibias + 2u * k;
        return (ib.Load(a & ~3u) >> ((a & 2u) * 8u)) & 0xFFFFu;
    }
    return ib.Load(ibias + 4u * k);
}
float3 placed(float3 p, float4 r0, float4 r1, float4 r2) {
    if (transform == 0u) return p;
    return float3(dot(r0.xyz, p) + r0.w, dot(r1.xyz, p) + r1.w, dot(r2.xyz, p) + r2.w);
}
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (id.x == 0u) {
        if (geometry == 0u) outb.Store(0u, geometries);
        outb.Store(4u + 4u * geometry, first);
        if (geometry + 1u == geometries) outb.Store(8u + 4u * geometry, first + triangles);
    }
    float4 r0 = float4(0.0, 0.0, 0.0, 0.0);
    float4 r1 = float4(0.0, 0.0, 0.0, 0.0);
    float4 r2 = float4(0.0, 0.0, 0.0, 0.0);
    if (transform != 0u && id.x < triangles) {
        r0 = asfloat(tf.Load4(tbias));
        r1 = asfloat(tf.Load4(tbias + 16u));
        r2 = asfloat(tf.Load4(tbias + 32u));
    }
    uint area = 4u * (geometries + 2u);
    for (uint t = id.x; t < triangles; t += threads) {
        float3 p0 = placed(vertex(index_of(3u * t)), r0, r1, r2);
        float3 p1 = placed(vertex(index_of(3u * t + 1u)), r0, r1, r2);
        float3 p2 = placed(vertex(index_of(3u * t + 2u)), r0, r1, r2);
        uint at = area + 36u * (first + t);
        outb.Store3(at, asuint(p0));
        outb.Store3(at + 12u, asuint(p1));
        outb.Store3(at + 24u, asuint(p2));
    }
}
";

/// A range of the pool copied to another: `quads` 16-byte units from byte `source` to byte
/// `dest` of u0, the threads stepping by `threads`.
///
/// Uses `RWStructuredBuffer<uint>` (like `indirect.rs` and `host.rs`) instead of
/// `RWByteAddressBuffer::Load4`: Wine's builtin `d3dcompiler_47` (vkd3d-shader) does not
/// implement `Load4` on `RWByteAddressBuffer`, which otherwise fails compilation and disables
/// host ray tracing on Linux/Proton unless native Microsoft `d3dcompiler_47.dll` is installed.
const COPY: &str = r"
cbuffer C : register(b0) { uint source; uint dest; uint quads; uint threads; };
RWStructuredBuffer<uint> pool : register(u0);
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint s = source >> 2;
    uint d = dest >> 2;
    for (uint q = id.x; q < quads; q += threads) {
        uint off = 4u * q;
        pool[d + off]      = pool[s + off];
        pool[d + off + 1u] = pool[s + off + 1u];
        pool[d + off + 2u] = pool[s + off + 2u];
        pool[d + off + 3u] = pool[s + off + 3u];
    }
}
";

// ---- what the report says of the structures the committed hits' samples name ----

/// A bottom level's geometry as the host built it.
#[cfg(feature = "diagnostics")]
#[derive(Clone)]
struct Geometry {
    vertex_format: u32,
    stride: u64,
    vertices: u32,
    /// The host's (a packed buffer: R16 after the decode).
    index_format: u32,
    indices: u32,
    transform: bool,
    /// From the title's packed format 53, decoded.
    packed: bool,
    /// From the title's quantised vertex format 16, decoded.
    quantised: bool,
    opaque: bool,
    source: Source,
}

/// Where a geometry's triangles are in title memory, as its build named them: what the report
/// needs to read one triangle again.
#[cfg(feature = "diagnostics")]
#[derive(Clone, Copy)]
struct Source {
    vertices_at: u64,
    indices_at: u64,
    /// 0: none.
    transform_at: u64,
    /// The low 15 bits, as the build masks it (bit 15 is `swap`).
    stride: u64,
    vertex_format: u32,
    /// The title's: 0 none, 57 R16, 42 R32, 53 packed.
    index_format: u32,
    /// Packed indices: corners 0 and 2 change places.
    swap: bool,
    vertices: u32,
    indices: u32,
}

/// How a bottom level's host structure was last made, and its geometries.
#[cfg(feature = "diagnostics")]
struct Made {
    how: String,
    geometries: Vec<Geometry>,
}

#[cfg(feature = "diagnostics")]
static MADE: Mutex<Option<HashMap<u64, Made>>> = Mutex::new(None);
/// Title addresses whose structure ended with its memory ([`released`]) and where none was
/// made since ([`put`]): an instance that names one ([`count_instances`]) is the title naming a
/// prebuilt structure after its resource's memory was taken back.
#[cfg(feature = "diagnostics")]
static ENDED: Mutex<Option<HashMap<u64, ()>>> = Mutex::new(None);
/// Top levels by title address: the instance descriptions as each of their last
/// [`KEPT_BUILDS`] builds read them, the last first. A top level is built every frame from
/// another instance list, so a sample's instance is looked for by its ID among these. The
/// samples are the first lanes after the report before cleared them, so their build is a
/// whole report interval back: about 65 frames in one run (a report every 5 s at 13 frames a
/// second), one build of a top level a frame.
#[cfg(feature = "diagnostics")]
static TOPS: Mutex<Option<HashMap<u64, std::collections::VecDeque<Arc<Vec<[u32; 16]>>>>>> = Mutex::new(None);
#[cfg(feature = "diagnostics")]
const KEPT_BUILDS: usize = 192;
/// The top level last bound to each (program, structure view).
#[cfg(feature = "diagnostics")]
static BOUND_TOPS: Mutex<Option<HashMap<(usize, u32), u64>>> = Mutex::new(None);

/// Opaque bits of rehydrated leaves, by [`leaf_flags`]:
/// structures read, their leaves, leaves whose opaque bit is set, leaves opaque whose geometry
/// is not, leaves not opaque whose geometry is, leaves naming a geometry past the call's,
/// structures not readable, structures whose leaf arrays lie in a buffer the card owns.
#[cfg(feature = "diagnostics")]
const L_STRUCTURES: usize = 0;
#[cfg(feature = "diagnostics")]
const L_LEAVES: usize = 1;
#[cfg(feature = "diagnostics")]
const L_OPAQUE: usize = 2;
#[cfg(feature = "diagnostics")]
const L_LEAF_ONLY: usize = 3;
#[cfg(feature = "diagnostics")]
const L_GEOMETRY_ONLY: usize = 4;
#[cfg(feature = "diagnostics")]
const L_NO_GEOMETRY: usize = 5;
#[cfg(feature = "diagnostics")]
const L_UNREADABLE: usize = 6;
#[cfg(feature = "diagnostics")]
const L_TAKEN: usize = 7;
/// [`L_STRUCTURES`].. since the last report (the report takes them) and since the start.
#[cfg(feature = "diagnostics")]
static LEAVES: [[AtomicU64; 8]; 2] = [const { [const { AtomicU64::new(0) }; 8] }; 2];
/// One line for each of the first [`MISMATCHED_KEPT`] structures with a leaf whose opaque bit
/// differs from its geometry's flag, and how many of them the report has said.
#[cfg(feature = "diagnostics")]
static MISMATCHED: Mutex<(Vec<String>, usize)> = Mutex::new((Vec::new(), 0));
#[cfg(feature = "diagnostics")]
const MISMATCHED_KEPT: usize = 8;
/// A leaf count above this is taken as a header misread.
#[cfg(feature = "diagnostics")]
const MOST_LEAVES: u32 = 1 << 22;

/// Counts the opaque bits of the leaves of the dehydrated source of the rehydrate description
/// at `desc` (the `i`th of its call; `cpu` the call's array of header CPU addresses, or 0)
/// against `job`'s geometries' flags as the host build takes them (`D3D12_RAYTRACING_GEOMETRY_
/// FLAG_OPAQUE`, [`geometry`]). The console's `LeafRehydration` stores each leaf's flags byte
/// as its node's flags, and its bit 0 is the node's opaque bit.
/// Where the DLL's Rehydrate takes them: the header at
/// `cpu[i]`, else at the source (desc +0x20); its +0xC the leaf count, its +0x34 the offset of
/// the leaf arrays from the source. Leaves in groups of 2048: group g's arrays at source +
/// [+0x34] + g * 0x20000, for n leaves: the geometry index (24 bits) of leaf l at 3l, its
/// flags byte at 3n + l. Read with [`peek`]'s reader: the report's reads, not the layer's.
#[cfg(feature = "diagnostics")]
fn leaf_flags(job: &Job, desc: u64, cpu: u64, i: u64) {
    let add = |k: usize, v: u64| {
        for c in &LEAVES {
            c[k].fetch_add(v, Ordering::Relaxed);
        }
    };
    let taken = |at: u64, len: usize| crate::regions::touches_taken(at as usize, len);
    let geometry_opaque: Vec<bool> = job.geometries.iter().map(|g| g.Flags.0 & 1 != 0).collect();
    let source = peek::<u64>(desc + 0x20).unwrap_or(0);
    let header = if cpu != 0 { peek::<u64>(cpu + 8 * i).unwrap_or(0) } else { source };
    if header != 0 && taken(header, 0x38) {
        add(L_TAKEN, 1);
        return;
    }
    let Some(h) = peek::<[u32; 14]>(header) else {
        add(L_UNREADABLE, 1);
        return;
    };
    let (leaves, base) = (h[3], h[13]);
    if source == 0 || leaves > MOST_LEAVES {
        add(L_UNREADABLE, 1);
        return;
    }
    let mut bytes = Vec::new();
    let (mut opaque, mut leaf_only, mut geometry_only, mut none) = (0u64, 0u64, 0u64, 0u64);
    for g in 0..leaves.div_ceil(2048) {
        let n = (leaves - g * 2048).min(2048) as usize;
        let at = source + u64::from(base) + u64::from(g) * 0x20000;
        if taken(at, 4 * n) {
            add(L_TAKEN, 1);
            return;
        }
        bytes.resize(4 * n, 0);
        if !crate::host::read_title(at as *const u8, &mut bytes) {
            add(L_UNREADABLE, 1);
            return;
        }
        for l in 0..n {
            let geometry = u32::from_le_bytes([bytes[3 * l], bytes[3 * l + 1], bytes[3 * l + 2], 0]);
            let leaf = bytes[3 * n + l] & 1 != 0;
            opaque += u64::from(leaf);
            match geometry_opaque.get(geometry as usize) {
                None => none += 1,
                Some(&g) if g != leaf => {
                    if leaf {
                        leaf_only += 1;
                    } else {
                        geometry_only += 1;
                    }
                }
                Some(_) => {}
            }
        }
    }
    add(L_STRUCTURES, 1);
    add(L_LEAVES, u64::from(leaves));
    add(L_OPAQUE, opaque);
    add(L_LEAF_ONLY, leaf_only);
    add(L_GEOMETRY_ONLY, geometry_only);
    add(L_NO_GEOMETRY, none);
    if leaf_only + geometry_only > 0 {
        let mut m = MISMATCHED.lock().unwrap_or_else(|e| e.into_inner());
        if m.0.len() < MISMATCHED_KEPT {
            m.0.push(format!(
                "    structure {:#x}: {} geometries ({} opaque), {leaves} leaves ({opaque} opaque), {} differ from their \
                 geometry's flag: {leaf_only} leaf opaque and geometry not, {geometry_only} geometry opaque and leaf \
                 not; {none} name no geometry",
                job.dest,
                geometry_opaque.len(),
                geometry_opaque.iter().filter(|&&o| o).count(),
                leaf_only + geometry_only,
            ));
        }
    }
}

/// `f` on one of the maps above (taken after [`map`]'s lock where both are held).
#[cfg(feature = "diagnostics")]
fn with<K, V, R>(m: &Mutex<Option<HashMap<K, V>>>, f: impl FnOnce(&mut HashMap<K, V>) -> R) -> R {
    f(m.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new))
}

/// The samples of the committed hits of site `n` (ordinal, a site with a candidate body; `k`
/// its view's place in program `program`, `label` its name in the report) as report lines,
/// from the counts buffer's mapping `counts` (whose sample count it clears). Under each hit:
/// the instance it names, found by its ID among the kept top-level builds ([`find`]), and its
/// triangle checked against title memory ([`check`]); then what the layer knows of each
/// instance found.
#[cfg(feature = "diagnostics")]
fn samples(counts: *mut u32, program: usize, hash: u64, n: usize, k: usize, label: &str) -> Vec<String> {
    use cinder_shader::emit::sites::{SAMPLE_DWORDS, SAMPLE_SITES, SAMPLES_AT, SAMPLES_KEPT, SITE_SAMPLES};
    if n as u32 >= SAMPLE_SITES {
        return Vec::new();
    }
    let area = (SAMPLES_AT + n as u32 * SITE_SAMPLES) as usize;
    // SAFETY: the mapping holds COUNT_DWORDS dwords, the site's area among them.
    let dword = |i: usize| unsafe { counts.add(i).read_volatile() };
    let f = |w: u32| f32::from_bits(w);
    let bound = with(&BOUND_TOPS, |m| m.get(&(program, k as u32)).copied());
    let mut lines = Vec::new();
    // The instances found, with the geometry the sample names.
    let mut named: Vec<(Found, u32)> = Vec::new();
    let first = area + 1;
    let seen = dword(area);
    let records = seen.min(SAMPLES_KEPT) as usize;
    if seen > 0 {
        lines.push(format!("    {hash:016x} {label}, committed hit: {seen} lanes, the first {records}:"));
    }
    for r in 0..records {
        let w: Vec<u32> = (0..SAMPLE_DWORDS as usize).map(|i| dword(first + r * SAMPLE_DWORDS as usize + i)).collect();
        lines.push(format!(
            "      origin ({}, {}, {}) direction ({}, {}, {}) t min {} t max {}; query: t {} instance index {} ID {} \
             geometry {} primitive {} {} face",
            f(w[0]),
            f(w[1]),
            f(w[2]),
            f(w[3]),
            f(w[4]),
            f(w[5]),
            f(w[6]),
            f(w[7]),
            f(w[8]),
            w[9],
            w[10],
            w[11],
            w[12],
            if w[13] != 0 { "front" } else { "back" }
        ));
        let (index, id, geometry) = (w[9], w[10], w[11]);
        let Some(found) = find(bound, index, id) else {
            lines.push(format!("        instance index {index} ID {id}: no kept build of a top level has that ID at that index"));
            continue;
        };
        lines.push(format!("        instance index {index} ID {id}: {}; {}", found.at(), check(&found, &w)));
        if !named.iter().any(|(n, g)| n.top == found.top && n.back == found.back && n.index == index && *g == geometry) {
            named.push((found, geometry));
        }
    }
    // (a count of 0 again: the next lanes are kept)
    // SAFETY: as above.
    unsafe { counts.add(area).write_volatile(0) };
    if named.is_empty() {
        return lines;
    }
    lines.push(match bound {
        Some(top) => format!("      top level last bound to this view: {top:#x}"),
        None => "      (no top level bound to this site's view is known)".to_owned(),
    });
    for (found, geometry) in named {
        let d = found.d;
        let bottom = u64::from(d[14]) | u64::from(d[15]) << 32;
        let rows: Vec<String> = (0..3)
            .map(|r| format!("({}, {}, {}, {})", f(d[4 * r]), f(d[4 * r + 1]), f(d[4 * r + 2]), f(d[4 * r + 3])))
            .collect();
        lines.push(format!(
            "      instance {} ({}): transform {}; ID {} mask {:#x} contribution {} flags {:#x}; bottom level {bottom:#x}",
            found.index,
            found.at(),
            rows.join(" "),
            d[12] & 0xFF_FFFF,
            d[12] >> 24,
            d[13] & 0xFF_FFFF,
            d[13] >> 24,
        ));
        let Some(m) = with(&MADE, |m| m.get(&bottom).map(|m| (m.how.clone(), m.geometries.clone()))) else {
            lines.push("        bottom level: no host structure is known at that address".to_owned());
            continue;
        };
        let m = Made { how: m.0, geometries: m.1 };
        let g = match m.geometries.get(geometry as usize) {
            Some(g) => format!(
                "geometry {geometry}: vertex format {}{} stride {} vertices {}, index format {}{} indices {}, {}, {}; in \
                 title memory: vertices at {:#x}, indices at {:#x} (format {}{}), transform {}",
                g.vertex_format,
                if g.quantised { " (decoded from the quantised format 16)" } else { "" },
                g.stride,
                g.vertices,
                g.index_format,
                if g.packed { " (decoded from the packed format)" } else { "" },
                g.indices,
                if g.transform { "a Transform3x4" } else { "no transform" },
                if g.opaque { "opaque" } else { "not opaque" },
                g.source.vertices_at,
                g.source.indices_at,
                g.source.index_format,
                if g.source.swap { ", corners 0 and 2 swapped" } else { "" },
                if g.source.transform_at != 0 { format!("at {:#x}", g.source.transform_at) } else { "none".to_owned() },
            ),
            None => format!("geometry {geometry}: not among them"),
        };
        lines.push(format!("        bottom level: {}, {} geometries; {g}", m.how, m.geometries.len()));
    }
    lines
}

/// A sample's instance as a kept top-level build describes it.
#[cfg(feature = "diagnostics")]
struct Found {
    top: u64,
    /// Builds before the top level's last (0: the last).
    back: usize,
    /// Of the top level's kept builds, those with the sample's ID at that index.
    with_id: usize,
    /// Those all describe the instance alike, so which of them the sample saw does not matter.
    alike: bool,
    kept: usize,
    index: u32,
    /// The top level is the one last bound to the sample's view.
    bound: bool,
    /// The instance's description as that build read it.
    d: [u32; 16],
}

#[cfg(feature = "diagnostics")]
impl Found {
    /// Which build it is, for the report.
    fn at(&self) -> String {
        format!(
            "{} of top level {:#x}{} ({} of its {} kept builds have that ID there{})",
            if self.back == 0 { "the last build".to_owned() } else { format!("{} builds before the last", self.back) },
            self.top,
            if self.bound { "" } else { ", not the one last bound to this view" },
            self.with_id,
            self.kept,
            if self.with_id < 2 {
                ""
            } else if self.alike {
                ", all with the same description"
            } else {
                ", not all with the same description"
            },
        )
    }
}

/// The latest kept build with instance ID `id` at instance index `index`: among the builds of
/// the top level last bound to the view (`bound`) first, then among the other top levels'.
#[cfg(feature = "diagnostics")]
fn find(bound: Option<u64>, index: u32, id: u32) -> Option<Found> {
    with(&TOPS, |m| {
        let mut others: Vec<u64> = m.keys().copied().filter(|&t| Some(t) != bound).collect();
        others.sort_unstable();
        bound.into_iter().chain(others).find_map(|top| {
            let builds = m.get(&top)?;
            let at = |b: &Arc<Vec<[u32; 16]>>| b.get(index as usize).filter(|d| d[12] & 0xFF_FFFF == id).copied();
            let (back, d) = builds.iter().enumerate().find_map(|(i, b)| at(b).map(|d| (i, d)))?;
            Some(Found {
                top,
                back,
                with_id: builds.iter().filter(|b| at(*b).is_some()).count(),
                alike: builds.iter().filter_map(at).all(|other| other == d),
                kept: builds.len(),
                index,
                bound: Some(top) == bound,
                d,
            })
        })
    })
}

/// A query hit's triangle (sample record `w`) read from title memory, placed by its geometry's
/// Transform3x4 and by the found instance's transform, and the sample's ray intersected with
/// it on the CPU in double precision, beside the query's t and face. Title memory now is not
/// necessarily what the build read (a structure may have been rebuilt since, or its buffers
/// reused); the bottom level's geometries are those of its last build.
#[cfg(feature = "diagnostics")]
fn check(found: &Found, w: &[u32]) -> String {
    let f = |i: usize| f64::from(f32::from_bits(w[i]));
    let (geometry, primitive) = (w[11], w[12]);
    let bottom = u64::from(found.d[14]) | u64::from(found.d[15]) << 32;
    let source = with(&MADE, |m| m.get(&bottom).map(|m| m.geometries.get(geometry as usize).map(|g| g.source)));
    let source = match source {
        None => return format!("triangle: no host structure is known at the bottom level's address {bottom:#x}"),
        Some(None) => return format!("triangle: geometry {geometry} is not among the bottom level's"),
        Some(Some(s)) => s,
    };
    let (indices, v) = match triangle(&source, primitive) {
        Ok(t) => t,
        Err(e) => return format!("triangle (geometry {geometry} primitive {primitive}): {e}"),
    };
    let instance: [f64; 12] = std::array::from_fn(|i| f64::from(f32::from_bits(found.d[i])));
    let world = v.map(|p| apply(&instance, p));
    let (o, d, t_min, t_max) = ([f(0), f(1), f(2)], [f(3), f(4), f(5)], f(6), f(7));
    let cpu = match intersect(o, d, world) {
        None => "no intersection".to_owned(),
        Some((t, b1, b2, clockwise)) => {
            // D3D12 decides the face in object space: an instance transform that mirrors does
            // not turn it round; the instance flag TRIANGLE_FRONT_COUNTERCLOCKWISE (0x2) does.
            let front = clockwise ^ (det3(&instance) < 0.0) ^ (found.d[13] >> 24 & 2 != 0);
            format!(
                "t {t:.6}{} (barycentrics {b1:.4}, {b2:.4}) {} face",
                if t < t_min || t > t_max { ", outside t min..t max" } else { "" },
                if front { "front" } else { "back" }
            )
        }
    };
    let p = |p: [f64; 3]| format!("({:.4}, {:.4}, {:.4})", p[0], p[1], p[2]);
    format!(
        "triangle (geometry {geometry} primitive {primitive}, indices {} {} {}; world-space vertices from title memory \
         as it holds them now) {} {} {}; CPU: {cpu}; query: t {} {} face",
        indices[0],
        indices[1],
        indices[2],
        p(world[0]),
        p(world[1]),
        p(world[2]),
        f32::from_bits(w[8]),
        if w[13] != 0 { "front" } else { "back" },
    )
}

/// Reads a `T` of title memory for the report, with no count of a read inside a buffer the
/// card owns: the count is of the layer's reads, and this one is the report's.
#[cfg(feature = "diagnostics")]
fn peek<T: Copy + Default>(at: u64) -> Option<T> {
    if at == 0 {
        return None;
    }
    let mut v = T::default();
    // SAFETY: `v` is plain data of that many bytes.
    let bytes = unsafe { std::slice::from_raw_parts_mut((&raw mut v).cast::<u8>(), size_of::<T>()) };
    crate::host::read_title(at as *const u8, bytes).then_some(v)
}

/// Triangle `p` of a geometry from title memory: its three indices and its vertices in the
/// bottom level's space (the geometry's Transform3x4 applied), or what failed.
#[cfg(feature = "diagnostics")]
fn triangle(s: &Source, p: u32) -> Result<([u32; 3], [[f64; 3]; 3]), String> {
    let triangles = if s.index_format == 0 { s.vertices / 3 } else { s.indices / 3 };
    if p >= triangles {
        return Err(format!("primitive {p} is past the geometry's {triangles} triangles"));
    }
    let unreadable = |at: u64| format!("indices at {at:#x} not readable");
    let i: [u32; 3] = match s.index_format {
        0 => [3 * p, 3 * p + 1, 3 * p + 2],
        57 => {
            let at = s.indices_at + 6 * u64::from(p);
            peek::<[u16; 3]>(at).ok_or_else(|| unreadable(at))?.map(u32::from)
        }
        42 => {
            let at = s.indices_at + 12 * u64::from(p);
            peek::<[u32; 3]>(at).ok_or_else(|| unreadable(at))?
        }
        53 => packed(s, p)?,
        other => return Err(format!("index format {other} not decoded")),
    };
    if component(s.vertex_format).is_none() {
        return Err(format!("vertex format {} not decoded", s.vertex_format));
    }
    // Format 16: its header, before the vertices ([`POSITIONS`]).
    let header = if s.vertex_format == 16 {
        let at = s.vertices_at.saturating_sub(HEADER);
        Some(peek::<[u32; 8]>(at).ok_or_else(|| format!("the format 16 header at {at:#x} not readable"))?)
    } else {
        None
    };
    let mut v = [[0.0; 3]; 3];
    for (c, &x) in i.iter().enumerate() {
        if x >= s.vertices {
            return Err(format!("indices {i:?}: {x} is past the geometry's {} vertices", s.vertices));
        }
        let at = s.vertices_at + s.stride * u64::from(x);
        let mut b = [0u8; 12];
        if at == 0 || !crate::host::read_title(at as *const u8, &mut b[..vertex_bytes(s.vertex_format) as usize]) {
            return Err(format!("indices {i:?}: vertex {x} at {at:#x} not readable"));
        }
        v[c] = match &header {
            Some(h) => {
                let d = |k: usize| u32::from_le_bytes([b[4 * k], b[4 * k + 1], b[4 * k + 2], b[4 * k + 3]]);
                quantised(h, d(0), d(1))
            }
            None => position(s.vertex_format, &b)
                .ok_or_else(|| format!("vertex format {} not decoded", s.vertex_format))?,
        };
    }
    if s.transform_at != 0 {
        let t = peek::<[f32; 12]>(s.transform_at)
            .ok_or_else(|| format!("the Transform3x4 at {:#x} not readable", s.transform_at))?;
        let m = t.map(f64::from);
        v = v.map(|x| apply(&m, x));
    }
    Ok((i, v))
}

/// Triangle `p` of a packed index buffer (format 53) from title memory, decoded as [`DECODE`]
/// decodes it, with the corner swap.
#[cfg(feature = "diagnostics")]
fn packed(s: &Source, p: u32) -> Result<[u32; 3], String> {
    let ib = s.indices_at;
    let unreadable = |at: u64| format!("packed indices: {at:#x} not readable");
    let [head, words] = peek::<[u32; 2]>(ib).ok_or_else(|| unreadable(ib))?;
    if p >= words {
        return Err(format!(
            "primitive {p} is past the packed buffer's {words} triangle dwords (decoded as 0 0 0, an inactive triangle)"
        ));
    }
    let first = ib + 12 + 16 * u64::from(head & 0x1_FFFF);
    let tri_at = first + 4 * u64::from(p);
    let tri = peek::<u32>(tri_at).ok_or_else(|| unreadable(tri_at))?;
    let record_at = ib + 12 + 16 * u64::from(tri >> 21);
    let record = peek::<[u32; 2]>(record_at).ok_or_else(|| unreadable(record_at))?;
    let base = u64::from((((record[0] >> 14) & 1) << 16) | (record[1] & 0xFFFF));
    let at = first + 4 * u64::from(words);
    let mut c = [tri & 0x7F, (tri >> 7) & 0x7F, (tri >> 14) & 0x7F];
    if s.swap {
        c.swap(0, 2);
    }
    let mut i = [0u32; 3];
    for (k, corner) in c.into_iter().enumerate() {
        let a = at + 2 * (base + u64::from(corner));
        i[k] = u32::from(peek::<u16>(a).ok_or_else(|| unreadable(a))?);
    }
    Ok(i)
}

/// A vertex position of a format [`component`] takes but 16 ([`quantised`]), from its bytes: x,
/// y, z, with D3D12's third component 0 for a two-component format (a fourth is not read).
#[cfg(feature = "diagnostics")]
fn position(format: u32, b: &[u8; 12]) -> Option<[f64; 3]> {
    let u16at = |i: usize| u16::from_le_bytes([b[2 * i], b[2 * i + 1]]);
    let float = |i: usize| f64::from(f32::from_le_bytes([b[4 * i], b[4 * i + 1], b[4 * i + 2], b[4 * i + 3]]));
    let float16 = |i: usize| half(u16at(i));
    let unorm16 = |i: usize| f64::from(u16at(i)) / 65535.0;
    let snorm16 = |i: usize| (f64::from(u16at(i) as i16) / 32767.0).max(-1.0);
    let unorm8 = |i: usize| f64::from(b[i]) / 255.0;
    let snorm8 = |i: usize| (f64::from(b[i] as i8) / 127.0).max(-1.0);
    let (n, c): (usize, &dyn Fn(usize) -> f64) = match format {
        6 => (3, &float),
        10 => (3, &float16),
        34 => (2, &float16),
        13 => (3, &snorm16),
        37 => (2, &snorm16),
        11 => (3, &unorm16),
        35 => (2, &unorm16),
        28 => (3, &unorm8),
        49 => (2, &unorm8),
        31 => (3, &snorm8),
        51 => (2, &snorm8),
        24 => {
            let w = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            return Some([0, 10, 20].map(|s| f64::from((w >> s) & 0x3FF) / 1023.0));
        }
        _ => return None,
    };
    Some(std::array::from_fn(|i| if i < n { c(i) } else { 0.0 }))
}

/// An IEEE half.
#[cfg(feature = "diagnostics")]
fn half(h: u16) -> f64 {
    let sign = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exponent = i32::from((h >> 10) & 0x1F);
    let mantissa = f64::from(h & 0x3FF);
    sign * match exponent {
        0 => mantissa * 2f64.powi(-24),
        31 if mantissa == 0.0 => f64::INFINITY,
        31 => f64::NAN,
        e => (1.0 + mantissa / 1024.0) * 2f64.powi(e - 15),
    }
}

/// A 3x4 row-major affine transform applied to `p`.
#[cfg(feature = "diagnostics")]
fn apply(m: &[f64; 12], p: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|r| m[4 * r] * p[0] + m[4 * r + 1] * p[1] + m[4 * r + 2] * p[2] + m[4 * r + 3])
}

/// The determinant of a 3x4 transform's 3x3 part.
#[cfg(feature = "diagnostics")]
fn det3(m: &[f64; 12]) -> f64 {
    dot([m[0], m[1], m[2]], cross([m[4], m[5], m[6]], [m[8], m[9], m[10]]))
}

#[cfg(feature = "diagnostics")]
fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[cfg(feature = "diagnostics")]
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[cfg(feature = "diagnostics")]
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// The ray `o + t d` against triangle `v` (Moller-Trumbore): t, the barycentrics of vertices
/// 1 and 2, and whether the corners run clockwise seen along the ray (D3D12's front face, in
/// its left-handed space, before the instance's flags); `None` where the ray's line passes
/// outside the triangle or along its plane.
#[cfg(feature = "diagnostics")]
fn intersect(o: [f64; 3], d: [f64; 3], v: [[f64; 3]; 3]) -> Option<(f64, f64, f64, bool)> {
    let (e1, e2) = (sub(v[1], v[0]), sub(v[2], v[0]));
    let p = cross(d, e2);
    let det = dot(e1, p);
    if det == 0.0 {
        return None;
    }
    let s = sub(o, v[0]);
    let b1 = dot(s, p) / det;
    let q = cross(s, e1);
    let b2 = dot(d, q) / det;
    if !(0.0..=1.0).contains(&b1) || b2 < 0.0 || b1 + b2 > 1.0 {
        return None;
    }
    // det = -d . (e1 x e2): positive when the corners run clockwise seen along d.
    Some((dot(e2, q) / det, b1, b2, det > 0.0))
}

// ---- the report ----

/// The positions' line of the report: the pool, the copies and arrays in
/// it, what was written, and what a replacement that reads positions counted
/// ([`POSITION_COUNTS_AT`], `delta` the counts buffer's dwords since the last report).
#[cfg(feature = "diagnostics")]
fn positions_report(frames: f64, delta: &[u32]) {
    let x: Vec<u64> = POS.iter().map(|v| v.swap(0, Ordering::Relaxed)).collect();
    let per = |i: usize| x[i] as f64 / frames;
    let mb = |b: u64| b as f64 / (1 << 20) as f64;
    let Some((size, used, most, copies, copy_bytes, triangles, arrays, array_bytes)) = ranges()
        .as_ref()
        .map(|p| (p.size, p.used, p.most, p.copies, p.copy_bytes, p.triangles, p.arrays, p.array_bytes))
    else {
        return;
    };
    let d = |i: u32| delta.get((POSITION_COUNTS_AT + i) as usize).copied().unwrap_or(0);
    let blocks: Vec<String> = ["site 1", "sites 2 and 5", "site 3", "sites 4 and 6"]
        .iter()
        .enumerate()
        .map(|(b, name)| {
            let b = 3 * b as u32;
            format!(
                "{name}: lanes {:.0}, with positions {:.0}, normals of length 0 {:.0}",
                f64::from(d(b)) / frames,
                f64::from(d(b + 1)) / frames,
                f64::from(d(b + 2)) / frames
            )
        })
        .collect();
    tracing::debug!(
        "  host ray tracing, vertex positions: pool {:.0} MB, {:.1} MB in use, at most {:.1} \
         MB; copies alive {copies} ({:.1} MB, {triangles} triangles), instance arrays alive {arrays} ({:.2} MB); per \
         frame: copies written {:.2} (in their own range again {:.2}) with {:.0} triangles, copies of a copy {:.2}, \
         copies refused (no room) {:.2}, instance arrays written {:.2}, arrays refused (no room: no host top level) \
         {:.2}, arrays made anew at another place for a top level that had one {:.2} (must be 0); instances whose bottom level has a copy {:.1}, whose bottom level has a host structure without one \
         {:.1}; read by replacements, lanes per frame: {}; at the facing test {:.0}, passing it {:.0}",
        mb(size),
        mb(used),
        mb(most),
        mb(copy_bytes),
        mb(array_bytes),
        per(X_WRITTEN),
        per(X_IN_PLACE),
        per(X_TRIANGLES),
        per(X_COPIED),
        per(X_REFUSED),
        per(X_ARRAYS),
        per(X_ARRAYS_REFUSED),
        per(X_ARRAYS_MOVED),
        per(X_WITH),
        per(X_WITHOUT),
        blocks.join("; "),
        f64::from(d(12)) / frames,
        f64::from(d(13)) / frames,
    );
}

/// Counter values at the last report: the sites' cells, instance misses.
#[cfg(feature = "diagnostics")]
static LAST: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// The title's failed allocations of structure memory at the last report.
#[cfg(feature = "diagnostics")]
static FAILURES_SEEN: AtomicU64 = AtomicU64::new(0);

/// The report's lines (diagnostics): what the hooks built, refused and bound, and the counts
/// of the sites with a candidate body.
#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) {
    let c: Vec<u64> = C.iter().map(|v| v.swap(0, Ordering::Relaxed)).collect();
    let pc: Vec<Vec<u64>> = P.iter().map(|p| p.iter().map(|v| v.swap(0, Ordering::Relaxed)).collect()).collect();
    let declared = std::mem::take(&mut *DECLARED.lock().unwrap_or_else(|e| e.into_inner()));
    let per = |i: usize| c[i] as f64 / frames;
    let tier = TIER.load(Ordering::Relaxed);
    let Some(ready) = made() else {
        tracing::debug!(
            "  host ray tracing: not running (builder hooked {}, tier {}.{}); prebuilds answered by the console \
             library per frame {:.2}",
            crate::bvh::hooked(),
            tier / 10,
            tier % 10,
            per(C_PREBUILD_CONSOLE),
        );
        return;
    };
    let (alive, bytes, tops) = map_read().as_ref().map_or((0, 0, 0), |m| {
        (m.len(), m.values().map(|s| s.size).sum::<u64>(), m.values().filter(|s| s.top).count())
    });
    let refused: Vec<String> = Refusal::ALL
        .iter()
        .enumerate()
        .filter(|(i, _)| c[C_REFUSED + i] > 0)
        .map(|(i, r)| format!("{} {:.2}", r.name(), per(C_REFUSED + i)))
        .collect();
    // SAFETY: the counts buffer's mapping, COUNTS_DWORDS dwords; shaders add to it while it
    // is read (a count may be one behind).
    let now: Vec<u32> = unsafe {
        std::slice::from_raw_parts(ready.counts_data as *const u32, COUNTS_DWORDS as usize).to_vec()
    };
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.len() != now.len() {
        *last = vec![0; now.len()];
    }
    let delta: Vec<u32> = now.iter().zip(last.iter()).map(|(n, l)| n.wrapping_sub(*l)).collect();
    *last = now;
    let misses = delta[cinder_shader::emit::sites::RT_COUNTS as usize];
    let leaves: Vec<u64> = LEAVES[0].iter().map(|v| v.swap(0, Ordering::Relaxed)).collect();
    let all: Vec<u64> = LEAVES[1].iter().map(|v| v.load(Ordering::Relaxed)).collect();
    let lp = |k: usize| format!("{:.1} ({})", leaves[k] as f64 / frames, all[k]);
    tracing::debug!(
        "  host ray tracing (tier {}.{}), per frame: builds {:.2}, updates {:.2}, top-level builds \
         {:.2} (the table of the bottom levels made again {:.2} times), rehydrates {:.2}, copies {:.2}, rehydrates in the range of the structure they replace {:.2}, packed index buffers decoded {:.2} (taken from their full build by updates {:.2}), quantised \
         (format 16) geometries decoded {:.2} with {:.0} vertices; updates without a structure (full builds) {:.2}, \
         updates given no compacted size (not compacted again, not asked) {:.2}, \
         copies without a source {:.2}; refused: {}; instances naming no host structure {:.1}; structures alive \
         {alive} ({tops} top levels), {:.1} MB; the layer's scratch (rehydrates) at most {:.1} MB a call; frees {:.2} of a structure, {:.2} \
         of other memory; no buffer {:.2}, not one of our lists {:.2}; rehydrated leaves' opaque bit against \
         their geometry's flag, per frame (since the start): structures read {}, leaves {}, opaque {}, differing \
         {} of which leaf opaque and geometry not {} and geometry opaque and leaf not {}, naming no geometry {}; \
         structures not read: unreadable {}, in a buffer the card owns {}",
        tier / 10,
        tier % 10,
        per(C_BUILDS),
        per(C_UPDATES),
        per(C_TOPS),
        TABLES.swap(0, Ordering::Relaxed) as f64 / frames,
        per(C_REHYDRATES),
        per(C_COPIES),
        per(C_IN_PLACE),
        per(C_DECODED),
        per(C_DECODES_KEPT),
        per(C_POSITIONS),
        per(C_POSITION_VERTICES),
        per(C_UPDATE_WITHOUT),
        per(C_UPDATE_UNSIZED),
        per(C_COPY_WITHOUT),
        if refused.is_empty() { "none".to_owned() } else { refused.join(", ") },
        f64::from(misses) / frames,
        bytes as f64 / (1 << 20) as f64,
        SCRATCH_MOST.load(Ordering::Relaxed) as f64 / (1 << 20) as f64,
        per(C_FREED),
        per(C_FREED_OTHER),
        per(C_NO_MEMORY),
        per(C_NO_LIST),
        lp(L_STRUCTURES),
        lp(L_LEAVES),
        lp(L_OPAQUE),
        format!(
            "{:.1} ({})",
            (leaves[L_LEAF_ONLY] + leaves[L_GEOMETRY_ONLY]) as f64 / frames,
            all[L_LEAF_ONLY] + all[L_GEOMETRY_ONLY]
        ),
        lp(L_LEAF_ONLY),
        lp(L_GEOMETRY_ONLY),
        lp(L_NO_GEOMETRY),
        lp(L_UNREADABLE),
        lp(L_TAKEN),
    );
    {
        let (leases, leased, slabs, slab_bytes, own) = slab_counts();
        let mb = |b: u64| b as f64 / (1 << 20) as f64;
        tracing::debug!(
            "  host ray tracing, prebuilt structures (rehydrated, ended with their memory): ranges held {leases} ({:.1} MB) \
             in {slabs} buffers of the layer's ({:.1} MB; of them {own} of one structure); per frame: buffers made \
             {:.2}, released {:.2}; structures ended with their memory {:.2} (of them in no such buffer {:.2}); \
             rehydrates at an address where a structure stands {:.2}; instances of top-level builds naming a \
             structure ended with its memory {:.2} (must be 0)",
            mb(leased),
            mb(slab_bytes),
            per(C_SLABS_MADE),
            per(C_SLABS_RELEASED),
            per(C_ENDED_WITH_MEMORY),
            per(C_ENDED_UNLEASED),
            per(C_REHYDRATE_OVER),
            per(C_NAMED_ENDED),
        );
    }
    {
        let t: [u64; 3] = std::array::from_fn(|i| TRANSFORM_CHECK[i].swap(0, Ordering::Relaxed));
        let check = format!(
            "checked at the list's submission: the same as at the call {:.1}, changed since the call {:.1} (must be \
             0), not readable {:.1}",
            t[T_SAME] as f64 / frames,
            t[T_CHANGED] as f64 / frames,
            t[T_UNREADABLE] as f64 / frames
        );
        tracing::debug!(
            "  host ray tracing, geometry transforms per frame: {:.1} put in the lists' upload memory as the title's \
             bytes at its build and rehydrate calls ({:.1} KB); {check}",
            per(C_TRANSFORMS),
            per(C_TRANSFORMS) * 48.0 / 1024.0,
        );
    }
    let [host_slots, empty_slots, retired, run, unready, dispatches, none_shown] = heap_counts();
    let (earlier_bound, unseen_bound) = (EARLIER_BOUND.swap(0, Ordering::Relaxed), UNSEEN.swap(0, Ordering::Relaxed));
    if earlier_bound + unseen_bound != 0 {
        tracing::debug!(
            "  host ray tracing, per frame: traces bound to a top level's earlier version (its newest on a list \
             not submitted yet) {:.2}, traces that found no version submitted or of their own list {:.2}",
            earlier_bound as f64 / frames,
            unseen_bound as f64 / frames,
        );
    }
    tracing::debug!(
        "  host ray tracing: structures in view-heap slots (since the start): slots showing a host top level \
         {host_slots}, the empty one {empty_slots}; made while the host side was not ready {unready}; remakes after \
         a build retired {retired}, run {run}; dispatches of programs that pick structures from the heap \
         {dispatches}, with no slot showing one {none_shown}"
    );
    {
        let mut unbuilt = std::mem::take(&mut *UNBUILT.lock().unwrap_or_else(|e| e.into_inner()));
        unbuilt.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let walks = {
            let text: Vec<String> = unbuilt.iter().map(|u| format!("{} {:.2}", u.0, u.1 as f64 / frames)).collect();
            if text.is_empty() { "none".to_owned() } else { text.join(", ") }
        };
        let mb = |i: usize| c[i] as f64 / (1 << 20) as f64;
        tracing::debug!(
            "  host ray tracing, the title's calls per frame: builds {:.2}, rehydrates {:.2}, copies {:.2}; \
             compaction copies {:.2} \
             ({:.2} MB compacted to {:.2} MB over these frames), compaction copies made as clones: source without \
             ALLOW_COMPACTION {:.2}, its compacted size not read back yet {:.2}; updates of a structure whose update \
             before left another compacted size than its build's {:.2} (taken to be 0); copies of another mode {:.2}; the \
             title's asks for a compacted size {:.2}, given (copied into its readback) {:.2}, not given: structure \
             without ALLOW_COMPACTION {:.2}, no post-build buffer {:.2}, destination with no copy the title reads \
             {:.2}, the rest (no host structure built) {:.2}; asks of another type {:.2}; dispatches of programs \
             that walk the console's structures, which nothing builds: {}",
            per(C_CALL_BUILDS),
            per(C_CALL_REHYDRATES),
            per(C_CALL_COPIES),
            per(C_COMPACTED),
            mb(C_COMPACTED_FROM),
            mb(C_COMPACTED_TO),
            per(C_COMPACT_UNFLAGGED),
            per(C_COMPACT_UNREAD),
            per(C_UPDATE_RESIZED),
            per(C_COPY_OTHER_MODE),
            per(C_POST_ASKED),
            per(C_POST_GIVEN),
            per(C_POST_UNFLAGGED),
            per(C_POST_NO_BUFFER),
            per(C_POST_NO_COPY),
            c[C_POST_ASKED]
                .saturating_sub(c[C_POST_GIVEN] + c[C_POST_UNFLAGGED] + c[C_POST_NO_BUFFER] + c[C_POST_NO_COPY])
                as f64
                / frames,
            per(C_POST_OTHER_TYPE),
            walks,
        );
    }
    {
        let zero: Vec<String> = Refusal::ALL
            .iter()
            .enumerate()
            .filter(|(i, _)| c[C_PREBUILD_ZERO + i] > 0)
            .map(|(i, r)| format!("{} {:.2}", r.name(), per(C_PREBUILD_ZERO + i)))
            .collect();
        tracing::debug!(
            "  host ray tracing, the title's prebuilds per frame: answered with the host's sizes, bottom levels \
             {:.2}, top levels {:.2}; answered 0 (the title allocates and builds nothing): {}; by the console \
             library {:.2}; with a stream description {:.2}",
            per(C_PREBUILD_BOTTOM),
            per(C_PREBUILD_TOP),
            if zero.is_empty() { "none".to_owned() } else { zero.join(", ") },
            per(C_PREBUILD_CONSOLE),
            per(C_PREBUILD_STREAM),
        );
    }
    {
        let (arena, arena_bytes, other, other_bytes) = block_counts();
        let mb = |b: u64| b as f64 / (1 << 20) as f64;
        let failed = crate::bvh::alloc_failures();
        let failed_delta = failed.map(|n| n.saturating_sub(FAILURES_SEEN.swap(n, Ordering::Relaxed)));
        tracing::debug!(
            "  host ray tracing, the title's structure memory (host buffers named by their card address): blocks \
             alive, the arena's {arena} ({:.1} MB), the others' (top levels, cube, quad) {other} ({:.1} MB); per \
             frame: blocks made {:.2}, released {:.2}, made by the title's function for want of a buffer {:.2}; \
             builds and copies refused: the host's size larger than the range the title gave {:.2} (must be 0), at an \
             address in no range the title handed out {:.2}; frees of an address neither a range of the arena nor \
             a block {:.2}; structure buffers kept aside for meeting streamed memory's range {:.2}, met it when it \
             was reserved {} (must be 0); the title's failed allocations {}; builds refused for their scratch in \
             the title's buffer: none named {:.2}, not memory the card owns {:.2}, smaller than the host's need \
             {:.2}, a host address not on 256 bytes {:.2} (all must be 0)",
            mb(arena_bytes),
            mb(other_bytes),
            per(C_BLOCKS_MADE),
            per(C_BLOCKS_RELEASED),
            per(C_BLOCKS_TITLE),
            per(C_LARGER),
            per(C_UNPLACED),
            per(C_FREED_NEITHER),
            per(C_ASIDE),
            MET_AT_OPEN.load(Ordering::Relaxed),
            match (failed, failed_delta) {
                (Some(n), Some(d)) => format!("{:.2} per frame ({n} since the start)", d as f64 / frames),
                _ => "not known for this build".to_owned(),
            },
            per(C_SCRATCH_NONE),
            per(C_SCRATCH_NOT_OWNED),
            per(C_SCRATCH_SHORT),
            per(C_SCRATCH_UNALIGNED),
        );
    }
    for (class, what) in [(Class::Positions, "the positions' pool"), (Class::Structures, "blocks of the title's structure memory")] {
        let n = crate::sparse::counts(class);
        let mb = |b: u64| b as f64 / (1 << 20) as f64;
        tracing::debug!(
            "  host ray tracing, {what} as reserved buffers mapped where they are used (tiled resources tier {}): \
             reserved buffers alive {} ({:.1} MB reserved, {:.1} MB with memory, {} chunks mapped); per frame: \
             chunks mapped {:.2}, unmapped {:.2}; since the start: spans refused for want of heap memory {} (must \
             be 0), buffers made whole in place of reserved ones {}",
            n.tier,
            n.buffers,
            mb(n.reserved),
            mb(n.held),
            n.mapped,
            n.maps as f64 / frames,
            n.unmaps as f64 / frames,
            n.refused,
            n.whole,
        );
    }
    positions_report(frames, &delta);
    {
        let mut m = MISMATCHED.lock().unwrap_or_else(|e| e.into_inner());
        let said = m.1;
        if m.0.len() > said {
            tracing::debug!(
                "  host ray tracing, rehydrated structures whose leaves' opaque bit differs from their geometry's \
                 flag (the first {MISMATCHED_KEPT}):\n{}",
                m.0[said..].join("\n")
            );
            m.1 = m.0.len();
        }
    }
    // Per program: its bindings, then each site's agreement.
    let mut programs = Vec::new();
    let mut examples: Vec<String> = Vec::new();
    for (k, n) in pc.iter().enumerate() {
        let Some(hash) = cinder_shader::emit::sites::program_hash(k) else { break };
        let mut sites = Vec::new();
        for s in 0..cinder_shader::emit::sites::sites_listed() {
            let Some((h, site, of, entry)) = cinder_shader::emit::sites::counter_site(s) else { break };
            if h != hash {
                continue;
            }
            // Numbered from 1, as the design numbers them, with the entry offset.
            let label = format!("site {} of {of} (E {entry:#x})", site + 1);
            let cell = |i: usize| delta.get(4 * s + i).copied().unwrap_or(0);
            // (a site without a candidate body counts nothing)
            if !cinder_shader::emit::sites::has_body(s) {
                continue;
            }
            // The structure slot the site's view is bound at (`structure` keys by it).
            let view = cinder_shader::emit::sites::view_slot(s as u32).unwrap_or(0) as usize;
            // (lanes traced, candidates, commits, committed hits)
            let lanes = cell(0);
            if lanes == 0 {
                continue;
            }
            let per = |i: usize| f64::from(cell(i)) / f64::from(lanes);
            sites.push(format!(
                "{label} (candidate body): {lanes} lanes traced, {} candidates ({:.2} per lane), {} commits ({:.2} per lane), committed hits {:.2}%",
                cell(1),
                per(1),
                cell(2),
                per(2),
                100.0 * per(3)
            ));
            examples.extend(samples(ready.counts_data as *mut u32, k, hash, s, view, &label));
        }
        if n.iter().all(|&v| v == 0) && sites.is_empty() {
            continue;
        }
        let per = |i: usize| n[i] as f64 / frames;
        programs.push(format!(
            "{hash:016x}: structure views bound to a host top level {:.2}, to the empty one {:.2}, dispatches \
             dropped before the host side was ready {:.2}, bound with its walks {:.2}; sites with a candidate \
             body (lanes over these frames): {}",
            per(P_BOUND_HOST),
            per(P_BOUND_EMPTY),
            per(P_DROPPED),
            per(P_WALKS_BOUND),
            if sites.is_empty() { "none".to_owned() } else { sites.join("; ") }
        ));
    }
    for (hash, n) in &declared {
        let per = |i: usize| n[i] as f64 / frames;
        programs.push(format!(
            "{hash}: (a replacement with declared structure views) structure views bound to a host top level \
             {:.2}, to the empty one {:.2}, dispatches dropped before the host side was ready {:.2}",
            per(P_BOUND_HOST),
            per(P_BOUND_EMPTY),
            per(P_DROPPED),
        ));
    }
    tracing::debug!(
        "  host ray tracing, query programs per frame: {}",
        if programs.is_empty() { "none".to_owned() } else { programs.join(" | ") }
    );
    if !examples.is_empty() {
        tracing::debug!("  host ray tracing, committed hits' samples (lanes since the last report):\n{}", examples.join("\n"));
    }
}

#[cfg(test)]
mod live_parts_tests {
    use super::live_parts;

    #[test]
    fn live_parts_keeps_entry_arrays_aligned_and_filters_optional_holds() {
        let buffers = [1u8, 2, 3, 4];
        let leases = [10u8];
        let spans = [20u8];
        let ranges = [30u8, 40];
        let items = [
            (
                true,
                0x01,
                0x101,
                99,
                &buffers[0],
                Some(&leases[0]),
                Some(&spans[0]),
                Some(&ranges[0]),
            ),
            (false, 0x10, 0x110, 1, &buffers[1], None, None, None),
            (
                false,
                0x20,
                0x220,
                2,
                &buffers[2],
                Some(&leases[0]),
                None,
                Some(&ranges[0]),
            ),
            (
                false,
                0x30,
                0x330,
                3,
                &buffers[3],
                None,
                Some(&spans[0]),
                Some(&ranges[1]),
            ),
        ];
        let (table, offsets, buffers, leases, spans, ranges) = live_parts(items, 3, |r| usize::from(*r));
        assert_eq!(table, [0x10, 0x110, 0x20, 0x220, 0x30, 0x330]);
        assert_eq!(offsets, [1, 2, 3]);
        assert_eq!(buffers, [2, 3, 4]);
        assert_eq!(leases, [10]);
        assert_eq!(spans, [20]);
        assert_eq!(ranges, [30, 40]);
    }

    #[test]
    fn live_parts_holds_shared_slab_once_without_dropping_ranges() {
        let slab = 7u8;
        let ranges = [10u8, 20];
        let items = [
            (false, 0x10, 0x110, 1, &slab, None::<&u8>, None::<&u8>, Some(&ranges[0])),
            (false, 0x20, 0x220, 2, &slab, None, None, Some(&ranges[1])),
        ];
        let (table, offsets, buffers, _, _, ranges) = live_parts(items, 2, |r| usize::from(*r));
        assert_eq!(table, [0x10, 0x110, 0x20, 0x220]);
        assert_eq!(offsets, [1, 2]);
        assert_eq!(buffers, [7]);
        assert_eq!(ranges, [10, 20]);
    }

    #[test]
    fn triangles_shader_hoists_transform_loads_and_compiles() {
        use super::{D3DCompile, ID3DBlob, PCSTR, TRIANGLES, s};

        let loop_pos = TRIANGLES.find("for (uint t = id.x;").expect("triangle loop present");
        let (before_loop, in_loop) = TRIANGLES.split_at(loop_pos);
        assert!(before_loop.contains("if (transform != 0u && id.x < triangles)"));
        assert_eq!(before_loop.matches("tf.Load4(").count(), 3);
        assert_eq!(in_loop.matches("tf.Load4(").count(), 0);

        // Compile the built-in cs_5_1 shader via D3DCompile to verify syntax and
        // register bindings without needing a GPU device.
        let mut code: Option<ID3DBlob> = None;
        let mut errors: Option<ID3DBlob> = None;
        // SAFETY: static source string and entry/target literals live for the call.
        let res = unsafe {
            D3DCompile(
                TRIANGLES.as_ptr().cast(),
                TRIANGLES.len(),
                PCSTR::null(),
                None,
                None,
                s!("main"),
                s!("cs_5_1"),
                0,
                0,
                &mut code,
                Some(&mut errors),
            )
        };
        assert!(res.is_ok(), "TRIANGLES shader failed to compile: {res:?}");
        let blob = code.expect("compiled DXBC blob");
        // SAFETY: valid COM blob returned by D3DCompile.
        assert!(unsafe { blob.GetBufferSize() } > 0);
    }

    #[test]
    fn copy_shader_uses_structured_uav_and_compiles() {
        use super::{COPY, D3DCompile, ID3DBlob, PCSTR, s};

        assert!(COPY.contains("RWStructuredBuffer<uint>"));
        assert!(!COPY.contains("RWByteAddressBuffer"));
        assert!(!COPY.contains(".Load4("));

        let mut code: Option<ID3DBlob> = None;
        let mut errors: Option<ID3DBlob> = None;
        // SAFETY: static source string and entry/target literals live for the call.
        let res = unsafe {
            D3DCompile(
                COPY.as_ptr().cast(),
                COPY.len(),
                PCSTR::null(),
                None,
                None,
                s!("main"),
                s!("cs_5_1"),
                0,
                0,
                &mut code,
                Some(&mut errors),
            )
        };
        assert!(res.is_ok(), "COPY shader failed to compile: {res:?}");
        let blob = code.expect("compiled DXBC blob");
        // SAFETY: valid COM blob returned by D3DCompile.
        assert!(unsafe { blob.GetBufferSize() } > 0);
    }

    #[test]
    fn batch_needs_barrier_only_on_scratch_or_dest_overlap() {
        use super::batch_needs_barrier;
        let mut ends = (0, 0);

        let mut scratch = Vec::new();
        let mut dest = Vec::new();

        // Disjoint scratch and destination ranges emit zero barriers.
        assert!(!batch_needs_barrier(&mut scratch, &mut dest, &mut ends, (0x1000, 0x2000), (0x10000, 0x11000), false));
        assert!(!batch_needs_barrier(&mut scratch, &mut dest, &mut ends, (0x2000, 0x3000), (0x11000, 0x12000), false));
        assert_eq!(scratch.len(), 2);
        assert_eq!(dest.len(), 2);

        // Overlapping title-supplied scratch range triggers a barrier and resets active sets.
        assert!(batch_needs_barrier(&mut scratch, &mut dest, &mut ends, (0x1800, 0x2800), (0x12000, 0x13000), false));
        assert_eq!(scratch, vec![(0x1800, 0x2800)]);
        assert_eq!(dest, vec![(0x12000, 0x13000)]);

        // Previous ranges before the barrier no longer collide.
        assert!(!batch_needs_barrier(&mut scratch, &mut dest, &mut ends, (0x1000, 0x1800), (0x10000, 0x11000), false));

        // Overlapping destination range (e.g. build + update on same AS) triggers a barrier.
        assert!(batch_needs_barrier(&mut scratch, &mut dest, &mut ends, (0x4000, 0x5000), (0x12800, 0x13800), false));
        assert_eq!(scratch, vec![(0x4000, 0x5000)]);
        assert_eq!(dest, vec![(0x12800, 0x13800)]);
        assert!(batch_needs_barrier(&mut scratch, &mut dest, &mut ends, (4, 8), (16, 24), true));
        assert_eq!(ends, (8, 24));
        assert!(!batch_needs_barrier(&mut scratch, &mut dest, &mut ends, (0, 4), (0, 8), false));
        assert!(batch_needs_barrier(&mut scratch, &mut dest, &mut ends, (7, 9), (10, 15), false));
    }

    #[test]
    fn updates_of_compacted_structures_write_no_compacted_size() {
        use super::{ALLOW_COMPACTION, ALLOW_UPDATE, takes_size, takes_size_with};
        let flags = ALLOW_UPDATE | ALLOW_COMPACTION;
        // A full build, and an update of a structure that may still be compacted: sized.
        assert!(takes_size(flags, None, false));
        assert!(takes_size(flags | 0x20, Some(true), false));
        // An update of a compacted structure: no size, unless the title asks for one.
        assert!(!takes_size(flags | 0x20, Some(false), false));
        assert!(takes_size(flags | 0x20, Some(false), true));
        // Disabling CINDER_OPT_RT_UPDATE_CACHE restores writing a compacted size for compacted updates.
        assert!(takes_size_with(flags | 0x20, Some(false), false, false));
        // Never without ALLOW_COMPACTION.
        assert!(!takes_size(ALLOW_UPDATE, None, true));
        assert!(!takes_size_with(ALLOW_UPDATE, None, true, false));
    }

    #[test]
    fn kept_indices_serve_only_the_same_decodes() {
        use super::same_decodes;
        let kept = [(0usize, 0x1000u64, 64u32, false), (2, 0x1100, 9, true)];
        let decodes = [(0usize, (0xa000u64, 12u64), 64u32, false, 1024u32), (2, (0xb000, 12), 9, true, 512)];
        // The source's address may change between build and update: the same decodes.
        let moved = [(0usize, (0xc000u64, 4u64), 64u32, false, 2048u32), (2, (0xd000, 4), 9, true, 512)];
        assert!(same_decodes(&kept, &decodes));
        assert!(same_decodes(&kept, &moved));
        // Another geometry, triangle count, corner swap or number of decodes: not these indices.
        assert!(!same_decodes(&kept, &[(1, (0xa000, 12), 64, false, 1024), (2, (0xb000, 12), 9, true, 512)]));
        assert!(!same_decodes(&kept, &[(0, (0xa000, 12), 63, false, 1024), (2, (0xb000, 12), 9, true, 512)]));
        assert!(!same_decodes(&kept, &[(0, (0xa000, 12), 64, true, 1024), (2, (0xb000, 12), 9, true, 512)]));
        assert!(!same_decodes(&kept, &decodes[..1]));
    }

    fn compacted_job() -> super::Job {
        let mut job = super::Job { dest: 0x10000, flags: 0x21, geom_sig: 17, ..Default::default() };
        job.info.ResultDataMaxSizeInBytes = 8192;
        job
    }

    fn update_batch(range: u64, sparse: bool, order: &[u32]) -> (Vec<(usize, u64, Option<u32>)>, Option<u64>) {
        use super::{
            BuildSource, build_room, geom_signature, lock_for_span, post_slot, recording_jobs,
            refuse_build, takes_size,
        };
        use std::{cell::RefCell, collections::BTreeMap};

        let make = |triangles| {
            let mut job = compacted_job();
            job.flags = 0x23;
            job.count = 1;
            let mut geometry = super::D3D12_RAYTRACING_GEOMETRY_DESC::default();
            geometry.Anonymous.Triangles.IndexFormat = super::DXGI_FORMAT_R16_UINT;
            geometry.Anonymous.Triangles.IndexCount = triangles * 3;
            job.geometries.push(geometry);
            job.geom_sig = geom_signature(false, 1, &job.geometries);
            if triangles == 2 && range == 8192 {
                job.info.ResultDataMaxSizeInBytes = 12288;
            }
            if range == 4096 && triangles == 1 {
                job.posts.push(0x30000);
            }
            job
        };
        let a = make(1);
        let compacted = BuildSource { layout: (false, true, 3, a.geom_sig), bytes: 4096, gpu: a.dest };
        let entries = RefCell::new(BTreeMap::from([(a.dest, compacted)]));
        let clear = |dest| {
            entries.borrow_mut().remove(&dest);
        };
        let current = || entries.borrow().get(&a.dest).copied();
        let mut jobs = Vec::new();
        for &triangles in order {
            let mut job = make(triangles);
            let need = job.reservation(&jobs, current).bytes;
            if need > range {
                refuse_build(&mut jobs, job.dest, clear);
            } else {
                job.placed_bytes = need;
                jobs.push(job);
            }
        }

        let mut recorded = Vec::new();
        let mut slots = 0;
        for (k, job) in recording_jobs(&mut jobs, clear) {
            let mut span = sparse.then_some(job.placed_bytes);
            let mut may_grow = true;
            let (_, plan) = lock_for_span(
                || ((), job.plan(current(), job.dest)),
                span,
                Some(range),
                &mut may_grow,
                |bytes| {
                    span = Some(bytes);
                    true
                },
            ).unwrap();
            if plan.bytes > build_room(span, Some(range)) {
                clear(job.dest);
                continue;
            }
            let sizes = takes_size(plan.flags, plan.updating().then_some(false), !job.posts.is_empty());
            let slot = post_slot(Some(&()), sizes, &mut slots).map(|s| s.1);
            recorded.push((k, plan.source, slot));
            entries.borrow_mut().insert(job.dest, BuildSource {
                layout: (false, true, 3, job.geom_sig), bytes: plan.bytes, gpu: job.dest,
            });
        }
        (recorded, current().map(|s| s.bytes))
    }

    #[test]
    fn batch_refusal_preserves_update_then_clears_destination() {
        let run = |sparse| update_batch(8192, sparse, &[1, 2]);
        let expected = (vec![(0, 0x10000, None)], None);
        assert_eq!([run(false), run(true)], [expected.clone(), expected]);
    }

    #[test]
    fn batch_refusal_allows_a_later_build_to_publish() {
        let run = |sparse| update_batch(8192, sparse, &[1, 2, 1]);
        let expected = (vec![(0, 0x10000, None), (2, 0, Some(0))], Some(8192));
        assert_eq!([run(false), run(true)], [expected.clone(), expected]);
    }

    #[test]
    fn batch_refusal_preserves_compacted_update_post_slot() {
        let run = |sparse| update_batch(4096, sparse, &[1, 2]);
        let expected = (vec![(0, 0x10000, Some(0))], None);
        assert_eq!([run(false), run(true)], [expected.clone(), expected]);
    }

    /// One lock for all updates of a call, none for a call without any, and a
    /// build refused before an update of the same structure leaves it none.
    #[test]
    fn the_updates_of_a_call_are_looked_up_under_one_lock() {
        use super::{BuildSource, UpdateSources, refuse_build};
        use std::{cell::{Cell, RefCell}, collections::BTreeMap};

        let update = |dest| {
            let mut job = compacted_job();
            (job.dest, job.flags) = (dest, 0x23);
            job
        };
        let at = |dest| BuildSource { layout: (false, true, 3, 17), bytes: 4096, gpu: dest };
        let map = RefCell::new(BTreeMap::from([0x10000, 0x20000, 0x30000].map(|dest| (dest, at(dest)))));
        let locks = Cell::new(0);
        let read = |builds: &[(u64, bool)]| {
            let lock = || {
                locks.set(locks.get() + 1);
                map.borrow()
            };
            UpdateSources::read(builds.iter().copied(), lock, |m, dest| m.get(&dest).copied())
        };

        assert!(read(&[(0x10000, false), (0x20000, false)]).of(0).is_none(), "a full build stands on nothing");
        assert_eq!(locks.get(), 0);

        // An update, a full build, an update of nothing, and two of one structure.
        let builds = [(0x10000, true), (0x20000, false), (0x40000, true), (0x30000, true), (0x30000, true)];
        let mut sources = read(&builds);
        assert_eq!(locks.get(), 1);
        let bytes = |sources: &UpdateSources, k: usize| update(builds[k].0).reservation(&[], || sources.of(k)).bytes;
        assert_eq!([0, 2, 3, 4].map(|k| bytes(&sources, k)), [4096, 8192, 4096, 4096]);
        assert!(sources.of(1).is_none());

        // The first of the two is refused, with nothing before it in the call.
        let mut jobs = Vec::new();
        refuse_build(&mut jobs, 0x30000, |dest| sources.clear(dest, |dest| {
            map.borrow_mut().remove(&dest);
        }));
        assert!(jobs.is_empty() && !map.borrow().contains_key(&0x30000));
        assert_eq!([0, 4].map(|k| bytes(&sources, k)), [4096, 8192]);
    }

    #[test]
    fn batch_refusal_alone_clears_destination() {
        for sparse in [false, true] {
            assert_eq!(update_batch(8192, sparse, &[2]), (vec![], None));
            assert_eq!(update_batch(8192, sparse, &[1]), (vec![(0, 0x10000, None)], Some(4096)));
        }
    }

    fn mixed_batch(order: impl IntoIterator<Item = super::Job>) -> (Vec<u64>, Vec<Vec<u64>>) {
        use super::{BuildSource, recording_jobs, refuse_build};
        use std::{cell::RefCell, collections::BTreeMap};

        let a = compacted_job();
        let compacted = BuildSource { layout: (false, true, 1, a.geom_sig), bytes: 4096, gpu: a.dest };
        let control = BuildSource { gpu: 0x90000, ..compacted };
        let entries = RefCell::new(BTreeMap::from([(a.dest, compacted), (0x20000, control)]));
        let clear = |dest| {
            entries.borrow_mut().remove(&dest);
        };
        let mut jobs = Vec::new();
        for job in order {
            if job.refused {
                refuse_build(&mut jobs, job.dest, clear);
            } else {
                jobs.push(job);
            }
        }

        let mut sources = Vec::new();
        let mut tables = Vec::new();
        // As in record_jobs, snapshot the instance tables before recording the builds.
        for batch in super::build_runs(&mut jobs) {
            for _ in batch.iter().filter(|j| j.instances.is_some()) {
                let map = entries.borrow();
                let items = map.iter().map(|(&at, s)| {
                    (false, at, s.gpu, 0, &(), None::<&()>, None::<&()>, None::<&()>)
                });
                tables.push(live_parts(items, map.len(), |_| 0).0);
            }
            for (_, job) in recording_jobs(batch, clear) {
                if job.top {
                    continue;
                }
                let plan = job.plan(entries.borrow().get(&job.dest).copied(), job.dest);
                sources.push(plan.source);
                entries.borrow_mut().insert(job.dest, BuildSource { bytes: plan.bytes, ..compacted });
            }
        }
        (sources, tables)
    }

    fn top_job() -> super::Job {
        super::Job { dest: 0x30000, top: true, count: 2, instances: Some((0x40000, 0)), ..Default::default() }
    }

    #[test]
    fn mixed_batch_refusal_hides_only_the_refused_bottom() {
        let (sources, tables) = mixed_batch([compacted_job(), super::Job::refusal(0x10000), top_job()]);
        assert_eq!(sources, [0x10000]);
        assert_eq!(tables, [vec![0x20000, 0x90000]]);
    }

    #[test]
    fn mixed_batch_refusal_preserves_the_earlier_table() {
        let (_, tables) = mixed_batch([top_job(), super::Job::refusal(0x10000), top_job()]);
        assert_eq!(tables, [vec![0x10000, 0x10000, 0x20000, 0x90000], vec![0x20000, 0x90000]]);
    }

    #[test]
    fn mixed_batch_refusal_allows_republication_before_the_top() {
        let refused = || super::Job::refusal(0x10000);
        let (sources, tables) = mixed_batch([compacted_job(), refused(), compacted_job(), top_job()]);
        assert_eq!(sources, [0x10000, 0]);
        assert_eq!(tables, [vec![0x10000, 0x10000, 0x20000, 0x90000]]);

        // A table between refusal and republication distinguishes a fresh entry from a stale one.
        let (sources, tables) = mixed_batch([compacted_job(), refused(), top_job(), compacted_job(), top_job()]);
        assert_eq!(sources, [0x10000, 0]);
        assert_eq!(tables, [vec![0x20000, 0x90000], vec![0x10000, 0x10000, 0x20000, 0x90000]]);
    }

    fn packed_job(counts: &[u32]) -> super::Job {
        let mut job = compacted_job();
        job.count = counts.len() as u32;
        for (g, &n) in counts.iter().enumerate() {
            let mut geometry = super::D3D12_RAYTRACING_GEOMETRY_DESC::default();
            geometry.Anonymous.Triangles.IndexFormat = super::DXGI_FORMAT_R16_UINT;
            geometry.Anonymous.Triangles.IndexCount = n * 3;
            geometry.Anonymous.Triangles.VertexCount = 3;
            geometry.Anonymous.Triangles.VertexBuffer.StartAddress = 0x8000;
            job.geometries.push(geometry);
            job.decodes.push((g, (0x9000, 0), n, false, 1024));
        }
        job.geom_sig = super::build_signature(&job, &job.geometries);
        job
    }

    #[test]
    fn refusal_invalidates_visible_and_delayed_tops_even_on_address_reuse() {
        let mut pending = super::PendingTops::default();
        let mut built = std::collections::HashMap::from([(1, 10), (2, 20)]);
        let first = pending.begin(1);
        let other = pending.begin(2);
        assert_eq!(pending.invalidate(1, &mut built), Some(10));
        assert!(!pending.accept(1, first));
        assert!(!built.contains_key(&1));
        assert!(pending.accept(2, other));
        assert_eq!(built[&2], 20);
        let next = pending.begin(1);
        assert!(!pending.accept(1, first));
        assert!(pending.accept(1, next));
        let last = pending.begin(1);
        assert_eq!(pending.invalidate(1, &mut built), None);
        assert!(!pending.accept(1, last));
    }

    #[test]
    fn stale_cleanup_cannot_remove_a_rebound_handle_even_at_the_same_title() {
        let mut slots = super::Slots::<(), (), ()>::default();
        assert!(slots.bind(7, 42, None).is_none());
        let old = slots.by_handle[&7].revision;
        assert!(slots.bind(7, 42, None).is_none());
        let new = slots.by_handle[&7].revision;
        super::remove_binding(&mut slots.by_handle, 7, old);
        assert_eq!(slots.by_handle[&7].revision, new);
        super::remove_binding(&mut slots.by_handle, 7, new);
        assert!(slots.by_handle.is_empty());
    }

    #[test]
    fn continuous_top_builds_publish_completed_work_without_regressing() {
        let mut pending = super::PendingTops::default();
        let first = pending.begin(1);
        let second = pending.begin(1);
        let third = pending.begin(1);
        assert!(pending.accept(1, first));
        assert!(pending.accept(1, third));
        assert!(!pending.accept(1, second));
        assert!(!pending.accept(1, third));
    }

    #[test]
    fn packed_swap_requires_full_build_even_without_a_kept_buffer() {
        let mut job = packed_job(&[2]);
        let old = super::BuildSource { layout: (false, true, 1, job.geom_sig), bytes: 256, gpu: 256 };
        job.decodes[0].1 = (0x8000, 4);
        assert!(old.can_update(false, 0x21, super::build_signature(&job, &job.geometries), 256));
        job.decodes[0].3 = true;
        let sig = super::build_signature(&job, &job.geometries);
        let plan = super::plan_build(Some(old), false, 0x21, sig, 256, 512);
        assert!(!plan.updating());
        assert_eq!(plan.bytes, 512);
        job.decodes.clear();
        assert!(!old.can_update(false, 0x21, super::build_signature(&job, &job.geometries), 256));
    }

    #[test]
    fn packed_dispatch_rejects_the_first_excess_group_without_truncating() {
        let max = super::MOST_GROUPS * 128;
        assert_eq!(super::decode_groups(0), Ok(0));
        assert_eq!(super::decode_groups(1), Ok(1));
        assert_eq!(super::decode_groups(max), Ok(super::MOST_GROUPS));
        for n in [max + 1, 0x7f_ffff, u32::MAX] {
            assert_eq!(super::decode_groups(n), Err(super::Refusal::DispatchLimit));
        }
    }

    #[test]
    fn prebuild_and_recording_reject_oversized_non_striding_dispatches() {
        let max = super::MOST_GROUPS * 64;
        for n in [0, max, max + 1, u32::MAX] {
            let input = [0u32, 0, n, 0, 0, 0];
            let mut geom = [0u32; 14];
            geom[5] = 16;
            geom[7] = n;
            geom[12] = 8;
            let expected = (n > max).then_some(super::Refusal::DispatchLimit);
            assert_eq!(super::header(input.as_ptr() as u64).err(), expected);
            assert_eq!(super::describe(geom.as_ptr() as u64, 0).err(), expected);
            // Plain vertices require no position dispatch.
            geom[5] = 6;
            assert!(super::describe(geom.as_ptr() as u64, 0).is_ok());
            geom[4] = 53;
            geom[6] = n.saturating_mul(6);
            assert_eq!(super::describe(geom.as_ptr() as u64, 0).err(), expected);
        }
    }

    #[test]
    fn instance_capacity_uses_saved_grant_or_actual_count() {
        let asks = std::collections::BTreeMap::from([(128, 64), (256, 80), (512, 128)]);
        assert_eq!(super::instance_capacity(&asks, 256, 12), 80);
        assert_eq!(super::instance_capacity(&asks, 0, 17), 17);
        assert_eq!(super::instance_capacity(&asks, 128, 72), 72);
    }

    #[test]
    fn repeated_pool_writes_are_ordered_only_since_the_last_barrier() {
        let mut written = std::collections::HashSet::new();
        let barriers = [0, 16, 32, 0, 16, 16, 16].map(|at| super::pool_write_barrier(&mut written, at));
        assert_eq!(barriers, [false, false, false, true, false, true, true]);
    }

    fn check_packed_retry(counts: &[u32], expected_bytes: u64, expected_dispatches: &[(u32, u64)]) {
        use super::{BuildSource, Kept, copy_view, decode_indices, same_decodes};
        use std::sync::Arc;

        // A second job's single triangle gives the original shared buffer another 256 bytes.
        let mut job = packed_job(counts);
        let mut other = packed_job(&[1]);
        let capacity = job.index_len() + other.index_len();
        let mut shared = (0x100000, 0);
        let snapshot = decode_indices(&mut job, &mut shared, Some(&()), |_, _, _| {}).unwrap();
        let next = decode_indices(&mut other, &mut shared, Some(&()), |_, _, _| {}).unwrap();
        assert_eq!(next.at[0].1, shared.0 + shared.1 - 256);
        assert!(shared.1 <= capacity);
        assert!(snapshot.at.iter().all(|&(_, at, ..)| (shared.0..shared.0 + capacity).contains(&at)));
        let replacement = Arc::new(Kept { resource: (), at: snapshot.at.clone() });
        assert!(same_decodes(&snapshot.at, &job.decodes));
        let source = BuildSource { layout: (false, true, 1, job.geom_sig), bytes: 4096, gpu: job.dest };
        let plan = job.plan(Some(source), job.dest);
        assert!(plan.updating());
        assert!(!plan.install_cached_indices(&snapshot, Some(&replacement), &mut job.geometries));

        let bytes = job.index_len();
        let base = 0x200000;
        let mut dispatches = Vec::new();
        let kept = decode_indices(&mut job, &mut (base, 0), Some(&()), |constants, _, to| {
            dispatches.push((constants[0], to - base));
        }).unwrap();
        assert_eq!(bytes, expected_bytes);
        assert_eq!(dispatches, expected_dispatches);
        assert!(same_decodes(&kept.at, &job.decodes));
        let mut reused = packed_job(counts);
        assert!(plan.install_cached_indices(&kept, Some(&kept), &mut reused.geometries));
        for &(g, address, n, _) in &kept.at {
            assert!((base..base + bytes).contains(&address));
            for build in [&job, &reused] {
                // SAFETY: the fixture initialized every geometry as indexed triangles.
                let t = unsafe { build.geometries[g].Anonymous.Triangles };
                assert_eq!((t.IndexCount, t.IndexBuffer), (n * 3, address));
                assert_eq!(copy_view(t.IndexBuffer), (address, 0));
            }
        }
    }

    #[test]
    fn packed_retry_mixed_keeps_trailing_empty_indices_in_range() {
        check_packed_retry(&[10881, 0], 65536, &[(10881, 0)]);
        check_packed_retry(&[1, 0, 1], 512, &[(1, 0), (1, 256)]);
    }

    #[test]
    fn packed_retry_empty_has_a_live_index_binding() {
        check_packed_retry(&[0], 256, &[]);
    }

    #[test]
    fn packed_retry_all_empty_shares_one_live_index_binding() {
        check_packed_retry(&[0, 0], 256, &[]);
    }

    #[test]
    fn recording_reacquires_span_after_prior_job_clears_destination() {
        use super::{BuildSource, lock_for_span};
        use std::{collections::BTreeMap, sync::RwLock};

        let mut prior = compacted_job();
        let job = compacted_job();
        let compacted = BuildSource { layout: (false, true, 1, 17), bytes: 4096, gpu: job.dest };
        let entries = RwLock::new(BTreeMap::from([(job.dest, compacted)]));
        prior.placed_bytes = prior.reservation(&[], || entries.read().unwrap().get(&job.dest).copied()).bytes;
        let reserved = job.reservation(std::slice::from_ref(&prior), || {
            panic!("earlier same-destination job takes precedence")
        }).bytes;
        assert_eq!(reserved, 4096);
        // The earlier job's actual scratch refusal removes the compacted source.
        prior.info.UpdateScratchDataSizeInBytes = 2048;
        prior.scratch = Some((0x20000, 1024));
        let short = prior.plan(Some(compacted), prior.dest).scratch_bytes(&prior.info, prior.scratch, || {
            entries.write().unwrap().remove(&job.dest);
        });
        assert!(short.is_none());
        let mut acquired = Vec::new();
        let mut may_grow = true;
        let (locked, plan) = lock_for_span(
            || {
                let m = entries.write().unwrap();
                let plan = job.plan(m.get(&job.dest).copied(), job.dest);
                (m, plan)
            },
            Some(reserved), Some(8192), &mut may_grow,
            |bytes| {
                // A fresh snapshot is required even if a source reappears during placement.
                entries.try_write().expect("map released for placement").insert(job.dest, compacted);
                acquired.push(bytes);
                true
            },
        ).unwrap();
        assert_eq!(acquired, [8192]);
        assert_eq!((plan.source, plan.bytes), (job.dest, 4096));
        assert!(locked.contains_key(&job.dest));
        assert!(!may_grow);
    }

    #[test]
    fn recording_grows_for_a_full_build_only_within_the_title_range() {
        use super::lock_for_span;
        for (range, expected) in [(8192, Some(8192)), (4096, None)] {
            let mut job = compacted_job();
            job.info.ScratchDataSizeInBytes = 4096;
            job.scratch = Some((0x20000, 4096));
            let mut may_grow = true;
            let mut acquired = None;
            let (_, plan) = lock_for_span(
                || ((), job.plan(None, job.dest)), Some(4096), Some(range), &mut may_grow,
                |bytes| { acquired = Some(bytes); true },
            ).unwrap();
            assert_eq!(plan.scratch_bytes(&job.info, job.scratch, || panic!("full scratch fits")), Some(4096));
            assert_eq!(acquired, expected);
            assert_eq!((plan.flags, plan.source, plan.bytes), (1, 0, 8192));
            assert_eq!(plan.bytes <= super::build_room(acquired.or(Some(4096)), Some(range)), expected.is_some());
        }
    }

    #[test]
    fn recording_bounds_retries_and_stops_if_sparse_backing_is_unavailable() {
        use super::lock_for_span;
        let job = compacted_job();
        let mut may_grow = true;
        assert!(lock_for_span(
            || ((), job.plan(None, job.dest)), Some(4096), Some(8192), &mut may_grow, |_| false,
        ).is_none());
        let (_, plan) = lock_for_span(
            || ((), job.plan(None, job.dest)), Some(4096), Some(8192), &mut may_grow,
            |_| panic!("growth budget already consumed"),
        ).unwrap();
        assert!(plan.bytes > super::build_room(Some(4096), Some(8192)));
    }

    #[test]
    fn recording_selects_cached_indices_only_from_the_locked_update() {
        use std::sync::Arc;
        use super::{BuildSource, D3D12_RAYTRACING_GEOMETRY_DESC, Kept, standing};
        let job = compacted_job();
        let current = BuildSource { layout: (false, true, 1, 17), bytes: 4096, gpu: job.dest };
        assert!(standing(&job, &[], current));
        assert!(!standing(&job, &[compacted_job()], current));
        assert!(!standing(&job, &[], BuildSource { gpu: job.dest + 4096, ..current }));
        let update = job.plan(Some(current), job.dest);
        let snapshot = Arc::new(Kept { resource: (), at: vec![(0, 0x3000, 1, false)] });
        let replacement = Arc::new(Kept { resource: (), at: vec![(0, 0x4000, 1, false)] });
        let decodes = [(0, (0x9000, 0), 1, false, 1024)];
        assert!(super::same_decodes(&snapshot.at, &decodes));
        assert!(super::same_decodes(&replacement.at, &decodes));
        let select = |plan: &super::BuildPlan, source| {
            let mut geometry = [D3D12_RAYTRACING_GEOMETRY_DESC::default()];
            let reused = plan.install_cached_indices(&snapshot, source, &mut geometry);
            // SAFETY: this fixture describes one triangle geometry.
            (reused, unsafe { geometry[0].Anonymous.Triangles.IndexBuffer })
        };
        assert_eq!(select(&update, Some(&snapshot)), (true, 0x3000));
        assert_eq!(select(&update, Some(&replacement)), (false, 0));
        assert_eq!(select(&update, None), (false, 0));
        assert_eq!(select(&job.plan(None, job.dest), Some(&snapshot)), (false, 0));
    }

    #[test]
    fn non_update_reserves_full_bytes_with_an_earlier_compacted_job() {
        let mut prior = compacted_job();
        prior.placed_bytes = 4096;
        let mut job = compacted_job();
        job.flags &= !0x20;
        let plan = job.reservation(&[prior], || panic!("full build needs no map lookup"));
        assert_eq!((plan.flags, plan.source, plan.bytes), (1, 0, 8192));
    }

    #[test]
    fn update_fallback_uses_the_source_standing_at_record_time() {
        use super::{BuildSource, plan_build};

        let gpu = 0x10000;
        let source = BuildSource { layout: (false, true, 3, 17), bytes: 4096, gpu };
        let plan = |current| plan_build(current, false, 0x23, 17, gpu, 8192);
        let before = plan(Some(source));
        assert_eq!((before.flags, before.source, before.bytes), (0x23, gpu, 4096));
        for current in [
            None,
            Some(BuildSource { layout: (false, true, 1, 17), ..source }),
            Some(BuildSource { layout: (false, true, 3, 18), ..source }),
            Some(BuildSource { gpu: gpu + 4096, ..source }),
        ] {
            let after = plan(current);
            assert_eq!((after.flags, after.source, after.bytes), (3, 0, 8192));
        }
        let replaced = plan(Some(BuildSource { bytes: 6144, ..source }));
        assert_eq!((replaced.flags, replaced.source, replaced.bytes), (0x23, gpu, 6144));
    }

    #[test]
    fn update_fallback_reserves_full_bytes_for_incompatible_layouts() {
        use super::{BuildSource, D3D12_RAYTRACING_GEOMETRY_DESC, geom_signature, plan_build};

        let mut triangle = D3D12_RAYTRACING_GEOMETRY_DESC::default();
        let bare = geom_signature(false, 1, &[triangle]);
        triangle.Anonymous.Triangles.Transform3x4 = 0x1000;
        let transformed = geom_signature(false, 1, &[triangle]);
        let current = BuildSource { layout: (false, true, 3, transformed), bytes: 4096, gpu: 0x10000 };
        let reserve = |s, flags, sig| plan_build(Some(s), false, flags, sig, 0x10000, 8192).bytes;
        assert_eq!(reserve(current, 0x23, transformed), 4096);
        for bytes in [4096, 12288] {
            let s = BuildSource { bytes, ..current };
            assert_eq!(reserve(s, 0x21, transformed), 8192, "different build flags");
            assert_eq!(reserve(s, 0x23, bare), 8192, "different transform presence");
            assert_eq!(reserve(s, 0x23, geom_signature(false, 2, &[triangle, triangle])), 8192, "different geometry count");
        }
    }

    #[test]
    fn a_build_never_writes_past_the_range_the_title_gave_it() {
        use super::{BuildSource, build_room, geom_signature, plan_build};

        let decide = |existing: (bool, bool, u32, u64),
                      flags: u32,
                      sig: u64,
                      standing: u64,
                      full: u64,
                      span: Option<u64>,
                      range: Option<u64>| {
            let source = BuildSource { layout: existing, bytes: standing, gpu: 0x10000 };
            let plan = plan_build(Some(source), false, flags, sig, 0x10000, full);
            plan.bytes <= build_room(span, range)
        };
        let sig = geom_signature(false, 3, &[]);
        let other = geom_signature(false, 4, &[]);
        let existing = (false, true, 0x05, sig);
        const KIB4: u64 = 4096;
        const KIB8: u64 = 8192;

        assert!(decide(existing, 0x25, sig, KIB4, KIB8, None, Some(KIB4)));
        assert!(!decide(existing, 0x25, other, KIB4, KIB8, None, Some(KIB4)));
        assert_eq!(build_room(Some(2048), Some(KIB4)), 2048);
        assert!(!decide(existing, 0x25, sig, KIB4, KIB8, Some(2048), Some(KIB4)));
        assert_eq!(build_room(None, None), u64::MAX);
        assert!(decide(existing, 0x05, sig, KIB4, KIB8, None, None));

        const COMPACTED: u64 = 42_112;
        const REBUILD: u64 = 64_896;
        assert!(!decide(existing, 0x25, other, COMPACTED, REBUILD, None, Some(COMPACTED)));
        assert!(!decide(existing, 0x25, other, COMPACTED, REBUILD, Some(65_536), Some(COMPACTED)));
        assert!(decide(existing, 0x25, sig, COMPACTED, REBUILD, None, Some(COMPACTED)));
        assert!(decide(existing, 0x25, sig, COMPACTED, REBUILD, Some(65_536), Some(COMPACTED)));
        assert_eq!(plan_build(None, false, 0x25, sig, 0x10000, REBUILD).bytes, REBUILD);
    }

    #[test]
    fn update_compatible_rejects_flag_and_geometry_mismatches() {
        use super::{
            D3D12_RAYTRACING_GEOMETRY_DESC, D3D12_RAYTRACING_GEOMETRY_DESC_0,
            D3D12_RAYTRACING_GEOMETRY_FLAG_NONE, D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE,
            D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC, D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
            DXGI_FORMAT_R16_UINT, DXGI_FORMAT_R32_UINT, DXGI_FORMAT_R32G32B32_FLOAT,
            geom_signature, update_compatible,
        };

        let make_tri = |vcount, icount, ifmt, transform, flags| D3D12_RAYTRACING_GEOMETRY_DESC {
            Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
            Flags: flags,
            Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 {
                Triangles: D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
                    Transform3x4: transform,
                    IndexFormat: ifmt,
                    VertexFormat: DXGI_FORMAT_R32G32B32_FLOAT,
                    IndexCount: icount,
                    VertexCount: vcount,
                    IndexBuffer: 0,
                    VertexBuffer: Default::default(),
                },
            },
        };

        let base_geom = [make_tri(100, 300, DXGI_FORMAT_R16_UINT, 0, D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE)];
        let sig_base = geom_signature(false, 1, &base_geom);
        let existing = (false, true, 0x05, sig_base); // ALLOW_UPDATE | PREFER_FAST_TRACE

        // Exact match with PERFORM_UPDATE (0x20) set is allowed.
        assert!(update_compatible(existing, false, 0x25, sig_base));
        // Moving vertex/index addresses (not hashed) with identical topology stays compatible.
        assert!(update_compatible(existing, false, 0x25, geom_signature(false, 1, &base_geom)));
        // Mismatched non-update build flags (e.g. PREFER_FAST_BUILD vs PREFER_FAST_TRACE) rejected.
        assert!(!update_compatible(existing, false, 0x29, sig_base));
        // Mismatched level or non-updatable structure rejected.
        assert!(!update_compatible(existing, true, 0x25, sig_base));
        assert!(!update_compatible((false, false, 0x05, sig_base), false, 0x25, sig_base));
        // Any topology/format/flag/transform-presence change invalidates the signature.
        let diff_vcount = [make_tri(101, 300, DXGI_FORMAT_R16_UINT, 0, D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE)];
        let diff_icount = [make_tri(100, 303, DXGI_FORMAT_R16_UINT, 0, D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE)];
        let diff_ifmt = [make_tri(100, 300, DXGI_FORMAT_R32_UINT, 0, D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE)];
        let diff_xform = [make_tri(100, 300, DXGI_FORMAT_R16_UINT, 0x1000, D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE)];
        let diff_gflag = [make_tri(100, 300, DXGI_FORMAT_R16_UINT, 0, D3D12_RAYTRACING_GEOMETRY_FLAG_NONE)];
        for alt in [&diff_vcount, &diff_icount, &diff_ifmt, &diff_xform, &diff_gflag] {
            let sig = geom_signature(false, 1, alt);
            assert!(!update_compatible(existing, false, 0x25, sig));
        }
        // TLAS instance count mismatch also rejected (VUID-vkCmdBuildAccelerationStructuresKHR-primitiveCount-03769).
        let tlas_sig_10 = geom_signature(true, 10, &[]);
        let tlas_sig_11 = geom_signature(true, 11, &[]);
        assert!(update_compatible((true, true, 0x01, tlas_sig_10), true, 0x21, tlas_sig_10));
        assert!(!update_compatible((true, true, 0x01, tlas_sig_10), true, 0x21, tlas_sig_11));
    }

    #[test]
    fn counts_buffer_uses_device_local_vram_without_diagnostics_and_covers_all_slots() {
        use super::{
            COUNT_DWORDS, COUNTS_BYTES, COUNTS_DWORDS, CountsHeap, POSITION_COUNTS, POSITION_COUNTS_AT,
            counts_heap_for,
        };

        assert_eq!(counts_heap_for(false), CountsHeap::DeviceLocal);
        assert_eq!(counts_heap_for(true), CountsHeap::CpuShared);
        #[cfg(not(feature = "diagnostics"))]
        assert_eq!(counts_heap_for(cfg!(feature = "diagnostics")), CountsHeap::DeviceLocal);
        #[cfg(feature = "diagnostics")]
        assert_eq!(counts_heap_for(cfg!(feature = "diagnostics")), CountsHeap::CpuShared);

        // Buffer must cover both translated-site + instance-miss counters and the 16 replacement
        // position counters starting at byte 34000 (RT_COUNTS_AT).
        assert_eq!(COUNTS_BYTES, u64::from(COUNTS_DWORDS) * 4);
        assert!(COUNTS_BYTES >= u64::from(COUNT_DWORDS) * 4);
        assert!(COUNTS_BYTES >= 34000 + u64::from(POSITION_COUNTS) * 4);
        assert_eq!(POSITION_COUNTS_AT * 4, 34000);
    }
}

#[cfg(test)]
mod give_sizes_barrier_tests {
    use super::PostCopyBarriers;

    #[test]
    fn empty_targets_produce_no_barriers() {
        let barriers = PostCopyBarriers::new(|| 0usize);
        assert!(barriers.as_slice().is_empty());
    }

    #[test]
    fn duplicate_keys_within_inline_capacity_preserve_order_and_evaluate_once() {
        let mut barriers = PostCopyBarriers::new(|| 0usize);
        let mut calls = 0usize;
        for key in [7usize, 3, 7, 9, 3, 7] {
            barriers.push(
                key,
                || {
                    calls += 1;
                    key * 10
                },
                || 0usize,
            );
        }
        assert_eq!(calls, 3);
        assert_eq!(barriers.as_slice(), [70, 30, 90]);
    }

    #[test]
    fn overflow_past_inline_capacity_deduplicates_preserving_order() {
        let mut barriers = PostCopyBarriers::new(|| 0usize);
        let mut calls = 0usize;
        for key in (0usize..256).chain((0usize..256).rev()) {
            barriers.push(
                key,
                || {
                    calls += 1;
                    key * 10
                },
                || 0usize,
            );
        }
        assert_eq!(calls, 256);
        let expected: Vec<usize> = (0..256).map(|k| k * 10).collect();
        assert_eq!(barriers.as_slice(), expected.as_slice());
    }
}

#[cfg(test)]
mod visibility_tests {
    use super::{Recorded, from_newest_submitted, visible_version};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn recorded(list: u64, submitted: bool) -> Recorded {
        Recorded { list, submitted: Arc::new(AtomicBool::new(submitted)) }
    }

    fn see(list: u64, current: &Recorded, earlier: &[Recorded]) -> Option<Option<usize>> {
        visible_version(list, current, earlier, |r| r)
    }

    #[test]
    fn direct_trace_ignores_a_foreign_first_build_until_submission() {
        let first = recorded(10, false);
        assert_eq!(see(20, &first, &[]), None);
        assert_eq!(see(10, &first, &[]), Some(None));
        first.submitted.store(true, Ordering::Release);
        assert_eq!(see(20, &first, &[]), Some(None));
    }

    #[test]
    fn direct_trace_binds_its_own_or_the_newest_submitted_version() {
        let mut earlier = vec![recorded(10, true)];
        let own = recorded(20, false);
        // Its own list sees the new version; another sees the submitted one.
        assert_eq!(see(20, &own, &earlier), Some(None));
        assert_eq!(see(40, &own, &earlier), Some(Some(0)));
        // A rebuild on a third list over the pending one keeps both earlier versions.
        earlier.push(own.clone());
        from_newest_submitted(&mut earlier, Recorded::submitted);
        assert_eq!(earlier.len(), 2);
        let foreign = recorded(30, false);
        assert_eq!(see(30, &foreign, &earlier), Some(None));
        assert_eq!(see(20, &foreign, &earlier), Some(Some(1)));
        assert_eq!(see(40, &foreign, &earlier), Some(Some(0)));
        // Once the middle one is submitted, it is what other lists see, and the oldest goes.
        own.submitted.store(true, Ordering::Release);
        assert_eq!(see(40, &foreign, &earlier), Some(Some(1)));
        from_newest_submitted(&mut earlier, Recorded::submitted);
        assert_eq!(earlier.len(), 1);
        assert_eq!(earlier[0].list, 20);
    }

    #[test]
    fn a_list_never_submitted_is_never_seen_by_another() {
        // Reset without a submission: its id is gone, and its flag stays down.
        let dropped = recorded(10, false);
        let earlier = vec![recorded(5, true)];
        for list in [11, 12, 13] {
            assert_eq!(see(list, &dropped, &earlier), Some(Some(0)));
        }
        let mut none_submitted = vec![recorded(1, false), recorded(2, false)];
        from_newest_submitted(&mut none_submitted, Recorded::submitted);
        assert_eq!(none_submitted.len(), 2, "nothing is dropped before a submitted version");
        assert_eq!(see(3, &dropped, &none_submitted), None);
    }
}

#[cfg(test)]
mod swap_shown_tests {
    use super::{Shown, Slots};

    #[test]
    fn deferred_swap_retires_old_holds_and_spans_for_built_and_bound_slots() {
        let mut slots = Slots::<u32, u32, u32>::default();
        let dest = 0x1_0000;
        let gpu = 0x1_0000;
        let first = slots.pending.begin(dest);
        assert!(slots.pending.accept(dest, first));
        let initial = Shown { resource: 1, gpu, span: Some(10), holds: Some(100) };
        slots.built.insert(dest, initial.clone());
        assert!(slots.bind(7, dest, Some(initial)).is_none());

        // Recording a rebuild only allocates a token; prior holds/spans remain live until deferred drop.
        let rebuild = slots.pending.begin(dest);
        assert_eq!(slots.built[&dest].holds, Some(100));
        assert_eq!(slots.by_handle[&7].shown.as_ref().unwrap().holds, Some(100));

        // When the rebuilding submission completes, apply_deferred_swap swaps and returns old guards.
        let (old_holds, old_spans) = slots.apply_deferred_swap(dest, rebuild, gpu, &Some(200), &Some(20));
        assert_eq!(old_holds, vec![100, 100]);
        assert_eq!(old_spans, vec![10, 10]);
        assert_eq!(slots.built[&dest].holds, Some(200));
        assert_eq!(slots.built[&dest].span, Some(20));
        assert_eq!(slots.by_handle[&7].shown.as_ref().unwrap().holds, Some(200));
        assert_eq!(slots.by_handle[&7].shown.as_ref().unwrap().span, Some(20));
    }

    #[test]
    fn stale_or_invalidated_deferred_swap_does_not_regress_holds() {
        let mut slots = Slots::<u32, u32, u32>::default();
        let dest = 0x2_0000;
        let gpu = 0x2_0000;
        let t0 = slots.pending.begin(dest);
        assert!(slots.pending.accept(dest, t0));
        slots.built.insert(dest, Shown { resource: 1, gpu, span: Some(10), holds: Some(100) });

        let t1 = slots.pending.begin(dest);
        let t2 = slots.pending.begin(dest);
        // Newer rebuild finishes first.
        let (h2, s2) = slots.apply_deferred_swap(dest, t2, gpu, &Some(300), &Some(30));
        assert_eq!((h2, s2), (vec![100], vec![10]));
        // Older rebuild finishing out-of-order is rejected and leaves t2's holds intact.
        let (h1, s1) = slots.apply_deferred_swap(dest, t1, gpu, &Some(200), &Some(20));
        assert!(h1.is_empty() && s1.is_empty());
        assert_eq!(slots.built[&dest].holds, Some(300));

        // Invalidating the destination blocks pending swaps even if rebuilt later.
        let t3 = slots.pending.begin(dest);
        assert!(slots.pending.invalidate(dest, &mut slots.built).is_some());
        let (h3, s3) = slots.apply_deferred_swap(dest, t3, gpu, &Some(400), &Some(40));
        assert!(h3.is_empty() && s3.is_empty());
    }
}

#[cfg(test)]
mod sanitized_update_tests {
    use super::{
        ALLOW_UPDATE, BuildSource, D3D12_RAYTRACING_GEOMETRY_DESC, DXGI_FORMAT_R16_UINT,
        DXGI_FORMAT_R32G32B32_FLOAT, Job, built_updatable, geom_signature, standing, update_compatible,
    };

    #[test]
    fn a_structure_of_sanitized_positions_is_never_updated() {
        assert!(built_updatable(ALLOW_UPDATE, false));
        assert!(!built_updatable(ALLOW_UPDATE, true));
        assert!(!built_updatable(0, false));

        let mut g = D3D12_RAYTRACING_GEOMETRY_DESC::default();
        g.Anonymous.Triangles.VertexFormat = DXGI_FORMAT_R32G32B32_FLOAT;
        g.Anonymous.Triangles.VertexCount = 9;
        g.Anonymous.Triangles.IndexFormat = DXGI_FORMAT_R16_UINT;
        g.Anonymous.Triangles.IndexCount = 12;
        let sig = geom_signature(false, 1, &[g]);

        let sanitized_existing = (false, built_updatable(0x5, true), 0x5, sig);
        assert!(!update_compatible(sanitized_existing, false, 0x25, sig));

        let plain_existing = (false, built_updatable(0x5, false), 0x5, sig);
        assert!(update_compatible(plain_existing, false, 0x25, sig));

        // Even if an existing structure was plain-updatable, a new job with sanitized positions
        // must force a full build and never reuse cached update state.
        let mut job = Job { dest: 0x10000, flags: 0x25, geom_sig: sig, ..Default::default() };
        job.info.ResultDataMaxSizeInBytes = 8192;
        job.positions.push((0, (0x8000, 0), 9, 8));
        let source = BuildSource { layout: plain_existing, bytes: 4096, gpu: job.dest };
        assert!(!standing(&job, &[], source));
        let plan = job.plan(Some(source), job.dest);
        assert!(!plan.updating());
        assert_eq!(plan.source, 0);
        assert_eq!(plan.bytes, 8192);

        // A prior sanitized job in the same batch cannot serve as an update source either.
        let mut prior = Job { dest: 0x10000, flags: 0x05, geom_sig: sig, placed_bytes: 4096, ..Default::default() };
        prior.positions.push((0, (0x8000, 0), 9, 8));
        let mut next = Job { dest: 0x10000, flags: 0x25, geom_sig: sig, ..Default::default() };
        next.info.ResultDataMaxSizeInBytes = 8192;
        let reserved = next.reservation(&[prior], || panic!("prior in batch takes precedence"));
        assert!(!reserved.updating());
        assert_eq!(reserved.bytes, 8192);
    }
}

#[cfg(test)]
mod pre_copy_uav_targets_tests {
    use super::pre_copy_uav_targets;

    #[test]
    fn an_in_place_structure_copy_needs_no_destination() {
        let source = 0x1_0000_0100;
        assert!(!super::needs_structure_copy(source, source));
        assert!(super::needs_structure_copy(0x100, source));
        assert!(super::needs_structure_copy(source + 256, source));
    }

    #[test]
    fn pre_copy_uav_targets_includes_dest_and_positions_pool_without_duplicates() {
        // Distinct AS buffers + positions copy: barriers all three in one batch.
        let (targets, len) = pre_copy_uav_targets(1u32, 2, Some(3));
        assert_eq!(&targets[..len], &[1, 2, 3]);

        // Distinct AS buffers without positions copy: barriers source and destination.
        let (targets, len) = pre_copy_uav_targets(1u32, 2, None);
        assert_eq!(&targets[..len], &[1, 2]);

        // Suballocated source and destination in the same buffer + positions copy: deduplicates AS buffer.
        let (targets, len) = pre_copy_uav_targets(1u32, 1, Some(3));
        assert_eq!(&targets[..len], &[1, 3]);

        // Same AS buffer and no positions copy: single barrier.
        let (targets, len) = pre_copy_uav_targets(1u32, 1, None);
        assert_eq!(&targets[..len], &[1]);
    }
}

#[cfg(test)]
mod drop_unbuilt_tests {
    use super::drop_unbuilt_for;

    #[test]
    fn drop_unbuilt_defaults_on_for_amd_and_honors_override() {
        assert!(drop_unbuilt_for(None, true));
        assert!(!drop_unbuilt_for(None, false));
        assert!(drop_unbuilt_for(Some(true), false));
        assert!(drop_unbuilt_for(Some(true), true));
        assert!(!drop_unbuilt_for(Some(false), true));
        assert!(!drop_unbuilt_for(Some(false), false));
    }
}

#[cfg(test)]
mod meshlet_bounds_tests {
    #[test]
    fn decode_and_positions_shaders_compile() {
        use super::{D3DCompile, DECODE, ID3DBlob, PCSTR, POSITIONS, s};

        for (name, src) in [("DECODE", DECODE), ("POSITIONS", POSITIONS)] {
            assert!(!src.contains("[noinline]"), "{name} must never use [noinline]");
            let mut code: Option<ID3DBlob> = None;
            let mut errors: Option<ID3DBlob> = None;
            // SAFETY: static source string and entry/target literals live for the call.
            let res = unsafe {
                D3DCompile(
                    src.as_ptr().cast(),
                    src.len(),
                    PCSTR::null(),
                    None,
                    None,
                    s!("main"),
                    s!("cs_5_1"),
                    0,
                    0,
                    &mut code,
                    Some(&mut errors),
                )
            };
            assert!(res.is_ok(), "{name} shader failed to compile: {res:?}");
            let blob = code.expect("compiled DXBC blob");
            // SAFETY: valid COM blob returned by D3DCompile.
            assert!(unsafe { blob.GetBufferSize() } > 0);
        }
    }
}

#[cfg(test)]
mod compact_prebuilt_tests {
    use super::{CompactRecording, Recorded, compact_prebuilt_allowed_for};
    use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
    use crate::host::AmdGeneration;

    #[test]
    fn compact_prebuilt_only_allows_rdna2_and_rdna3_and_blocks_rdna4() {
        assert!(!compact_prebuilt_allowed_for(None, AmdGeneration::Rdna2));
        assert!(!compact_prebuilt_allowed_for(None, AmdGeneration::Rdna3));
        assert!(compact_prebuilt_allowed_for(Some(true), AmdGeneration::Rdna2));
        assert!(compact_prebuilt_allowed_for(Some(true), AmdGeneration::Rdna3));
        assert!(!compact_prebuilt_allowed_for(Some(false), AmdGeneration::Rdna3));
        assert!(!compact_prebuilt_allowed_for(Some(true), AmdGeneration::Rdna4));
        assert!(!compact_prebuilt_allowed_for(Some(true), AmdGeneration::Rdna1));
        assert!(!compact_prebuilt_allowed_for(Some(true), AmdGeneration::Other));
    }

    #[test]
    fn publication_requires_submission_and_the_end_of_all_replays() {
        for submitted in [false, true] {
            let token = Arc::new(());
            let copy = CompactRecording {
                held: Arc::downgrade(&token),
                recorded: Recorded { list: 1, submitted: Arc::new(AtomicBool::new(false)) },
            };
            assert_eq!(copy.done(), None);
            copy.recorded.submitted.store(submitted, Ordering::Release);
            assert_eq!(copy.done(), None);
            drop(token);
            assert_eq!(copy.done(), Some(submitted));
        }
    }
}
