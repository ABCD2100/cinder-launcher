// SPDX-License-Identifier: GPL-3.0-or-later
// Adapted from PengVIn contributors, bd66bedcb0c35edd55cee7e90a3a0a9e207dce47
// (identical in unstable 1fce0e4197be672b726489cf843772180e146ce9),
// crates/pengvin-loader/src/fence_polls.rs and crates/pengvin-gpu/src/d3d12x/fence.rs.
//! Replaces the `Sleep(0)` spin-yield inside the title's GPU fence polling
//! routine (`+0x4FB0AD0`, yield call at `+0x4FB0C22`) with an address-based
//! blocking wait (`WaitOnAddress` woken by `cinder_gpu::fence::set`), falling
//! back safely to the title's original `Sleep(0)` when a fence or comparator
//! is unrecognized (`CINDER_FENCE_POLLS`, on by default).
//!
//! Interaction with `crate::hooks::fence_wait` (`CINDER_OPT_FENCE_WAIT`):
//! Both target the same retail routine `+0x4FB0AD0`:
//! - `fence_polls::install` verifies the full body BLAKE3 of `+0x4FB0AD0..+0x161`
//!   and redirects the inner `Sleep(0)` call at `+0x4FB0C22`.
//! - `hooks::fence_wait` detours the 16-byte entry prologue at `+0x4FB0AD0`.
//!
//! Call `fence_polls::install` BEFORE `hooks::fence_wait` so both verify and
//! install cleanly (then `fence_polls` protects both fallback paths and runs
//! with `CINDER_OPT_FENCE_WAIT=0`). If `hooks::fence_wait` has already
//! detoured `+0x4FB0AD0`, `fence_polls::install` detects the `E9` jump at entry
//! and exits cleanly without warning.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

const RETAIL_BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

const POLL: usize = 0x4FB_0AD0;
const POLL_LEN: usize = 0x161;
const POLL_BLAKE3: &str = "c485c725dad27f105203124e85fa25ec9a3ab85031718859db1fa8090179ad72";
const CONSOLE_STAND_INS: [(usize, [u8; 3], [u8; 3]); 2] = [
    (0x4FB_0BD7, [0x0F, 0x01, 0xFA], [0x0F, 0x1F, 0x00]),
    (0x4FB_0C00, [0x0F, 0x01, 0xFB], [0xF3, 0x90, 0x90]),
];

const REACHED_RVA: usize = 0x10_A330;
const REACHED_BYTES: [u8; 12] = [
    0x48, 0x29, 0xD1, 0x48, 0x0F, 0xBA, 0xE1, 0x37, 0x0F, 0x93, 0xC0, 0xC3,
];

const SLEEP_0_RVA: usize = 0x4FB_0E90;
const SLEEP_0_BYTES: [u8; 9] = [0x31, 0xC9, 0x48, 0xFF, 0x25, 0xFF, 0x2C, 0x7E, 0x01];

const YIELD_RVA: usize = 0x4FB_0C22;
const YIELD_BYTES: [u8; 5] = [0xE8, 0x69, 0x02, 0x00, 0x00];

/// Matches PengVIn's `TITLE_LOOKS_EVERY_NS = 1_000_000` (1 ms): real Cinder
/// fences wake immediately via `WakeByAddressAll` in `cinder_gpu::fence::set`,
/// while any unrecognized address falls back to `Sleep(0)` after at most 1 ms.
const POLL_WAIT_TIMEOUT_MS: u32 = 1;

static REACHED_ADDR: AtomicUsize = AtomicUsize::new(0);
static SLEEP_0_ADDR: AtomicUsize = AtomicUsize::new(0);

static SIGNALED_HITS: AtomicU64 = AtomicU64::new(0);
static FALLBACK_HITS: AtomicU64 = AtomicU64::new(0);

fn enabled_from(asked: Option<bool>) -> bool {
    asked != Some(false)
}

fn enabled() -> bool {
    enabled_from(cinder_core::switch::asked("CINDER_FENCE_POLLS"))
}

/// The title's signed-56-bit wraparound comparison (`+0x10A330`):
/// `sub rcx, rdx; bt rcx, 55; setae al; ret`.
#[inline]
fn fence_reached(observed: u64, expected: u64) -> bool {
    observed.wrapping_sub(expected) & (1u64 << 55) == 0
}

fn normalize_console_stand_ins(found: &mut [u8]) {
    for (at, console, stand_in) in CONSOLE_STAND_INS {
        let offset = at - POLL;
        if let Some(spot) = found.get_mut(offset..offset + stand_in.len())
            && spot == stand_in
        {
            spot.copy_from_slice(&console);
        }
    }
}

/// # Safety
/// `base..base + size` is the mapped title image.
unsafe fn recognized(base: usize, size: usize) -> bool {
    if POLL + POLL_LEN > size {
        return false;
    }
    // SAFETY: checked within `size`.
    let mut found =
        unsafe { std::slice::from_raw_parts((base + POLL) as *const u8, POLL_LEN) }.to_vec();
    normalize_console_stand_ins(&mut found);
    blake3::hash(&found).to_hex().as_str() == POLL_BLAKE3
}

/// # Safety
/// `base..base + size` is the mapped title image.
unsafe fn matches_site(base: usize, size: usize, rva: usize, expected: &[u8]) -> bool {
    if rva + expected.len() > size {
        return false;
    }
    // SAFETY: checked within `size`.
    unsafe { std::slice::from_raw_parts((base + rva) as *const u8, expected.len()) == expected }
}

/// Waits for the 64-bit fence value at `addr` to advance toward `target`.
/// Returns `true` to skip the title's `Sleep(0)`, or `false` to fall back to
/// `Sleep(0)`.
fn wait_polled(addr: u64, target: u64) -> bool {
    if addr == 0 || addr & 7 != 0 {
        return false;
    }
    // SAFETY: inside `+0x4FB0AD0`, `rdi` holds the aligned 64-bit GPU virtual
    // address returned by `ID3D12Fence::GetGPUVirtualAddress` for a live fence.
    let value = unsafe { &*(addr as *const AtomicU64) };
    let observed = value.load(Ordering::Acquire);
    if observed == u64::MAX {
        return false;
    }
    if fence_reached(observed, target) {
        return true;
    }
    if !cinder_hle::has_address_wait() {
        return false;
    }
    // SAFETY: `addr` is an aligned live fence qword and `observed` is a local u64.
    let woken = unsafe {
        cinder_hle::wait_on_address(
            addr as *const c_void,
            (&raw const observed).cast(),
            8,
            POLL_WAIT_TIMEOUT_MS,
        )
    };
    let after = value.load(Ordering::Acquire);
    if after == u64::MAX {
        return false;
    }
    woken || fence_reached(after, target)
}

/// Called from `cinder_fence_poll_yield` in place of `call SLEEP_0` at
/// `+0x4FB0C22`. Returns `0` if the wait handled the yield (skip `Sleep(0)`),
/// or `SLEEP_0_ADDR` to tail-jump into the title's `Sleep(0)`.
#[cfg(target_arch = "x86_64")]
extern "win64" fn poll_yield_dispatch(
    addr: u64,
    target: u64,
    context: usize,
    compare: usize,
) -> usize {
    if context == 0 && compare == REACHED_ADDR.load(Ordering::Relaxed) && wait_polled(addr, target)
    {
        SIGNALED_HITS.fetch_add(1, Ordering::Relaxed);
        return 0;
    }
    FALLBACK_HITS.fetch_add(1, Ordering::Relaxed);
    SLEEP_0_ADDR.load(Ordering::Relaxed)
}

#[cfg(target_arch = "x86_64")]
unsafe extern "C" {
    fn cinder_fence_poll_yield();
}

// At `+0x4FB0C22`, the title calls `SLEEP_0` (`+0x4FB0E90`, which takes no
// arguments and clobbers volatile registers). The live loop holds:
//   rdi = fence value address, rsi = target value,
//   r14 = desc.context,        r12 = desc.compare.
// All four are callee-saved in Win64 ABI. We forward them to Rust and either
// return directly (skipping `Sleep(0)`) or tail-jump to `SLEEP_0`.
#[cfg(target_arch = "x86_64")]
std::arch::global_asm!(
    "
    .globl cinder_fence_poll_yield
cinder_fence_poll_yield:
    sub rsp, 0x28
    mov rcx, rdi
    mov rdx, rsi
    mov r8, r14
    mov r9, r12
    call {dispatch}
    add rsp, 0x28
    test rax, rax
    jz 1f
    jmp rax
1:
    ret
    ",
    dispatch = sym poll_yield_dispatch,
);

/// Installs the fence-poll yield replacement in the mapped retail image at
/// `base` (of `image_size` bytes). Call before any title thread starts, and
/// ideally before `crate::hooks::fence_wait`.
pub fn install(blake3_hex: &str, base: usize, image_size: usize) {
    if !enabled() {
        tracing::info!("fence polls: disabled (CINDER_FENCE_POLLS=0)");
        return;
    }
    if !blake3_hex.eq_ignore_ascii_case(RETAIL_BUILD) {
        tracing::debug!("fence polls: unsupported build, leaving title poll untouched");
        return;
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        let _ = (base, image_size);
        return;
    }
    #[cfg(target_arch = "x86_64")]
    {
        if POLL + POLL_LEN > image_size {
            tracing::warn!("fence polls: mapped image too small, leaving title poll untouched");
            return;
        }
        // If `hooks::fence_wait` already detoured `+0x4FB0AD0`, its entry starts
        // with `E9` and the full-body BLAKE3 will differ. Note that cleanly.
        // SAFETY: `POLL + 1 <= image_size`.
        if unsafe { *((base + POLL) as *const u8) } == 0xE9 {
            tracing::info!(
                "fence polls: +0x4fb0ad0 is already detoured (hooks::fence_wait active); skipping inner Sleep(0) patch"
            );
            return;
        }
        // SAFETY: `base..base + image_size` is the mapped retail image.
        let ok = unsafe {
            recognized(base, image_size)
                && matches_site(base, image_size, REACHED_RVA, &REACHED_BYTES)
                && matches_site(base, image_size, SLEEP_0_RVA, &SLEEP_0_BYTES)
                && matches_site(base, image_size, YIELD_RVA, &YIELD_BYTES)
        };
        if !ok {
            tracing::warn!(
                "fence polls: signature mismatch around +0x4fb0ad0, leaving title poll spinning"
            );
            return;
        }
        REACHED_ADDR.store(base + REACHED_RVA, Ordering::Relaxed);
        SLEEP_0_ADDR.store(base + SLEEP_0_RVA, Ordering::Relaxed);
        // SAFETY: verified retail image and call-site bytes above; no title
        // thread is running yet.
        match unsafe {
            cinder_loader::call_site(
                base + YIELD_RVA,
                &YIELD_BYTES,
                cinder_fence_poll_yield as *const () as usize,
            )
        } {
            Ok(()) => tracing::info!(
                "fence polls: replaced +0x4fb0c22 Sleep(0) with address wait (CINDER_FENCE_POLLS)"
            ),
            Err(error) => tracing::warn!(
                %error,
                "fence polls: could not redirect +0x4fb0c22 Sleep(0), leaving title poll spinning"
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::Duration;

    #[test]
    fn switch_defaults_on_and_respects_off() {
        assert!(enabled_from(None));
        assert!(enabled_from(Some(true)));
        assert!(!enabled_from(Some(false)));
    }

    #[test]
    fn yield_call_site_targets_sleep_0() {
        assert_eq!(YIELD_BYTES[0], 0xE8);
        let disp = i32::from_le_bytes(YIELD_BYTES[1..5].try_into().unwrap());
        let target = (YIELD_RVA + 5).wrapping_add_signed(disp as isize);
        assert_eq!(target, SLEEP_0_RVA);
    }

    #[test]
    fn fence_reached_matches_title_bit55_predicate() {
        assert!(fence_reached(0, 0));
        assert!(fence_reached(10, 5));
        assert!(!fence_reached(4, 5));
        assert!(fence_reached((1u64 << 55) - 1, 0));
        assert!(!fence_reached(1u64 << 55, 0));
        // Wraparound just past u64::MAX.
        assert!(fence_reached(2, u64::MAX - 1));
        assert!(!fence_reached(u64::MAX - 1, 2));
    }

    #[test]
    fn console_stand_ins_normalize_back_to_original_opcodes() {
        let mut buf = vec![0x90u8; POLL_LEN];
        for (at, _, stand_in) in CONSOLE_STAND_INS {
            buf[at - POLL..at - POLL + 3].copy_from_slice(&stand_in);
        }
        normalize_console_stand_ins(&mut buf);
        for (at, console, _) in CONSOLE_STAND_INS {
            assert_eq!(&buf[at - POLL..at - POLL + 3], &console);
        }
    }

    #[test]
    fn wait_polled_rejects_bad_addresses_and_handles_ready_and_blocking_fences() {
        // Null and unaligned pointers fall back safely.
        assert!(!wait_polled(0, 1));
        assert!(!wait_polled(3, 1));

        // Sentinel u64::MAX falls back safely.
        let sentinel = AtomicU64::new(u64::MAX);
        assert!(!wait_polled((&raw const sentinel) as u64, 1));

        // Already-reached value returns immediately.
        let ready = AtomicU64::new(10);
        assert!(wait_polled((&raw const ready) as u64, 10));
        assert!(wait_polled((&raw const ready) as u64, 7));

        // Unreached value updated by another thread succeeds (within timeout or via wake).
        let live = Arc::new(AtomicU64::new(1));
        let signaler_val = Arc::clone(&live);
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(5));
            signaler_val.store(5, Ordering::Release);
        });
        let mut reached = false;
        for _ in 0..200 {
            if wait_polled((&raw const *live) as u64, 5) && live.load(Ordering::Acquire) >= 5 {
                reached = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        t.join().unwrap();
        assert!(reached);
    }
}
