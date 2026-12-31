//! Retail streaming texture records (LarpCity d5cb16a4b0). Change the
//! constructor argument only. Its bitmap and extra 4096 entries then
//! follow the capacity, and the original exhaustion trap stays intact.
use cinder_loader::callhook::{Regs, redirect_call};

const CALL: usize = 0x5DC_1061;
const MAKER: usize = 0x5B5_5A90;
const CAPACITY: u32 = 60_000;
const _: () = assert!(CAPACITY + 4096 < u16::MAX as u32);

fn enlarged(n: u32) -> u32 {
    if n == 0 { 0 } else { n.max(CAPACITY) }
}

unsafe extern "C" fn making(saved: *mut Regs) {
    // SAFETY: redirect_call gives exclusive access to its saved registers.
    let saved = unsafe { &mut *saved };
    let n = saved.rdx as u32;
    if enlarged(n) != n {
        saved.rdx = u64::from(enlarged(n));
    }
}

pub(super) fn install(base: usize) {
    if cinder_core::switch::asked("CINDER_TEXTURE_ROOM") == Some(false) {
        return;
    }
    // SAFETY: run verified the whole image before starting title threads.
    // redirect_call checks both E8 and the exact signed rel32 before writing.
    if let Err(error) = unsafe { redirect_call(base + CALL, base + MAKER, making) } {
        tracing::warn!(%error, "retaining original streaming record capacity");
    }
}

#[test]
fn only_raise_nonzero_small_requests_at_the_verified_call() {
    use cinder_loader::callhook::is_call_to;
    let expected = [0xe8, 0x2a, 0x4a, 0xd9, 0xff];
    assert!(is_call_to(&expected, CALL, MAKER));
    for i in 0..5 {
        let mut wrong = expected;
        wrong[i] ^= 1;
        assert!(!is_call_to(&wrong, CALL, MAKER));
    }
    assert_eq!([0, 1, 40_000, 59_999, 60_000, 60_001, u32::MAX].map(enlarged),
               [0, 60_000, 60_000, 60_000, 60_000, 60_001, u32::MAX]);
}

#[test]
fn only_the_capacity_register_changes() {
    let mut r = Regs { r11: 1, r10: 2, r9: 3, r8: 16, rdx: 40_000, rcx: 5, rax: 6, flags: 7, ret: 8 };
    for (before, after) in [(40_000, 60_000), (0, 0), (0xab_0000_ea61, 0xab_0000_ea61)] {
        r.rdx = before;
        // SAFETY: local saved-register block.
        unsafe { making(&mut r) };
        assert_eq!(r.rdx, after);
        assert_eq!((r.r11, r.r10, r.r9, r.r8, r.rcx, r.rax, r.flags, r.ret), (1, 2, 3, 16, 5, 6, 7, 8));
    }
}
