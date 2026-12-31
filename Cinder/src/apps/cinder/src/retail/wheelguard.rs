//! Adapted from tequila #514 (2f0cf0c9bc).
//! A guard for the supported build against what a wheel stands on being let go while the wheels are seen to.
//!
//! The task of a vehicle's physics asks for each wheel how fast the ground under it moves (`+0x2c6290`). It keeps what
//! the wheel stands on as a number (`+0x118` of the wheel) and looks it up in the title's table each time it needs it:
//! at `+0x2c7604` and `+0x2c76fa` it tests the entry for null, at `+0x2c7759` too, but at `+0x2c7b38` it passes the
//! entry on as it is. When another thread empties the entry in between, `+0x26e850` reads `+0x38` of null:
//! `0xc0000005 (read 0x38)` at `+0x26ea7a` (seen twice, once in v0.8.2 and once in v1.0.0, with the same calls on the
//! stack).
//!
//! With an empty entry, this goes on where the function goes for a wheel whose ground does not move (`+0x2c7812`): the
//! speed was set to zero at `+0x2c76e2`. It does not help where the entry is emptied later still, inside `+0x26e850`.
//! Off with `CINDER_WHEEL_GUARD=0`. RVAs are from the preferred base `0x140000000`; the image's BLAKE3 hash is checked,
//! and the bytes of the site before anything is written.

/// `mov rdx, [rax+rcx]; mov ecx, [rsp+0x30]`: the entry, and an argument of the call that follows.
const READ: usize = 0x002c_7b38;
const READ_OLD: [u8; 8] = [0x48, 0x8b, 0x14, 0x08, 0x8b, 0x4c, 0x24, 0x30];
/// The next step for a wheel whose ground does not move.
const STILL: usize = 0x002c_7812;

// A jump on both paths avoids rewriting a return address on CET systems.
use std::sync::atomic::{AtomicUsize, Ordering};
static NEXT: AtomicUsize = AtomicUsize::new(0);
static STATIC_GROUND: AtomicUsize = AtomicUsize::new(0);
const LANDING: [u8; 8] = [0x4d, 0x8d, 0x8c, 0x3e, 0x10, 0x1c, 0, 0];

#[unsafe(naked)]
unsafe extern "system" fn guard() {
    core::arch::naked_asm!(
        "mov rdx, [rax + rcx]",
        "mov ecx, [rsp + 0x30]",
        "test rdx, rdx",
        "jz 2f",
        "jmp qword ptr [rip + {next}]",
        "2: jmp qword ptr [rip + {still}]",
        next = sym NEXT, still = sym STATIC_GROUND,
    )
}

/// # Safety
/// The idle, verified retail image is mapped at `base` for process lifetime.
pub(super) unsafe fn install(base: usize) -> anyhow::Result<()> {
    // SAFETY: the landing lies inside the verified retail mapping.
    if unsafe { std::slice::from_raw_parts((base + STILL) as *const u8, LANDING.len()) } != LANDING
    {
        tracing::warn!("wheel guard: unexpected stationary ground path");
        return Ok(());
    }
    NEXT.store(base + READ + READ_OLD.len(), Ordering::Relaxed);
    STATIC_GROUND.store(base + STILL, Ordering::Relaxed);
    // SAFETY: two whole instructions, no interior entry. Both paths leave
    // the stack alone, just as the original stationary-ground branch does.
    unsafe { cinder_loader::replace_block(base + READ, &READ_OLD, guard as *const () as usize)? };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "needs CINDER_RETAIL_IMAGE"]
    fn wheelguard_matches_retail_lookup_and_stationary_ground() {
        super::super::check_retail_sites(&[
            (READ, &READ_OLD),
            (STILL, &LANDING),
            (0x2c_7aff, &[0x0f, 0x82, 0x0d, 0xfd, 0xff, 0xff]),
            (0x26_ea7a, &[0x4d, 0x8b, 0x7e, 0x38]),
        ]);
    }

    #[test]
    fn wheelguard_runs_both_paths_and_preserves_arguments() {
        #[unsafe(naked)]
        unsafe extern "system" fn run(entry: *const u64) -> u64 {
            core::arch::naked_asm!(
                "sub rsp, 0x38", "mov dword ptr [rsp + 0x30], 0x1234",
                "mov rax, rcx", "xor ecx, ecx", "jmp {guard}", guard = sym guard,
            )
        }
        #[unsafe(naked)]
        unsafe extern "system" fn moving() {
            core::arch::naked_asm!(
                "shl rdx, 32",
                "lea rax, [rdx + rcx]",
                "add rsp, 0x38",
                "ret"
            )
        }
        #[unsafe(naked)]
        unsafe extern "system" fn still() {
            core::arch::naked_asm!("xor eax, eax", "add rsp, 0x38", "ret")
        }
        NEXT.store(moving as *const () as usize, Ordering::Relaxed);
        STATIC_GROUND.store(still as *const () as usize, Ordering::Relaxed);
        // SAFETY: the test provides the stack slot and both continuations.
        unsafe {
            assert_eq!(run(&0x5678), 0x5678_0000_1234);
            assert_eq!(run(&0), 0);
        }
    }
}
