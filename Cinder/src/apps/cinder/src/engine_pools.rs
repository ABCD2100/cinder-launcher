// SPDX-License-Identifier: GPL-3.0-or-later
// Adapted from:
// - VODKA PR #3802 (15449c1f32, @sanleesam): `record_room.rs` (40k draw-record pool + TLS fallback)
// - PengVIn bd66bedcb0c35edd55cee7e90a3a0a9e207dce47: `constant_heap.rs` (256 MiB overflow)
// - PengVIn patch 973e0a694e (rev 57bb32f62d5d382fc860c6dcc5a3b5035bf84be1): `scene_pool.rs` (128 MiB queue)
// Cinder: unified retail-image signature verification, Windows VirtualAlloc/VirtualQuery
// backend, master escape hatch `CINDER_ENGINE_POOLS=0` (default ON), per-pool overrides.
//! Engine fixed-pool expansions for the retail title image (`1.0.2.1`):
//!
//! 1. **Draw-record pool (`record_room`, VODKA `#3802`)**: expands the 20,000-entry
//!    48-byte `gpupool_record48` pool to 40,000 entries inside the already-committed
//!    unused tail of its frame-heap region (zero extra memory) and installs a
//!    per-thread 64-byte-aligned TLS scratch fallback on exhaustion to prevent
//!    the null-pointer crash at `+0x4f3fc13`.
//!    *Why 40,000 + TLS fallback instead of PengVIn's 80,000 `at_pool` patch:*
//!    the title's unchecked per-frame deferred free list (`+0x8F71F50`, filled by
//!    `+0xB4480`) holds at most 40,000 indices (`8 + 40_000 * 4 = 0x27108` bytes).
//!    Capping at 40,000 avoids overrunning that list while the TLS scratch guard
//!    eliminates exhaustion crashes even under `tree_lod` 2x/3x.
//! 2. **Per-instance constant heap (`constant_heap`, PengVIn `bd66bedc`)**: extends
//!    the title's graphics-region placeholder by 256 MiB and serves 4 MiB on-demand
//!    overflow chunks whenever the stock 18 MiB bitmap allocator (`+0xf9f00`) runs
//!    dry, preventing multi-second freezes, trap `+0x3e42d40`, and GPU TDR under
//!    high LOD / dense downtown scenes.
//! 3. **Scene completion queue (`scene_pool`, PengVIn `973e0a694e`)**: relocates
//!    the unchecked 47,500-entry queue (`+0x940bff0`, whose 47,501st entry clobbers
//!    its own cursor at `+0x957f170`) to a 128 MiB (4,194,304-entry) buffer within
//!    1.75 GiB of the image and retargets all 47 verified references.
//!
//! Every sub-patch verifies all byte signatures before allocating or modifying any
//! code. Set `CINDER_ENGINE_POOLS=0` to disable all three, or `CINDER_RECORD_POOL=0`
//! to disable only the draw-record pool expansion.

use std::cell::UnsafeCell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

const RETAIL: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

#[derive(Clone, Copy)]
struct Site {
    at: usize,
    what: &'static str,
    bytes: &'static [u8],
}

fn bytes_match(base: usize, size: usize, at: usize, expected: &[u8]) -> bool {
    if at.checked_add(expected.len()).is_none_or(|end| end > size) {
        return false;
    }
    // SAFETY: `[at, at + expected.len())` is bounds-checked within the mapped image.
    unsafe { std::slice::from_raw_parts((base + at) as *const u8, expected.len()) == expected }
}

fn site_matches(base: usize, size: usize, site: &Site) -> bool {
    bytes_match(base, size, site.at, site.bytes)
}

#[repr(C)]
#[derive(Default)]
struct MemoryBasicInformation {
    base_address: *mut c_void,
    allocation_base: *mut c_void,
    allocation_protect: u32,
    partition_id: u16,
    _pad: u16,
    region_size: usize,
    state: u32,
    protect: u32,
    kind: u32,
}

const MEM_COMMIT: u32 = 0x1000;
const MEM_RESERVE: u32 = 0x2000;
const MEM_RELEASE: u32 = 0x8000;
const MEM_FREE: u32 = 0x10000;
const PAGE_READWRITE: u32 = 0x04;
const PAGE_EXECUTE_READ: u32 = 0x20;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn VirtualAlloc(address: *const c_void, size: usize, alloc_type: u32, protect: u32) -> *mut c_void;
    fn VirtualProtect(address: *const c_void, size: usize, new_protect: u32, old_protect: *mut u32) -> i32;
    fn VirtualFree(address: *mut c_void, size: usize, free_type: u32) -> i32;
    fn VirtualQuery(address: *const c_void, buffer: *mut MemoryBasicInformation, length: usize) -> usize;
    fn GetCurrentProcess() -> *mut c_void;
    fn FlushInstructionCache(process: *mut c_void, base: *const c_void, size: usize) -> i32;
}

fn pools_enabled() -> bool {
    cinder_core::switch::asked("CINDER_ENGINE_POOLS").unwrap_or(true)
}

/// Installs verified engine fixed-pool expansions for the retail image at
/// `base` (`size` bytes). Call before any title thread runs.
///
/// The zero-overhead 40,000-entry draw-record pool (`record_room`, VODKA #3802 /
/// vodka-rdna #349) is enabled by default unless `CINDER_RECORD_POOL=0` (compat
/// `LARP_RECORD_POOL=0`); `constant_heap` and `scene_pool` remain gated by
/// `CINDER_ENGINE_POOLS`.
pub(crate) fn install(hash: &str, base: usize, size: usize) {
    if !hash.eq_ignore_ascii_case(RETAIL) {
        return;
    }
    record_room::install(base, size);
    record_guard::install(hash, base, size);
    if !pools_enabled() {
        tracing::info!("engine pools: constant_heap/scene_pool disabled (CINDER_ENGINE_POOLS=0)");
        return;
    }
    constant_heap::install(base, size);
    scene_pool::install(base, size);
}

/// Logs the constant-heap & overflow watermark for device-loss diagnostics.
#[allow(dead_code)]
pub(crate) fn constant_heap_at_device_loss() {
    constant_heap::at_device_loss();
}

// ============================================================================
// 1. Draw-record pool expansion + TLS exhaustion guard (VODKA #3802)
// ============================================================================
mod record_room {
    use super::*;

    const RECORDS: usize = 40_000;
    const RECORD_SIZE: usize = 48;
    const MOST_RECORDS: usize = 40_000;

    const LAID_OUT_RVA: usize = 0xCB_A720;
    const LAID_OUT_BYTES: [u8; 5] = [0xE8, 0x4B, 0xDA, 0x00, 0x00];
    const RECORDS_PTR_RVA: usize = 0x77A_E2F8;
    const BYTES_RVA: usize = 0x77A_E300;
    const REGION_RVA: usize = 0x77A_EB08;
    const REGION_SIZE_RVA: usize = 0x77A_EB18;

    /// `mov [rsi], eax; mov rax, rdi` inside the pool allocator (`+0x4F3FC06`).
    const TAKEN_RVA: usize = 0x4F3_FC06;
    const TAKEN_BYTES: [u8; 5] = [0x89, 0x06, 0x48, 0x89, 0xF8];
    const NONE_INDEX_RVA: usize = 0x6BA_7C30;

    struct Room {
        base: usize,
        records: usize,
    }

    static ROOM: OnceLock<Room> = OnceLock::new();
    static REFUSED: AtomicU64 = AtomicU64::new(0);

    #[repr(align(64))]
    struct Scratch {
        cell: UnsafeCell<[u8; 64]>,
    }

    thread_local! {
        static SCRATCH: Scratch = const { Scratch { cell: UnsafeCell::new([0; 64]) } };
    }

    extern "system" fn full() -> *mut u8 {
        let n = REFUSED.fetch_add(1, Ordering::Relaxed) + 1;
        if n.is_power_of_two() {
            tracing::warn!(
                count = n,
                "record pool: full; affected draws may temporarily lack textures"
            );
        }
        SCRATCH.with(|scratch| scratch.cell.get().cast())
    }

    /// Replaces `mov [rsi], eax; mov rax, rdi` with a null check on `rdi`:
    /// when `rdi == 0`, calls `full()` for a per-thread 64-byte scratch buffer
    /// and loads the `none` index from `none_addr`.
    pub(super) fn taken_stub(full_fn: usize, none_addr: usize) -> Vec<u8> {
        let mut stub = vec![0x48, 0x85, 0xFF, 0x75, 0]; // test rdi, rdi; jnz behind
        stub.extend([0x48, 0x83, 0xEC, 0x28, 0x48, 0xB8]); // sub rsp, 28h; mov rax, full_fn
        stub.extend((full_fn as u64).to_le_bytes());
        stub.extend([
            0xFF, 0xD0, // call rax
            0x48, 0x83, 0xC4, 0x28, // add rsp, 28h
            0x48, 0x89, 0xC7, // mov rdi, rax
            0x48, 0xB9, // mov rcx, none_addr
        ]);
        stub.extend((none_addr as u64).to_le_bytes());
        stub.extend([0x8B, 0x01]); // mov eax, [rcx]
        stub[4] = (stub.len() - 5) as u8;
        stub.extend([0x89, 0x06, 0x48, 0x89, 0xF8, 0xC3]); // mov [rsi], eax; mov rax, rdi; ret
        stub
    }

    pub(super) fn asked(value: Option<&str>) -> Option<usize> {
        let Some(text) = value.map(str::trim).filter(|t| !t.is_empty()) else {
            return Some(RECORDS);
        };
        match text.parse() {
            Ok(0) => None,
            Ok(records) => Some(records),
            Err(_) => {
                tracing::warn!(
                    "record pool: CINDER_RECORD_POOL={text} is not a number; using {RECORDS}"
                );
                Some(RECORDS)
            }
        }
    }

    pub(super) fn bytes(
        records: usize,
        pool: (usize, usize),
        region: (usize, usize),
    ) -> Option<usize> {
        let end = region.0.checked_add(region.1)?;
        if pool.0 < region.0
            || pool.1 == 0
            || !pool.1.is_multiple_of(RECORD_SIZE)
            || pool.0.checked_add(pool.1)? > end
        {
            return None;
        }
        let wanted = records
            .min(MOST_RECORDS)
            .checked_mul(RECORD_SIZE)?
            .min(end - pool.0);
        let wanted = wanted - wanted % RECORD_SIZE;
        (wanted > pool.1).then_some(wanted)
    }

    fn laid_out(_: usize, _: usize) {
        let Some(Room { base, records }) = ROOM.get() else {
            return;
        };
        // SAFETY: verified retail image globals written on this thread just before
        // the title builds the pool from them.
        unsafe {
            let long = |at: usize| ((base + at) as *const usize).read_volatile();
            let size = (base + BYTES_RVA) as *mut u32;
            let was = size.read_volatile() as usize;
            match bytes(
                *records,
                (long(RECORDS_PTR_RVA), was),
                (long(REGION_RVA), long(REGION_SIZE_RVA)),
            ) {
                Some(now) => {
                    size.write_volatile(now as u32);
                    tracing::info!(
                        "record pool: room for {} records (stock {})",
                        now / RECORD_SIZE,
                        was / RECORD_SIZE
                    );
                }
                None => tracing::info!("record pool: kept stock {} records", was / RECORD_SIZE),
            }
        }
    }

    pub(super) fn install(base: usize, size: usize) {
        let env = std::env::var("CINDER_RECORD_POOL")
            .or_else(|_| std::env::var("LARP_RECORD_POOL"))
            .ok();
        let Some(records) = asked(env.as_deref()) else {
            tracing::info!("record pool: disabled (CINDER_RECORD_POOL=0)");
            return;
        };
        if !bytes_match(base, size, LAID_OUT_RVA, &LAID_OUT_BYTES)
            || !bytes_match(base, size, TAKEN_RVA, &TAKEN_BYTES)
        {
            tracing::warn!("record pool: signature mismatch, leaving stock 20,000-entry pool");
            return;
        }
        if ROOM.set(Room { base, records }).is_err() {
            return;
        }
        // SAFETY: `LAID_OUT_BYTES` verified above; no title thread runs yet.
        if let Err(e) =
            unsafe { cinder_loader::call_after(base + LAID_OUT_RVA, &LAID_OUT_BYTES, laid_out, 0) }
        {
            tracing::warn!("record pool: stock size kept ({e})");
        }
        let stub = taken_stub(full as *const () as usize, base + NONE_INDEX_RVA);
        // SAFETY: `TAKEN_BYTES` verified above (2 whole instructions); no title thread runs yet.
        if let Err(e) = unsafe { cinder_loader::call_stub(base + TAKEN_RVA, &TAKEN_BYTES, &stub) } {
            tracing::warn!("record pool: exhaustion guard not installed ({e})");
        } else {
            tracing::info!(
                target_records = records.min(MOST_RECORDS),
                "record pool: 40k expansion + TLS exhaustion guard installed"
            );
        }
    }
}

// ============================================================================
// 2. Per-instance constant heap 256 MiB overflow (PengVIn bd66bedc)
// ============================================================================
mod constant_heap {
    use super::*;

    const NO_RUN: Site = Site {
        at: 0xfa018,
        what: "constant heap allocator finding no run",
        bytes: &[0x41, 0xb8, 0xff, 0xff, 0xff, 0xff, 0x45, 0x89, 0xfe],
    };

    const ALL_USED: Site = Site {
        at: 0xf9fe9,
        what: "constant heap allocator finding no free unit",
        bytes: &[0x41, 0xbe, 0xff, 0xff, 0xff, 0xff, 0xeb, 0x14],
    };

    /// `jmp +0x2d` from `ALL_USED` (`0xf9fe9`) to `NO_RUN` (`0xfa018`), padded with 6 NOPs.
    const ALL_USED_PATCH: [u8; 8] = [0xeb, 0x2d, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90];

    const GIVEN: Site = Site {
        at: 0xfa09a,
        what: "constant heap allocator handing a block out",
        bytes: &[
            0x48, 0x89, 0x01, 0x48, 0xc7, 0x41, 0x08, 0x00, 0x00, 0x00, 0x00,
        ],
    };

    const FREE: Site = Site {
        at: 0x4fb0330,
        what: "constant heap free",
        bytes: &[0x4a, 0x8d, 0x44, 0x02, 0xff],
    };

    const VIRTUAL_ALLOC: Site = Site {
        at: 0x5f3fcc0,
        what: "XMemVirtualAlloc import thunk",
        bytes: &[0xff, 0x25, 0x92, 0x3d, 0x85, 0x00],
    };
    const ALLOCATE_PAGES: Site = Site {
        at: 0x5f3fcd0,
        what: "XMemAllocatePhysicalPages import thunk",
        bytes: &[0xff, 0x25, 0x3a, 0x3d, 0x85, 0x00],
    };
    const MAP_PAGES: Site = Site {
        at: 0x5f3fce0,
        what: "XMemMapPhysicalPages import thunk",
        bytes: &[0xff, 0x25, 0x5a, 0x3d, 0x85, 0x00],
    };

    const RESERVE: Site = Site {
        at: 0x1e8645f,
        what: "graphics regions reservation size",
        bytes: &[
            0x4b, 0x8d, 0x34, 0x08, 0x4d, 0x89, 0xcd, 0x4d, 0x89, 0xc4, 0x49, 0x89, 0xce, 0x48,
            0x89, 0x55, 0x10, 0x48, 0x01, 0xfe, 0x48, 0x03, 0xb5, 0x80, 0x00, 0x00, 0x00, 0x48,
            0x83, 0xec, 0x30, 0x41, 0xb9, 0x07, 0x00, 0x00, 0x00, 0x31, 0xc9, 0x48, 0x89, 0xf2,
            0x41, 0xb8, 0x00, 0x20, 0x04, 0x00, 0xc7, 0x44, 0x24, 0x20, 0x01, 0x00, 0x00, 0x00,
            0x45, 0x31, 0xff,
        ],
    };

    pub(super) const TAIL: usize = 256 << 20;
    const HEAP: usize = 0x760e158;
    const BITMAP: usize = 0x760e170;
    const WORDS: usize = 0x760e178;
    const UNITS: usize = 0x760e17c;
    const MADE: usize = 0x760e1e0;

    const CARD_BASE: usize = 0x75df140;
    const LAST_ARENA: usize = 0x75df150;
    const SIZES: [usize; 3] = [0x75df168, 0x75df170, 0x75df178];
    const MOST_WORDS: u32 = 1 << 22;

    pub(super) const UNIT: usize = 16;
    pub(super) const CHUNK: usize = 4 << 20;
    const PAGE: usize = 64 << 10;

    const ARENA_KIND: u32 = 0x2040_6000;
    const GRAPHICS_HEAP: u64 = 0x27;
    const ARENA_PROTECTION: u32 = 0x2404;
    const PAGE_FLAGS: u64 = 0x280;

    pub(super) fn reserve_code(tail: u32) -> Vec<u8> {
        let mut code = vec![0x4b, 0x8d, 0xb4, 0x08];
        code.extend(tail.to_le_bytes());
        code.extend(&RESERVE.bytes[4..27]);
        code.extend([
            0x48, 0x83, 0xec, 0x08, 0x6a, 0x01, 0x48, 0x83, 0xec, 0x20, 0x31, 0xc9, 0x44, 0x8d,
            0x49, 0x07,
        ]);
        code.extend(&RESERVE.bytes[39..48]);
        code.extend(&RESERVE.bytes[56..]);
        code
    }

    /// RIP-relative indirect jump (`jmp qword ptr [rip+0]; dq dest`) that
    /// clobbers no registers.
    fn absolute_jump(dest: usize) -> [u8; 14] {
        let mut code = [0xff, 0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        code[6..14].copy_from_slice(&(dest as u64).to_le_bytes());
        code
    }

    pub(super) fn give_stub(give_fn: usize, given_addr: usize) -> Vec<u8> {
        let mut code = vec![0x51, 0x48, 0x83, 0xec, 0x28, 0x48, 0x89, 0xd1, 0x48, 0xb8];
        code.extend((give_fn as u64).to_le_bytes());
        code.extend([0xff, 0xd0, 0x48, 0x83, 0xc4, 0x28, 0x59]);
        code.extend(absolute_jump(given_addr));
        code
    }

    pub(super) fn free_stub(heap: usize, take_back_fn: usize, free_on: usize) -> Vec<u8> {
        let mut code = vec![0x49, 0xba];
        code.extend((heap as u64).to_le_bytes());
        code.extend([0x48, 0x89, 0xc8, 0x49, 0x2b, 0x02, 0x49, 0x3b, 0x42, 0x08]);
        let inside: Vec<u8> = FREE
            .bytes
            .iter()
            .copied()
            .chain(absolute_jump(free_on))
            .collect();
        code.extend([0x73, inside.len() as u8]);
        code.extend(inside);
        code.extend([0x48, 0x83, 0xec, 0x28, 0x48, 0xb8]);
        code.extend((take_back_fn as u64).to_le_bytes());
        code.extend([0xff, 0xd0, 0x48, 0x83, 0xc4, 0x28, 0xc3]);
        code
    }

    #[derive(Debug)]
    pub(super) struct Chunk {
        at: usize,
        units: usize,
        free: Vec<u64>,
        next: usize,
    }

    impl Chunk {
        pub(super) fn new(at: usize, bytes: usize) -> Self {
            let units = bytes / UNIT;
            let mut free = vec![u64::MAX; units.div_ceil(64)];
            if let (Some(last), rest @ 1..) = (free.last_mut(), units % 64) {
                *last = (1 << rest) - 1;
            }
            Self { at, units, free, next: 0 }
        }

        fn is_free(&self, unit: usize) -> bool {
            self.free[unit / 64] >> (unit % 64) & 1 != 0
        }

        fn run(&self, need: usize, from: usize, to: usize) -> Option<usize> {
            let (mut start, mut unit) = (from, from);
            while unit < to {
                if unit % 64 == 0 && unit == start && self.free[unit / 64] == 0 {
                    unit += 64;
                    start = unit;
                } else if self.is_free(unit) {
                    unit += 1;
                    if unit - start == need {
                        return Some(start);
                    }
                } else {
                    unit += 1;
                    start = unit;
                }
            }
            None
        }

        pub(super) fn give(&mut self, need: usize) -> Option<usize> {
            let first = self
                .run(need, self.next, self.units)
                .or_else(|| self.run(need, 0, self.units.min(self.next + need)))?;
            for unit in first..first + need {
                self.free[unit / 64] &= !(1 << (unit % 64));
            }
            self.next = first + need;
            Some(self.at + first * UNIT)
        }

        fn holds(&self, at: usize) -> bool {
            (self.at..self.at + self.units * UNIT).contains(&at)
        }

        pub(super) fn take_back(&mut self, at: usize, units: usize) -> usize {
            let first = (at - self.at) / UNIT;
            let mut were_used = 0;
            for unit in first..(first + units).min(self.units) {
                were_used += usize::from(!self.is_free(unit));
                self.free[unit / 64] |= 1 << (unit % 64);
            }
            were_used
        }
    }

    #[derive(Debug, Default)]
    pub(super) struct Overflow {
        pub(super) chunks: Vec<Chunk>,
        pub(super) used: usize,
    }

    impl Overflow {
        pub(super) fn give(
            &mut self,
            units: usize,
            more: impl FnOnce() -> Option<(usize, usize)>,
        ) -> Option<usize> {
            if units == 0 {
                return None;
            }
            let at = match self.chunks.iter_mut().rev().find_map(|c| c.give(units)) {
                Some(at) => at,
                None => {
                    let (at, bytes) = more()?;
                    let mut chunk = Chunk::new(at, bytes);
                    let at = chunk.give(units)?;
                    self.chunks.push(chunk);
                    at
                }
            };
            self.used += units * UNIT;
            Some(at)
        }

        pub(super) fn take_back(&mut self, at: usize, units: usize) -> bool {
            let Some(chunk) = self.chunks.iter_mut().find(|c| c.holds(at)) else {
                return false;
            };
            self.used -= chunk.take_back(at, units) * UNIT;
            true
        }

        pub(super) fn held(&self) -> usize {
            self.chunks.iter().map(|c| c.units * UNIT).sum()
        }
    }

    static BASE: AtomicUsize = AtomicUsize::new(0);
    static OVERFLOW: Mutex<Overflow> = Mutex::new(Overflow {
        chunks: Vec::new(),
        used: 0,
    });
    static OVERFLOW_HELD: AtomicU64 = AtomicU64::new(0);
    static OVERFLOW_USED: AtomicU64 = AtomicU64::new(0);
    static OVERFLOW_MOST: AtomicU64 = AtomicU64::new(0);
    static STRANGERS: AtomicU64 = AtomicU64::new(0);

    fn overflow() -> std::sync::MutexGuard<'static, Overflow> {
        OVERFLOW.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn count(ov: &Overflow) {
        let used = ov.used as u64;
        OVERFLOW_HELD.store(ov.held() as u64, Ordering::Relaxed);
        OVERFLOW_USED.store(used, Ordering::Relaxed);
        OVERFLOW_MOST.fetch_max(used, Ordering::Relaxed);
    }

    pub(super) fn in_reach(card_base: usize, at: usize, len: usize) -> bool {
        at >= card_base && at - card_base + len <= 1 << 32
    }

    pub(super) fn tail_start(
        card_base: usize,
        last_arena: usize,
        sizes: [usize; 3],
    ) -> Option<usize> {
        let end = last_arena.checked_add(sizes[2])?;
        (card_base != 0
            && card_base.checked_add(sizes.iter().sum())? == end
            && end.is_multiple_of(PAGE))
        .then_some(end)
    }

    fn chunk(base: usize, taken: usize) -> Option<(usize, usize)> {
        let word = |at: usize| {
            // SAFETY: verified retail image globals written at boot.
            unsafe { ((base + at) as *const usize).read_volatile() }
        };
        let card_base = word(CARD_BASE);
        let Some(start) = tail_start(card_base, word(LAST_ARENA), SIZES.map(word)) else {
            tracing::error!("constant heap: graphics regions do not match expected tail layout");
            return None;
        };
        static TAIL_AT: AtomicUsize = AtomicUsize::new(0);
        if let Err(first) = TAIL_AT.compare_exchange(0, start, Ordering::AcqRel, Ordering::Acquire)
            && first != start
        {
            tracing::error!(
                first = format_args!("{first:#x}"),
                now = format_args!("{start:#x}"),
                "constant heap: graphics regions relocated unexpectedly"
            );
            return None;
        }
        let at = start + taken;
        if taken + CHUNK > TAIL || !in_reach(card_base, at, CHUNK) {
            tracing::error!(taken_mb = taken >> 20, "constant heap: 256 MiB overflow tail exhausted");
            return None;
        }
        // SAFETY: import thunks verified at install; invoked with the exact
        // arena reservation/commit parameters the title uses.
        let (part, pages_for, map): (
            extern "win64" fn(*mut c_void, usize, u32, u64, u32) -> *mut c_void,
            extern "win64" fn(u64, *mut usize, *mut usize) -> i32,
            extern "win64" fn(*mut c_void, usize, *const usize) -> *mut c_void,
        ) = unsafe {
            (
                std::mem::transmute(base + VIRTUAL_ALLOC.at),
                std::mem::transmute(base + ALLOCATE_PAGES.at),
                std::mem::transmute(base + MAP_PAGES.at),
            )
        };
        if part(at as *mut c_void, CHUNK, ARENA_KIND, GRAPHICS_HEAP, ARENA_PROTECTION) as usize
            != at
        {
            tracing::error!(at = format_args!("{at:#x}"), "constant heap: XMemVirtualAlloc refused overflow chunk");
            return None;
        }
        let mut pages = vec![0usize; CHUNK / PAGE];
        let mut given = pages.len();
        if pages_for(PAGE_FLAGS, &mut given, pages.as_mut_ptr()) == 0 || given != pages.len() {
            tracing::error!("constant heap: XMemAllocatePhysicalPages failed for overflow chunk");
            return None;
        }
        if map(at as *mut c_void, pages.len(), pages.as_ptr()).is_null() {
            tracing::error!(at = format_args!("{at:#x}"), "constant heap: XMemMapPhysicalPages failed for overflow chunk");
            return None;
        }
        Some((at, CHUNK))
    }

    extern "win64" fn give(units: u64) -> u64 {
        let base = BASE.load(Ordering::Acquire);
        let mut ov = overflow();
        let chunks = ov.chunks.len();
        let taken = ov.held();
        let Some(at) = ov.give(units as usize, || chunk(base, taken)) else {
            tracing::error!(
                units,
                held_mb = ov.held() >> 20,
                "constant heap: stock heap full and overflow allocation failed"
            );
            panic!("constant heap full and overflow could not allocate {units} units");
        };
        count(&ov);
        if ov.chunks.len() != chunks {
            tracing::info!(
                units,
                held_mb = ov.held() >> 20,
                "constant heap: stock 18 MiB heap full, grew overflow"
            );
        }
        at as u64
    }

    extern "win64" fn take_back(at: u64, bytes: u64) {
        let mut ov = overflow();
        if ov.take_back(at as usize, (bytes as usize).div_ceil(UNIT)) {
            count(&ov);
        } else if STRANGERS.fetch_add(1, Ordering::Relaxed) == 0 {
            tracing::error!(
                at = format_args!("{at:#x}"),
                bytes,
                "constant heap: free of unrecognized pointer ignored"
            );
        }
    }

    fn alloc_stub_page(give_code: &[u8], free_code: &[u8]) -> Option<(usize, usize)> {
        const PAGE_SIZE: usize = 4096;
        const FREE_OFFSET: usize = 128;
        if give_code.len() > FREE_OFFSET || FREE_OFFSET + free_code.len() > PAGE_SIZE {
            return None;
        }
        // SAFETY: allocates a private 4 KiB page for the two constant-heap stubs,
        // copies machine code into it, switches to RX, and flushes icache.
        unsafe {
            let page = VirtualAlloc(
                std::ptr::null(),
                PAGE_SIZE,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_READWRITE,
            );
            if page.is_null() {
                return None;
            }
            let ptr = page.cast::<u8>();
            std::ptr::copy_nonoverlapping(give_code.as_ptr(), ptr, give_code.len());
            std::ptr::copy_nonoverlapping(
                free_code.as_ptr(),
                ptr.add(FREE_OFFSET),
                free_code.len(),
            );
            let mut old = 0u32;
            if VirtualProtect(page, PAGE_SIZE, PAGE_EXECUTE_READ, &mut old) == 0 {
                let _ = VirtualFree(page, 0, MEM_RELEASE);
                return None;
            }
            let _ = FlushInstructionCache(GetCurrentProcess(), page, PAGE_SIZE);
            Some((page as usize, page as usize + FREE_OFFSET))
        }
    }

    pub(super) fn install(base: usize, size: usize) {
        for site in [
            &RESERVE,
            &NO_RUN,
            &ALL_USED,
            &GIVEN,
            &FREE,
            &VIRTUAL_ALLOC,
            &ALLOCATE_PAGES,
            &MAP_PAGES,
        ] {
            if !site_matches(base, size, site) {
                tracing::warn!(
                    at = format_args!("+{:#x}", site.at),
                    what = site.what,
                    "constant heap: signature mismatch, leaving stock 18 MiB heap"
                );
                return;
            }
        }
        let give_code = give_stub(give as *const () as usize, base + GIVEN.at);
        let free_code = free_stub(
            base + HEAP,
            take_back as *const () as usize,
            base + FREE.at + FREE.bytes.len(),
        );
        let Some((give_addr, free_addr)) = alloc_stub_page(&give_code, &free_code) else {
            tracing::warn!("constant heap: failed to allocate executable stub page");
            return;
        };
        let reserve = reserve_code(TAIL as u32);
        BASE.store(base, Ordering::Release);
        // SAFETY: all 8 sites verified above; no title thread runs yet.
        // Patch `FREE` before `NO_RUN`/`ALL_USED` so no overflow block can exist
        // before the free path recognizes it.
        unsafe {
            if let Err(e) = cinder_loader::patch(base + RESERVE.at, RESERVE.bytes, &reserve) {
                tracing::warn!(%e, "constant heap: reserve patch failed");
                return;
            }
            if let Err(e) = cinder_loader::replace(base + FREE.at, FREE.bytes, free_addr) {
                tracing::warn!(%e, "constant heap: free hook failed");
                return;
            }
            if let Err(e) = cinder_loader::replace(base + NO_RUN.at, NO_RUN.bytes, give_addr) {
                tracing::warn!(%e, "constant heap: allocator overflow hook failed");
                return;
            }
            if let Err(e) = cinder_loader::patch(base + ALL_USED.at, ALL_USED.bytes, &ALL_USED_PATCH)
            {
                tracing::warn!(%e, "constant heap: all-used redirect patch failed");
                return;
            }
        }
        tracing::info!(
            tail_mb = TAIL >> 20,
            chunk_mb = CHUNK >> 20,
            "constant heap: 256 MiB on-demand overflow installed"
        );
    }

    pub(super) fn at_device_loss() {
        let base = BASE.load(Ordering::Acquire);
        let overflow_used_kb = OVERFLOW_USED.load(Ordering::Relaxed) >> 10;
        let overflow_most_kb = OVERFLOW_MOST.load(Ordering::Relaxed) >> 10;
        let overflow_held_mb = OVERFLOW_HELD.load(Ordering::Relaxed) >> 20;
        if base == 0 {
            return;
        }
        // SAFETY: verified retail image globals; read-only diagnostic snapshot.
        let (made, bitmap, words, units) = unsafe {
            (
                ((base + MADE) as *const u8).read_volatile(),
                ((base + BITMAP) as *const usize).read_volatile(),
                ((base + WORDS) as *const u32).read_volatile(),
                ((base + UNITS) as *const u32).read_volatile(),
            )
        };
        if made == 0 || bitmap == 0 || words == 0 || words > MOST_WORDS {
            tracing::error!(
                overflow_used_kb,
                overflow_most_kb,
                overflow_held_mb,
                "device fault: constant heap not yet initialized"
            );
            return;
        }
        // SAFETY: `bitmap` holds `words` 32-bit atomic words for the lifetime of the title.
        let slice = unsafe { std::slice::from_raw_parts(bitmap as *const AtomicU32, words as usize) };
        let free: u32 = slice
            .iter()
            .map(|w| w.load(Ordering::Relaxed).count_ones())
            .sum();
        tracing::error!(
            free,
            units,
            overflow_used_kb,
            overflow_most_kb,
            overflow_held_mb,
            "device fault: constant heap status"
        );
    }
}

// ============================================================================
// 3. Scene completion queue 128 MiB relocation (PengVIn 973e0a694e)
// ============================================================================
mod scene_pool {
    use super::*;

    const QUEUE: usize = 0x0940_bff0;
    const BEFORE: usize = 0x093f_6820;
    const GAP: usize = 0x1_57d0;
    pub(super) const ENTRY: usize = 0x20;
    const MIB: usize = 1 << 20;

    const _: () = assert!(QUEUE - BEFORE == GAP);
    const _: () = assert!(0x957f170 - QUEUE == 47_500 * ENTRY);

    const ENTRIES: usize = 4 << 20;
    const BYTES: usize = ENTRIES * ENTRY;
    const _: () = assert!(BYTES == 128 * MIB);

    const ALIGN: usize = 0x10_0000;
    const WINDOW: usize = 0x7000_0000;
    const FIELD: usize = 0xc;

    static BASE_SITES: [Site; 29] = [
        Site { at: 0x80d5d1, what: "queue base", bytes: &[0x48, 0x8d, 0x0d, 0x18, 0xea, 0xbf, 0x08] },
        Site { at: 0xd31124, what: "queue base", bytes: &[0x48, 0x8d, 0x0d, 0xc5, 0xae, 0x6d, 0x08] },
        Site { at: 0xd311bf, what: "queue base", bytes: &[0x48, 0x8d, 0x15, 0x2a, 0xae, 0x6d, 0x08] },
        Site { at: 0xd311ce, what: "queue base", bytes: &[0x4c, 0x8d, 0x0d, 0x1b, 0xae, 0x6d, 0x08] },
        Site { at: 0xd31220, what: "queue base", bytes: &[0x48, 0x8d, 0x05, 0xc9, 0xad, 0x6d, 0x08] },
        Site { at: 0xe49d18, what: "queue base", bytes: &[0x48, 0x8d, 0x05, 0xd1, 0x22, 0x5c, 0x08] },
        Site { at: 0x25f54ca, what: "queue base", bytes: &[0x48, 0x8d, 0x15, 0x1f, 0x6b, 0xe1, 0x06] },
        Site { at: 0x25f79e3, what: "queue base", bytes: &[0x4c, 0x8d, 0x3d, 0x06, 0x46, 0xe1, 0x06] },
        Site { at: 0x25fae6f, what: "queue base", bytes: &[0x4c, 0x8d, 0x35, 0x7a, 0x11, 0xe1, 0x06] },
        Site { at: 0x25fc412, what: "queue base", bytes: &[0x4c, 0x8d, 0x3d, 0xd7, 0xfb, 0xe0, 0x06] },
        Site { at: 0x25fd432, what: "queue base", bytes: &[0x48, 0x8d, 0x1d, 0xb7, 0xeb, 0xe0, 0x06] },
        Site { at: 0x25fdc55, what: "queue base", bytes: &[0x48, 0x8d, 0x2d, 0x94, 0xe3, 0xe0, 0x06] },
        Site { at: 0x25fea4c, what: "queue base", bytes: &[0x48, 0x8d, 0x2d, 0x9d, 0xd5, 0xe0, 0x06] },
        Site { at: 0x2600186, what: "queue base", bytes: &[0x4c, 0x8d, 0x35, 0x63, 0xbe, 0xe0, 0x06] },
        Site { at: 0x260098f, what: "queue base", bytes: &[0x4c, 0x8d, 0x2d, 0x5a, 0xb6, 0xe0, 0x06] },
        Site { at: 0x26015f3, what: "queue base", bytes: &[0x4c, 0x8d, 0x2d, 0xf6, 0xa9, 0xe0, 0x06] },
        Site { at: 0x2601863, what: "queue base", bytes: &[0x4c, 0x8d, 0x2d, 0x86, 0xa7, 0xe0, 0x06] },
        Site { at: 0x2601b7e, what: "queue base", bytes: &[0x4c, 0x8d, 0x2d, 0x6b, 0xa4, 0xe0, 0x06] },
        Site { at: 0x260263c, what: "queue base", bytes: &[0x48, 0x8d, 0x1d, 0xad, 0x99, 0xe0, 0x06] },
        Site { at: 0x2602b1d, what: "queue base", bytes: &[0x4c, 0x8d, 0x35, 0xcc, 0x94, 0xe0, 0x06] },
        Site { at: 0x26786e7, what: "queue base", bytes: &[0x48, 0x8d, 0x05, 0x02, 0x39, 0xd9, 0x06] },
        Site { at: 0x32aee16, what: "queue base", bytes: &[0x4c, 0x8d, 0x25, 0xd3, 0xd1, 0x15, 0x06] },
        Site { at: 0x32aee47, what: "queue base", bytes: &[0x4c, 0x8d, 0x25, 0xa2, 0xd1, 0x15, 0x06] },
        Site { at: 0x3d75839, what: "queue base", bytes: &[0x48, 0x8d, 0x0d, 0xb0, 0x67, 0x69, 0x05] },
        Site { at: 0x3d77249, what: "queue base", bytes: &[0x48, 0x8d, 0x0d, 0xa0, 0x4d, 0x69, 0x05] },
        Site { at: 0x544cb67, what: "queue base", bytes: &[0x48, 0x8d, 0x0d, 0x82, 0xf4, 0xfb, 0x03] },
        Site { at: 0x546c69d, what: "queue base", bytes: &[0x48, 0x8d, 0x0d, 0x4c, 0xf9, 0xf9, 0x03] },
        Site { at: 0x547bea4, what: "queue base", bytes: &[0x48, 0x8d, 0x35, 0x45, 0x01, 0xf9, 0x03] },
        Site { at: 0x547beb7, what: "queue base", bytes: &[0x48, 0x8d, 0x15, 0x32, 0x01, 0xf9, 0x03] },
    ];

    static PLUS_FIELD: [Site; 2] = [
        Site { at: 0x220117a, what: "entry+0x18 address", bytes: &[0x48, 0x8d, 0xbc, 0x11, 0xe8, 0x57, 0x01, 0x00] },
        Site { at: 0x266b925, what: "entry+0x18 address", bytes: &[0x4f, 0x8d, 0xac, 0x02, 0xe8, 0x57, 0x01, 0x00] },
    ];

    static PLUS: [Site; 7] = [
        Site { at: 0x10e0d32, what: "entry address", bytes: &[0x4c, 0x8d, 0xac, 0x11, 0xd0, 0x57, 0x01, 0x00] },
        Site { at: 0x10e0d3a, what: "entry address", bytes: &[0x48, 0x8d, 0xac, 0x10, 0xd0, 0x57, 0x01, 0x00] },
        Site { at: 0x25f550e, what: "entry address", bytes: &[0x48, 0x8d, 0x94, 0x08, 0xd0, 0x57, 0x01, 0x00] },
        Site { at: 0x25f5516, what: "entry address", bytes: &[0x49, 0x8d, 0x8c, 0x08, 0xd0, 0x57, 0x01, 0x00] },
        Site { at: 0x3d758fd, what: "entry address", bytes: &[0x48, 0x8d, 0x84, 0x08, 0xd0, 0x57, 0x01, 0x00] },
        Site { at: 0x3d77272, what: "entry address", bytes: &[0x4c, 0x8d, 0x8c, 0x0a, 0xd0, 0x57, 0x01, 0x00] },
        Site { at: 0x547c0bb, what: "entry address", bytes: &[0x48, 0x8d, 0x84, 0x01, 0xd0, 0x57, 0x01, 0x00] },
    ];

    static MINUS: [Site; 2] = [
        Site { at: 0x266b8b0, what: "entry index", bytes: &[0x48, 0x8d, 0x84, 0x08, 0x30, 0xa8, 0xfe, 0xff] },
        Site { at: 0x3d771d7, what: "entry index", bytes: &[0x48, 0x8d, 0x84, 0x08, 0x30, 0xa8, 0xfe, 0xff] },
    ];

    static FIELD_READ: Site = Site {
        at: 0x547bff3,
        what: "first bucket field",
        bytes: &[0x45, 0x8b, 0x94, 0x02, 0xdc, 0x57, 0x01, 0x00],
    };

    static ENTRY0: Site = Site {
        at: 0x547bf6c,
        what: "first entry field",
        bytes: &[0x44, 0x8b, 0x1d, 0x89, 0x00, 0xf9, 0x03],
    };

    static ADD: [Site; 5] = [
        Site { at: 0x2200f2f, what: "entry index", bytes: &[0x48, 0x81, 0xc7, 0x30, 0xa8, 0xfe, 0xff] },
        Site { at: 0x3d758bd, what: "entry index", bytes: &[0x49, 0x81, 0xc0, 0x30, 0xa8, 0xfe, 0xff] },
        Site { at: 0x3d758ea, what: "entry page count", bytes: &[0x41, 0x81, 0xc0, 0x30, 0xa8, 0xfe, 0xff] },
        Site { at: 0x546c604, what: "queue used pages", bytes: &[0x48, 0x81, 0xc1, 0x30, 0xa8, 0xfe, 0xff] },
        Site { at: 0x547bf84, what: "queue length", bytes: &[0x48, 0x81, 0xc1, 0x30, 0xa8, 0xfe, 0xff] },
    ];

    fn sites() -> impl Iterator<Item = &'static Site> {
        BASE_SITES
            .iter()
            .chain(PLUS.iter())
            .chain(PLUS_FIELD.iter())
            .chain(MINUS.iter())
            .chain([&FIELD_READ, &ENTRY0])
            .chain(ADD.iter())
    }

    fn rip(base: usize, site: &Site) -> i64 {
        (base + site.at + site.bytes.len()) as i64
    }

    fn rewritten(site: &Site, field: usize, value: i64) -> Option<Vec<u8>> {
        let value = i32::try_from(value).ok()?;
        let mut code = site.bytes.to_vec();
        code[field..field + 4].copy_from_slice(&value.to_le_bytes());
        Some(code)
    }

    pub(super) fn patches(base: usize, new_base: usize) -> Option<Vec<(&'static Site, Vec<u8>)>> {
        let before = (base + BEFORE) as i64;
        let new_base = new_base as i64;
        let mut out = Vec::with_capacity(47);
        for site in &BASE_SITES {
            out.push((site, rewritten(site, 3, new_base - rip(base, site))?));
        }
        for site in &PLUS {
            out.push((site, rewritten(site, 4, new_base - before)?));
        }
        for site in &PLUS_FIELD {
            out.push((site, rewritten(site, 4, new_base + 0x18 - before)?));
        }
        for site in &MINUS {
            out.push((site, rewritten(site, 4, before - new_base)?));
        }
        out.push((
            &FIELD_READ,
            rewritten(&FIELD_READ, 4, new_base + FIELD as i64 - before)?,
        ));
        out.push((
            &ENTRY0,
            rewritten(&ENTRY0, 3, new_base + FIELD as i64 - rip(base, &ENTRY0))?,
        ));
        for site in &ADD {
            out.push((site, rewritten(site, 3, before - new_base)?));
        }
        Some(out)
    }

    /// Reserves and commits a 1 MiB-aligned 128 MiB buffer within `WINDOW`
    /// (1.75 GiB) above `base + size` so every 32-bit displacement stays in range.
    fn reserve_near(base: usize, size: usize) -> Option<usize> {
        let lowest = base.checked_add(size)?.next_multiple_of(ALIGN);
        let highest = base.checked_add(WINDOW)?.checked_sub(BYTES)?;
        if highest <= lowest {
            return None;
        }
        let mut cursor = lowest;
        while cursor <= highest {
            let mut mbi = MemoryBasicInformation::default();
            // SAFETY: querying our own process address space.
            let queried = unsafe {
                VirtualQuery(
                    cursor as *const c_void,
                    &mut mbi,
                    std::mem::size_of::<MemoryBasicInformation>(),
                )
            };
            if queried == 0 || mbi.region_size == 0 {
                break;
            }
            let region_end = (mbi.base_address as usize).saturating_add(mbi.region_size);
            if mbi.state == MEM_FREE {
                let candidate = cursor.next_multiple_of(ALIGN);
                if candidate <= highest && candidate.checked_add(BYTES).is_some_and(|e| e <= region_end) {
                    // SAFETY: requesting a free aligned range inside our own address space.
                    let ptr = unsafe {
                        VirtualAlloc(
                            candidate as *const c_void,
                            BYTES,
                            MEM_RESERVE | MEM_COMMIT,
                            PAGE_READWRITE,
                        )
                    };
                    if ptr as usize == candidate {
                        return Some(candidate);
                    }
                    if !ptr.is_null() {
                        // SAFETY: release unexpected allocation address.
                        unsafe {
                            let _ = VirtualFree(ptr, 0, MEM_RELEASE);
                        }
                    }
                }
            }
            let next = region_end.max(cursor.saturating_add(ALIGN)).next_multiple_of(ALIGN);
            if next <= cursor {
                break;
            }
            cursor = next;
        }
        None
    }

    pub(super) fn install(base: usize, size: usize) {
        for site in sites() {
            if !site_matches(base, size, site) {
                tracing::warn!(
                    at = format_args!("+{:#x}", site.at),
                    what = site.what,
                    "scene pool: signature mismatch, keeping stock 47,500-entry queue"
                );
                return;
            }
        }
        let Some(new_base) = reserve_near(base, size) else {
            tracing::warn!(
                bytes = format_args!("{BYTES:#x}"),
                "scene pool: no 128 MiB free window near image; keeping stock queue"
            );
            return;
        };
        let Some(patch_list) = patches(base, new_base) else {
            tracing::warn!(
                new_base = format_args!("{new_base:#x}"),
                "scene pool: displacement out of 32-bit reach; keeping stock queue"
            );
            // SAFETY: `new_base` was allocated by `reserve_near` above.
            unsafe {
                let _ = VirtualFree(new_base as *mut c_void, 0, MEM_RELEASE);
            }
            return;
        };
        let mut done = 0usize;
        for (site, code) in &patch_list {
            // SAFETY: all 47 sites verified above; no title thread runs yet.
            if let Err(e) = unsafe { cinder_loader::patch(base + site.at, site.bytes, code) } {
                tracing::warn!(
                    %e,
                    at = format_args!("+{:#x}", site.at),
                    done,
                    "scene pool: failed to retarget reference"
                );
                return;
            }
            done += 1;
        }
        tracing::info!(
            from = format_args!("{:#x}", base + QUEUE),
            to = format_args!("{new_base:#x}"),
            entries = ENTRIES,
            references = done,
            "scene pool: relocated 47,500-entry queue to 128 MiB buffer"
        );
    }
}

// ============================================================================
// 4. type-0x1A record guard (Fail-Closed awaiting verified retail signature)
// ============================================================================
pub(super) mod record_guard {
    use super::*;

    pub(super) const MIN_SIGNATURE_BYTES: usize = 16;
    pub(super) const MAX_SIGNATURE_BYTES: usize = 28;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(super) struct GuardSpec {
        pub(super) build_blake3: &'static str,
        pub(super) pusher_rva: usize,
        pub(super) expected_bytes: &'static [u8],
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(super) enum RefuseReason {
        Disabled,
        UnverifiedSpec,
        BuildMismatch,
        InvalidRva,
        SignatureLengthOutOfRange,
        SignatureMismatch,
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub(super) struct RollbackSnapshot {
        pub(super) rva: usize,
        pub(super) original_bytes: Vec<u8>,
    }

    /// Pending retail `1.0.2.1` binary verification: the repository does not
    /// contain a verified type-0x1A pusher RVA or 16-28 byte signature.
    pub(super) const VERIFIED_RETAIL_SPEC: Option<GuardSpec> = None;

    pub(super) fn asked_enabled(raw: Option<&str>) -> bool {
        raw.is_some_and(|v| {
            let clean = v.trim().trim_matches('"').trim();
            clean == "1"
                || clean.eq_ignore_ascii_case("on")
                || clean.eq_ignore_ascii_case("true")
                || clean.eq_ignore_ascii_case("yes")
        })
    }

    pub(super) fn validate_and_snapshot(
        enabled: bool,
        spec: Option<GuardSpec>,
        image_blake3: &str,
        base: usize,
        image_size: usize,
    ) -> Result<RollbackSnapshot, RefuseReason> {
        if !enabled {
            return Err(RefuseReason::Disabled);
        }
        let spec = spec.ok_or(RefuseReason::UnverifiedSpec)?;
        if !image_blake3.eq_ignore_ascii_case(spec.build_blake3) {
            return Err(RefuseReason::BuildMismatch);
        }
        if spec.pusher_rva == 0 || base == 0 || base.checked_add(image_size).is_none() {
            return Err(RefuseReason::InvalidRva);
        }
        if !(MIN_SIGNATURE_BYTES..=MAX_SIGNATURE_BYTES).contains(&spec.expected_bytes.len()) {
            return Err(RefuseReason::SignatureLengthOutOfRange);
        }
        if !bytes_match(base, image_size, spec.pusher_rva, spec.expected_bytes) {
            return Err(RefuseReason::SignatureMismatch);
        }
        Ok(RollbackSnapshot {
            rva: spec.pusher_rva,
            original_bytes: spec.expected_bytes.to_vec(),
        })
    }

    pub(super) fn install(hash: &str, base: usize, size: usize) {
        let enabled = asked_enabled(std::env::var("CINDER_RECORD_GUARD").ok().as_deref());
        match validate_and_snapshot(enabled, VERIFIED_RETAIL_SPEC, hash, base, size) {
            Err(RefuseReason::Disabled) => {}
            Err(RefuseReason::UnverifiedSpec) => {
                tracing::warn!(
                    "record guard (type-0x1A): requested (CINDER_RECORD_GUARD=1) but inactive — \
                     awaiting verified retail 1.0.2.1 binary RVA and 16-28 byte signature (fail-closed)"
                );
            }
            Err(reason) => {
                tracing::warn!(
                    ?reason,
                    "record guard (type-0x1A): validation refused patch (fail-closed)"
                );
            }
            Ok(_snapshot) => {
                // No detour installed until a verified retail 1.0.2.1 spec lands.
                tracing::info!("record guard (type-0x1A): snapshot verified");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_room_grows_into_region_tail_and_caps_at_40k() {
        const REGION: (usize, usize) = (0x4EBD_0000, 49_283_072);
        const POOL: (usize, usize) = (0x50FD_0000, 20_000 * 48);
        assert_eq!(record_room::bytes(40_000, POOL, REGION), Some(40_000 * 48));
        assert_eq!(record_room::bytes(25_000, POOL, REGION), Some(25_000 * 48));
        // Capped at 40,000 to respect the unchecked per-frame free list at +0x8F71F50.
        assert_eq!(record_room::bytes(80_000, POOL, REGION), Some(40_000 * 48));
        // Never shrinks or exceeds region.
        assert_eq!(record_room::bytes(20_000, POOL, REGION), None);
        assert_eq!(record_room::bytes(10_000, POOL, REGION), None);
        assert_eq!(
            record_room::bytes(40_000, POOL, (REGION.0, POOL.0 - REGION.0 + 30_000 * 48 + 7)),
            Some(30_000 * 48)
        );
        assert_eq!(record_room::asked(None), Some(40_000));
        assert_eq!(record_room::asked(Some("0")), None);
        assert_eq!(record_room::asked(Some("30000")), Some(30_000));
    }

    #[test]
    fn record_room_stub_ends_with_original_instructions_and_ret() {
        let stub = record_room::taken_stub(0x1122_3344_5566_7788, 0xAABB_CCDD_EEFF_0011);
        assert_eq!(&stub[stub.len() - 6..], &[0x89, 0x06, 0x48, 0x89, 0xF8, 0xC3]);
    }

    #[test]
    fn constant_heap_overflow_allocates_and_frees_unit_by_unit() {
        const CHUNK_AT: usize = 0x1000_0000;
        let mut ov = constant_heap::Overflow::default();
        let mut asked = 0usize;
        let mut more = || {
            asked += 1;
            Some((CHUNK_AT * asked, 4 * constant_heap::UNIT))
        };
        let a = ov.give(2, &mut more).unwrap();
        let b = ov.give(2, &mut more).unwrap();
        assert_eq!((a, b), (CHUNK_AT, CHUNK_AT + 2 * constant_heap::UNIT));
        assert_eq!(ov.give(3, &mut more), Some(2 * CHUNK_AT));
        assert_eq!((ov.held(), ov.used), (8 * constant_heap::UNIT, 7 * constant_heap::UNIT));
        assert!(ov.take_back(a + constant_heap::UNIT, 1));
        assert_eq!(ov.used, 6 * constant_heap::UNIT);
        assert!(!ov.take_back(0, 1));
    }

    #[test]
    fn constant_heap_reach_and_tail_math() {
        const CARD: usize = 0x5b0_0000;
        assert!(constant_heap::in_reach(CARD, CARD, 16));
        assert!(!constant_heap::in_reach(CARD, CARD - 16, 16));
        assert!(constant_heap::in_reach(
            CARD,
            CARD + (1usize << 32) - constant_heap::CHUNK,
            constant_heap::CHUNK
        ));
        assert!(!constant_heap::in_reach(
            CARD,
            CARD + (1usize << 32) - constant_heap::CHUNK + 1,
            constant_heap::CHUNK
        ));
        let sizes = [0x1b0_0000, 0x2f0_0000, 0x640_0000];
        assert_eq!(constant_heap::tail_start(CARD, 0xa50_0000, sizes), Some(0x1090_0000));
        assert_eq!(constant_heap::tail_start(0, 0, [0; 3]), None);

        let code = constant_heap::reserve_code(constant_heap::TAIL as u32);
        assert_eq!(code.len(), 59);
        assert_eq!(&code[..8], &[0x4b, 0x8d, 0xb4, 0x08, 0x00, 0x00, 0x00, 0x10]);
        let g = constant_heap::give_stub(0x4444, 0x5555);
        assert_eq!(&g[g.len() - 8..], &0x5555u64.to_le_bytes());
        let f = constant_heap::free_stub(0x1111, 0x2222, 0x3333);
        assert_eq!(f.last(), Some(&0xc3));
    }

    #[test]
    fn scene_pool_patches_all_47_references_within_window() {
        let base = 0x1400_0000;
        let new_base = base + 0x0100_0000;
        let list = scene_pool::patches(base, new_base).expect("in reach");
        assert_eq!(list.len(), 47);
        for (site, code) in list {
            assert_eq!(code.len(), site.bytes.len());
            assert_ne!(code, site.bytes);
        }
        assert!(scene_pool::patches(base, base + 0x9000_0000).is_none());
    }

    #[test]
    fn record_guard_fails_closed_without_verified_retail_signature() {
        const SIG20: [u8; 20] = [0x48u8; 20];
        let mut buf = vec![0x90u8; 128];
        buf[32..52].copy_from_slice(&SIG20);
        let base = buf.as_ptr() as usize;

        assert!(!record_guard::asked_enabled(None));
        assert!(!record_guard::asked_enabled(Some("0")));
        assert!(record_guard::asked_enabled(Some("1")));
        assert_eq!(
            record_guard::validate_and_snapshot(
                false,
                record_guard::VERIFIED_RETAIL_SPEC,
                RETAIL,
                base,
                buf.len()
            ),
            Err(record_guard::RefuseReason::Disabled)
        );
        assert_eq!(
            record_guard::validate_and_snapshot(
                true,
                record_guard::VERIFIED_RETAIL_SPEC,
                RETAIL,
                base,
                buf.len()
            ),
            Err(record_guard::RefuseReason::UnverifiedSpec)
        );

        let spec = record_guard::GuardSpec {
            build_blake3: RETAIL,
            pusher_rva: 32,
            expected_bytes: &SIG20,
        };
        assert_eq!(
            record_guard::validate_and_snapshot(true, Some(spec), "deadbeef", base, buf.len()),
            Err(record_guard::RefuseReason::BuildMismatch)
        );
        assert_eq!(
            record_guard::validate_and_snapshot(
                true,
                Some(record_guard::GuardSpec { pusher_rva: 0, ..spec }),
                RETAIL,
                base,
                buf.len()
            ),
            Err(record_guard::RefuseReason::InvalidRva)
        );
        assert_eq!(
            record_guard::validate_and_snapshot(
                true,
                Some(record_guard::GuardSpec { expected_bytes: &[0x48; 15], ..spec }),
                RETAIL,
                base,
                buf.len()
            ),
            Err(record_guard::RefuseReason::SignatureLengthOutOfRange)
        );
        assert_eq!(
            record_guard::validate_and_snapshot(
                true,
                Some(record_guard::GuardSpec { expected_bytes: &[0x48; 29], ..spec }),
                RETAIL,
                base,
                buf.len()
            ),
            Err(record_guard::RefuseReason::SignatureLengthOutOfRange)
        );
        assert_eq!(
            record_guard::validate_and_snapshot(
                true,
                Some(record_guard::GuardSpec { pusher_rva: 40, ..spec }),
                RETAIL,
                base,
                buf.len()
            ),
            Err(record_guard::RefuseReason::SignatureMismatch)
        );
        for bad_base in [0, usize::MAX - 1] {
            assert_eq!(
                record_guard::validate_and_snapshot(true, Some(spec), RETAIL, bad_base, buf.len()),
                Err(record_guard::RefuseReason::InvalidRva)
            );
        }
        let snap = record_guard::validate_and_snapshot(true, Some(spec), RETAIL, base, buf.len())
            .expect("exact 20-byte match snapshots cleanly");
        assert_eq!(snap.rva, 32);
        assert_eq!(snap.original_bytes, SIG20);
    }
}
