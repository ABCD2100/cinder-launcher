// SPDX-License-Identifier: GPL-3.0-or-later
// Adapted from PengVIn contributors, bd66bedcb0c35edd55cee7e90a3a0a9e207dce47
// (identical in unstable 1fce0e4197be672b726489cf843772180e146ce9),
// crates/pengvin-loader/src/recording_threads/lighting.rs.
//! Hoists `LIGHTING` render jobs (`*(job + 8) == 1`) to the front of the
//! recording threads' 128-entry job ring (`+0x9C3BA30`) at the push unlock
//! call site (`+0x43C3CC8`), while at least `MIN_SPARE` (16) spare slots
//! remain and no batch-ending null sentinel separates the job from the front
//! (`CINDER_LIGHTING_FRONT`, on by default).
//!
//! Address & coexistence check vs `crate::phase_order` (`CINDER_SUBRENDER_ORDER`):
//! - `lighting.rs` hooks ONLY `+0x43C3CC8` (`call 0x4E9B630`, bytes
//!   `E8 63 79 AD 00`).
//! - `phase_order.rs` hooks `+0x43C3B41`, `+0x43C3B96`, `+0x43C3C08`,
//!   `+0x43C407A`, `+0x43C42AC`, and `+0x43C430F`.
//! - Zero hook-address overlap. Both operate under the same ring lock
//!   (`+0x9C3BE30`), and `lighting.rs` refuses to move across any `0` sentinel,
//!   preserving `phase_order.rs`'s batch boundaries and `carried` invariants.
//! - Independently toggleable via `CINDER_LIGHTING_FRONT=0` for A/B testing
//!   alongside `CINDER_SUBRENDER_ORDER`.

use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};

const RETAIL_BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

const PUSH_UNLOCK: usize = 0x43C_3CC8;
const UNLOCK: usize = 0x4E9_B630;
/// `call +0x4E9B630` from `+0x43C3CC8`: rel32 = 0x4E9B630 - (0x43C3CC8 + 5) = 0x00AD7963.
const PUSH_UNLOCK_BYTES: [u8; 5] = [0xE8, 0x63, 0x79, 0xAD, 0x00];

const RING: usize = 0x9C3_BA30;
const LOCK: usize = 0x9C3_BE30;
const PUSHED: usize = 0x9C3_BE48;
const TAKEN: usize = 0x9C3_BE4C;
const QUEUED: usize = 0x9C3_BE50;
const JOBS: usize = 0x9C3_BE60;
const SPARE: usize = 0x9C3_D7EC;

const SLOT_BYTES: usize = 48;
const CAPACITY: usize = 128;
const LIGHTING: u32 = 1;
const MIN_SPARE: i32 = 16;

static BASE: AtomicUsize = AtomicUsize::new(0);

fn enabled_from(asked: Option<bool>) -> bool {
    asked != Some(false)
}

fn enabled() -> bool {
    enabled_from(cinder_core::switch::asked("CINDER_LIGHTING_FRONT"))
}

/// Core ring-hoist step, separated from raw title pointers for unit testing.
/// Returns `true` when the newly pushed `LIGHTING` job at `ring[tail]` was
/// moved to `ring[(taken + 1) % CAPACITY]`.
fn prioritize_ring(
    ring: &mut [usize; CAPACITY],
    taken: usize,
    tail: usize,
    count: usize,
    jobs_base: usize,
    spare: i32,
    job_kind: impl FnOnce(usize) -> u32,
) -> bool {
    if !(2..=CAPACITY).contains(&count) || taken >= CAPACITY || tail != (taken + count) % CAPACITY {
        return false;
    }
    let job = ring[tail];
    let index = job.wrapping_sub(jobs_base);
    if index >= CAPACITY * SLOT_BYTES
        || !index.is_multiple_of(SLOT_BYTES)
        || job_kind(job) != LIGHTING
    {
        return false;
    }
    if spare < MIN_SPARE {
        return false;
    }
    let at = |i: usize| (taken + i) % CAPACITY;
    if (1..count).any(|i| ring[at(i)] == 0) {
        return false;
    }
    for i in (2..=count).rev() {
        ring[at(i)] = ring[at(i - 1)];
    }
    ring[at(1)] = job;
    true
}

/// # Safety
/// The ring's lock (`base + LOCK`) is held by the calling thread, and `base`
/// is the mapped retail image.
unsafe fn prioritize(base: usize) {
    // SAFETY: under the ring lock, reading the title's ring cursors and slots
    // inside the mapped retail `.data` section.
    unsafe {
        let read = |offset: usize| ((base + offset) as *const u32).read_volatile() as usize;
        let count = read(QUEUED);
        let tail = read(PUSHED);
        let taken = read(TAKEN);
        let ring = &mut *((base + RING) as *mut [usize; CAPACITY]);
        let spare = (&*((base + SPARE) as *const AtomicI32)).load(Ordering::Relaxed);
        let moved = prioritize_ring(ring, taken, tail, count, base + JOBS, spare, |job| {
            ((job + 8) as *const u32).read()
        });
        static DIAG: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| cinder_core::switch::asked("CINDER_LIGHTING_DIAG")==Some(true));
        if moved && *DIAG { tracing::info!(count,spare,"lighting CPU job prioritized"); }
    }
}

extern "win64" fn release(lock: usize) {
    let base = BASE.load(Ordering::Acquire);
    if base != 0 && lock == base + LOCK {
        // SAFETY: `PUSH_UNLOCK` is invoked right before unlocking `base + LOCK`,
        // so the calling thread holds the ring lock.
        unsafe { prioritize(base) };
    }
    // SAFETY: `UNLOCK` is the verified title ring-unlock function.
    let unlock: extern "win64" fn(usize) = unsafe { std::mem::transmute(base + UNLOCK) };
    unlock(lock);
}

/// Installs the lighting-first ring hoist hook at `+0x43C3CC8` in the mapped
/// retail image at `base` (of `image_size` bytes). Call before any title thread
/// starts.
pub fn install(blake3_hex: &str, base: usize, image_size: usize) {
    if !enabled() {
        tracing::info!("lighting first: disabled (CINDER_LIGHTING_FRONT=0)");
        return;
    }
    if !blake3_hex.eq_ignore_ascii_case(RETAIL_BUILD) || image_size < SPARE + 4 {
        tracing::debug!("lighting first: unsupported build or image size, skipped");
        return;
    }
    BASE.store(base, Ordering::Release);
    // SAFETY: verified retail build mapped at `base`; `cinder_loader::call_site`
    // compares the 5-byte `call 0x4E9B630` before patching, and no title thread
    // is running yet.
    match unsafe {
        cinder_loader::call_site(
            base + PUSH_UNLOCK,
            &PUSH_UNLOCK_BYTES,
            release as *const () as usize,
        )
    } {
        Ok(()) => tracing::info!(
            "lighting first: prioritizing LIGHTING jobs at +0x43c3cc8 (CINDER_LIGHTING_FRONT)"
        ),
        Err(error) => tracing::warn!(
            %error,
            "lighting first: could not redirect +0x43c3cc8, keeping title ring order"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switch_defaults_on_and_respects_off() {
        assert!(enabled_from(None));
        assert!(enabled_from(Some(true)));
        assert!(!enabled_from(Some(false)));
    }

    #[test]
    fn push_unlock_bytes_call_unlock() {
        assert_eq!(PUSH_UNLOCK_BYTES[0], 0xE8);
        let disp = i32::from_le_bytes(PUSH_UNLOCK_BYTES[1..5].try_into().unwrap());
        let target = (PUSH_UNLOCK + 5).wrapping_add_signed(disp as isize);
        assert_eq!(target, UNLOCK);
    }

    #[test]
    fn moves_lighting_job_to_front_preserving_order_across_wraparound() {
        let jobs_base = 0x1_49C3_BE60usize;
        let job = |slot: usize| jobs_base + slot * SLOT_BYTES;
        let taken = 126usize;
        let count = 4usize;
        let tail = (taken + count) % CAPACITY; // 2

        let mut ring = [0usize; CAPACITY];
        ring[(taken + 1) % CAPACITY] = job(0);
        ring[(taken + 2) % CAPACITY] = job(1);
        ring[(taken + 3) % CAPACITY] = job(2);
        ring[tail] = job(3);

        let moved = prioritize_ring(&mut ring, taken, tail, count, jobs_base, MIN_SPARE, |j| {
            if j == job(3) { LIGHTING } else { 2 }
        });
        assert!(moved);
        assert_eq!(ring[(taken + 1) % CAPACITY], job(3));
        assert_eq!(ring[(taken + 2) % CAPACITY], job(0));
        assert_eq!(ring[(taken + 3) % CAPACITY], job(1));
        assert_eq!(ring[tail], job(2));
    }

    #[test]
    fn refuses_non_lighting_low_spare_null_sentinel_or_invalid_slot() {
        let jobs_base = 0x1_49C3_BE60usize;
        let job = |slot: usize| jobs_base + slot * SLOT_BYTES;
        let taken = 10usize;
        let count = 3usize;
        let tail = taken + count;

        let mut ring = [0usize; CAPACITY];
        ring[11] = job(0);
        ring[12] = job(1);
        ring[13] = job(2);

        // Non-lighting job: untouched.
        assert!(!prioritize_ring(&mut ring, taken, tail, count, jobs_base, 32, |_| 5));
        assert_eq!(ring[11..=13], [job(0), job(1), job(2)]);

        // Low spare count: untouched.
        assert!(!prioritize_ring(&mut ring, taken, tail, count, jobs_base, MIN_SPARE - 1, |_| LIGHTING));
        assert_eq!(ring[11..=13], [job(0), job(1), job(2)]);

        // Null batch boundary between front and tail: untouched.
        ring[12] = 0;
        assert!(!prioritize_ring(&mut ring, taken, tail, count, jobs_base, 32, |_| LIGHTING));
        assert_eq!(ring[11..=13], [job(0), 0, job(2)]);

        // Job pointer outside pool or misaligned: untouched.
        ring[12] = job(1);
        ring[13] = job(2) + 8;
        assert!(!prioritize_ring(&mut ring, taken, tail, count, jobs_base, 32, |_| LIGHTING));
        ring[13] = jobs_base + CAPACITY * SLOT_BYTES;
        assert!(!prioritize_ring(&mut ring, taken, tail, count, jobs_base, 32, |_| LIGHTING));
    }
}
