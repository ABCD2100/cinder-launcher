// SPDX-License-Identifier: GPL-3.0-or-later
// Adapted from https://github.com/JaxeMaster/Jaxe/pull/648
// linux/crates/jaxe-game/src/event_pool.rs (GPLv3). Windows loader and local signature checks.
//! Retail 1.0.2.1 rotates a 32-bit mask before sign extension. Claiming bit 31
//! loses slots 32..39, and an empty mask can yield index 64 in either pool.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

const IMAGE_SIZE: usize = 0xB06_D000;
static IMAGE_BASE: AtomicUsize = AtomicUsize::new(0);

#[rustfmt::skip]
const EVENT_ALLOC_BYTES: [u8; 48] = [
    0x48, 0x8B, 0x05, 0x59, 0x1B, 0xA1, 0x04, // mov rax, [rip+0x4a11b59] (+0x9fe5f00)
    0xF3, 0x48, 0x0F, 0xBC, 0xC8,             // tzcnt rcx, rax
    0xBA, 0xFE, 0xFF, 0xFF, 0xFF,             // mov edx, 0xfffffffe
    0xD3, 0xC2,                               // rol edx, cl
    0x48, 0x63, 0xD2,                         // movsxd rdx, edx
    0x48, 0x21, 0xC2,                         // and rdx, rax
    0xF0, 0x48, 0x0F, 0xB1, 0x15, 0x3E, 0x1B, 0xA1, 0x04, // lock cmpxchg [rip+0x4a11b3e], rdx
    0x75, 0xE3,                               // jne -0x1d (tzcnt)
    0x48, 0x8D, 0x05, 0xF5, 0x17, 0xA1, 0x04, // lea rax, [rip+0x4a117f5] (+0x9fe5bc0)
    0x48, 0x8D, 0x04, 0xC8,                   // lea rax, [rax+rcx*8]
    0xC3,                                     // ret
];

#[rustfmt::skip]
const LOCK_ALLOC_BYTES: [u8; 55] = [
    0x48, 0x8B, 0x05, 0x51, 0x01, 0x51, 0x09, // mov rax, [rip+0x9510151] (+0x9fe5f08)
    0xF3, 0x48, 0x0F, 0xBC, 0xC8,             // tzcnt rcx, rax
    0xBA, 0xFE, 0xFF, 0xFF, 0xFF,             // mov edx, 0xfffffffe
    0xD3, 0xC2,                               // rol edx, cl
    0x48, 0x63, 0xD2,                         // movsxd rdx, edx
    0x48, 0x21, 0xC2,                         // and rdx, rax
    0xF0, 0x48, 0x0F, 0xB1, 0x15, 0x36, 0x01, 0x51, 0x09, // lock cmpxchg [rip+0x9510136], rdx
    0x75, 0xE3,                               // jne -0x1d (tzcnt)
    0xC1, 0xE1, 0x05,                         // shl ecx, 5
    0x48, 0x8D, 0x05, 0xE2, 0xFD, 0x50, 0x09, // lea rax, [rip+0x950fde2] (+0x9fe5bc0)
    0x48, 0x8D, 0x84, 0x01, 0x40, 0x01, 0x00, 0x00, // lea rax, [rcx+rax+0x140] (+0x9fe5d00)
    0xC3,                                     // ret
];

struct Pool {
    entry: usize,
    code: &'static [u8],
    mask: usize,
    table: usize,
    stride: usize,
    capacity: u32,
}

const EVENTS: Pool = Pool {
    entry: 0x55D_43A0,
    code: &EVENT_ALLOC_BYTES,
    mask: 0x9FE_5F00,
    table: 0x9FE_5BC0,
    stride: 8,
    capacity: 40,
};

const LOCKS: Pool = Pool {
    entry: 0x0AD_5DB0,
    code: &LOCK_ALLOC_BYTES,
    mask: 0x9FE_5F08,
    table: 0x9FE_5D00,
    stride: 0x20,
    capacity: 16,
};

// Both retail frees shift a 64-bit one by the slot index and use LOCK OR.
// Verify those instructions too before replacing either side of allocation.
const SITES: &[(usize, &[u8])] = &[
    (EVENTS.entry, EVENTS.code),
    (LOCKS.entry, LOCKS.code),
    (
        0x503_0CD0,
        &[
            0x48, 0x8D, 0x05, 0xE9, 0x4E, 0xFB, 0x04, 0x29, 0xC1, 0xB8, 0x01, 0, 0, 0, 0xC1, 0xE9,
            0x03, 0xC4, 0xE2, 0xF1, 0xF7, 0xC0, 0xF0, 0x48, 0x09, 0x05, 0x12, 0x52, 0xFB, 0x04,
            0xC3,
        ],
    ),
    (
        0x044_8320,
        &[
            0x48, 0x8D, 0x05, 0x99, 0xD8, 0xB9, 0x09, 0x29, 0xC1, 0xB8, 0x01, 0, 0, 0, 0x81, 0xC1,
            0xC0, 0xFE, 0xFF, 0xFF, 0xC1, 0xE9, 0x05, 0xC4, 0xE2, 0xF1, 0xF7, 0xC0, 0xF0, 0x48,
            0x09, 0x05, 0xC4, 0xDB, 0xB9, 0x09, 0xC3,
        ],
    ),
];

impl Pool {
    fn try_claim(&self, mask: &AtomicU64) -> Option<usize> {
        let valid = (1u64 << self.capacity) - 1;
        let mut current = mask.load(Ordering::Acquire);
        loop {
            let available = current & valid;
            if available == 0 {
                return None;
            }
            let index = available.trailing_zeros();
            let next = current & !(1u64 << index);
            match mask.compare_exchange_weak(current, next, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => return Some(self.table + index as usize * self.stride),
                Err(observed) => current = observed,
            }
        }
    }

    unsafe fn allocate(&self) -> usize {
        let base = IMAGE_BASE.load(Ordering::Acquire);
        // SAFETY: install publishes the permanent aligned mask before either hook runs.
        // During use retail returns slots with the verified atomic 64-bit OR.
        let mask = unsafe { AtomicU64::from_ptr((base + self.mask) as *mut u64) };
        // Retail callers require a real slot. Only a release can satisfy exhaustion.
        let mut spins = 64;
        loop {
            if let Some(slot) = self.try_claim(mask) {
                return base + slot;
            }
            if spins > 0 {
                spins -= 1;
                std::hint::spin_loop();
            } else {
                std::thread::yield_now();
            }
        }
    }
}

unsafe extern "win64" fn alloc_event() -> usize {
    // SAFETY: installed only after checking the image and publishing its base.
    unsafe { EVENTS.allocate() }
}

unsafe extern "win64" fn alloc_lock() -> usize {
    // SAFETY: same lifetime and calling convention as alloc_event.
    unsafe { LOCKS.allocate() }
}

/// # Safety
/// The caller has verified the retail hash. The mapped image stays live for
/// the process lifetime. Install before any title code runs.
pub(super) unsafe fn install(base: usize, size: usize) -> anyhow::Result<()> {
    if base == 0
        || !base.is_multiple_of(8)
        || size != IMAGE_SIZE
        || base.checked_add(size).is_none()
    {
        tracing::warn!("event pool: unexpected retail image layout");
        return Ok(());
    }
    for pool in [EVENTS, LOCKS] {
        if pool.mask + size_of::<u64>() > size
            || pool.table + pool.stride * pool.capacity as usize > size
        {
            tracing::warn!("event pool: pool storage outside image");
            return Ok(());
        }
    }
    for &(rva, expected) in SITES {
        // SAFETY: fixed, bounded code ranges in the caller's idle mapped image.
        if rva + expected.len() > size
            || unsafe { std::slice::from_raw_parts((base + rva) as *const u8, expected.len()) }
                != expected
        {
            tracing::warn!(
                rva,
                "event pool: retail signature mismatch, skipping both pools"
            );
            return Ok(());
        }
    }
    if IMAGE_BASE
        .compare_exchange(0, base, Ordering::Release, Ordering::Relaxed)
        .is_err()
    {
        tracing::warn!("event pool: image base already bound");
        return Ok(());
    }
    for (pool, hook) in [
        (EVENTS, alloc_event as *const ()),
        (LOCKS, alloc_lock as *const ()),
    ] {
        // SAFETY: full leaf bodies verified above. Windows replace takes at most
        // 19 bytes, so displace just the first complete RIP-relative MOV.
        match unsafe { cinder_loader::replace(base + pool.entry, &pool.code[..7], hook as usize) } {
            Ok(()) => tracing::info!(
                rva = pool.entry,
                capacity = pool.capacity,
                "event pool: allocator replaced"
            ),
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "needs CINDER_RETAIL_IMAGE"]
    fn every_site_checks_out_on_the_title() {
        let (file, info) = super::super::retail_image();
        assert_eq!(info.size_of_image as usize, IMAGE_SIZE);
        for &(rva, expected) in SITES {
            let at = info.rva_to_file_offset(rva as u32).unwrap() as usize;
            assert_eq!(&file[at..at + expected.len()], expected, "{rva:#x}");
        }
    }

    #[test]
    fn retail_operands_match_both_pool_layouts() {
        for (pool, table_end, bias, release) in
            [(EVENTS, 43, 0, SITES[2]), (LOCKS, 46, 0x140, SITES[3])]
        {
            let target = |(rva, code): (usize, &[u8]), end: usize| {
                let disp = i32::from_le_bytes(code[end - 4..end].try_into().unwrap());
                (rva + end).wrapping_add_signed(disp as isize)
            };
            let entry = (pool.entry, pool.code);
            assert_eq!(target(entry, 7), pool.mask);
            assert_eq!(target(entry, 34), pool.mask);
            assert_eq!(target(entry, table_end) + bias, pool.table);
            assert_eq!(target(release, 7) + bias, pool.table);
            assert_eq!(target(release, release.1.len() - 1), pool.mask);
            assert_eq!(pool.mask % 8, 0);
        }
        assert_eq!(EVENTS.table + 40 * EVENTS.stride, LOCKS.table);
        assert_eq!(LOCKS.table + 16 * LOCKS.stride, EVENTS.mask);
    }

    #[test]
    fn drains_high_slots_preserves_stray_bits_and_reuses_released_slot() {
        for pool in [EVENTS, LOCKS] {
            let stray = 1u64 << pool.capacity;
            let mask = AtomicU64::new(stray | (stray - 1));
            for i in 0..pool.capacity as usize {
                assert_eq!(pool.try_claim(&mask), Some(pool.table + i * pool.stride));
            }
            assert_eq!(pool.try_claim(&mask), None);
            assert_eq!(mask.load(Ordering::Acquire), stray);
            mask.store(0, Ordering::Release);
            assert_eq!(pool.try_claim(&mask), None);
            mask.fetch_or(stray >> 1, Ordering::Release);
            assert_eq!(
                pool.try_claim(&mask),
                Some(pool.table + (pool.capacity as usize - 1) * pool.stride)
            );
            assert_eq!(mask.load(Ordering::Acquire), 0);
        }
    }

    #[test]
    fn concurrent_claims_return_each_event_once() {
        let mask = AtomicU64::new((1u64 << EVENTS.capacity) - 1);
        let start = std::sync::Barrier::new(8);
        let mut slots = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        start.wait();
                        std::array::from_fn::<_, 5, _>(|_| EVENTS.try_claim(&mask).unwrap())
                    })
                })
                .collect();
            workers
                .into_iter()
                .flat_map(|w| w.join().unwrap())
                .collect::<Vec<_>>()
        });
        slots.sort_unstable();
        for (i, slot) in slots.into_iter().enumerate() {
            assert_eq!(slot, EVENTS.table + i * EVENTS.stride);
        }
        assert_eq!(mask.load(Ordering::Acquire), 0);
    }
}
