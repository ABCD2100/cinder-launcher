//! T-740 (phoenixclyde 28df99ce2a), only the observed 8.18.10.0514
//! Reset frame. Share the existing VEH. No logging, loader calls or locks.
use crate::d3d12_bit35_guard::{read_qword, read_u32, region, writable_range};
use crate::retail_faults::read;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use windows_sys::Win32::Foundation::EXCEPTION_ACCESS_VIOLATION;
use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, EXCEPTION_RECORD};
use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_IMAGE};

static ENABLED: AtomicBool = AtomicBool::new(false);
static ATTEMPTS: AtomicU32 = AtomicU32::new(0);
const BIT35: u64 = 1 << 35;
const SITE: usize = 0x46d2_17;
/// The faulting instruction and the following 29 bytes of its function.
const SITE_BYTES: [u8; 32] = [
    0x4c, 0x8b, 0x09, 0x49, 0x8b, 0x41, 0x18, 0xff, 0x15, 0xbc, 0x66, 0x23, 0x03, 0x48, 0x8b, 0x8b,
    0x70, 0x22, 0x00, 0x00, 0x48, 0x85, 0xc9, 0x74, 0x14, 0x48, 0x8b, 0x01, 0x44, 0x0f, 0xb6, 0xc7,
];
/// Offset of the faulting function's entry, `[rbx]`'s vtable slot `+0x20`.
const PROLOGUE: usize = 0x46d1_e0;
/// The function's first 24 bytes (`push rdi; sub rsp,0x20; movzx edi,r8b; ...`).
const PROLOGUE_BYTES: [u8; 24] = [
    0x48, 0x89, 0x5c, 0x24, 0x08, 0x48, 0x89, 0x6c, 0x24, 0x10, 0x48, 0x89, 0x74, 0x24, 0x18, 0x57,
    0x48, 0x83, 0xec, 0x20, 0x41, 0x0f, 0xb6, 0xf8,
];
/// Offset of `[rbx]`'s vtable slot that holds the faulting function.
const DISPATCH_AT: usize = 0x20;
/// Offset of the sub-object pointer in `rbx`: `mov rcx, [rbx+0xb60]`.
const CURSOR_AT: usize = 0xb60;
/// Vtable of the driver object in `rbx`.
const OBJECT_VTABLE: usize = 0x5bce_8a8;
/// Vtable of the argument object in `rdx`/`rsi`.
const ARG_VTABLE: usize = 0x5bd4_6d0;
/// Return address in `0x1a3d50` at `[rsp+0x28]`.
const CALLER_RETURN: usize = 0x1a3d_9a;
/// Return address in `0x1a3800` at `[rsp+0xf8]`.
const OUTER_RETURN: usize = 0x1a39_76;
/// The vtable slot the faulting function calls next: `mov rax, [r9+0x18]`.
const CALL_AT: usize = 0x18;
/// `SizeOfImage` of the amdxc64 build the offsets above are for.
const IMAGE_SIZE: u64 = 0x8a79_000;
/// The `.text` span of that image; a vtable's called slot must lie in it.
const TEXT_START: u64 = 0x1000;
const TEXT_END: u64 = 0x36a2_33c;

pub(super) fn enable() {
    ENABLED.store(true, Ordering::Release);
}

fn driver(rip: usize) -> Option<usize> {
    let base = rip.checked_sub(SITE)?;
    if base & 0xffff != 0 {
        return None;
    }
    let m = region(rip as u64)?;
    (m.Type == MEM_IMAGE
        && m.AllocationBase as usize == base
        && read::<4>(base + 0x138)? == *b"PE\0\0"
        && read_u32((base + 0x140) as u64)? == 0xcd94_0943
        && read_u32((base + 0x188) as u64)? as u64 == IMAGE_SIZE
        && read_u32((base + 0x190) as u64)? == 0x08c1_1233
        && read::<32>(rip)? == SITE_BYTES
        && read::<24>(base + PROLOGUE)? == PROLOGUE_BYTES
        && read_qword((base + OBJECT_VTABLE + DISPATCH_AT) as u64)? == (base + PROLOGUE) as u64)
        .then_some(base)
}

fn twin_vtable(twin: u64, base: usize) -> Option<u64> {
    let vtable = read_qword(twin)?;
    if vtable & 0x7 != 0 {
        return None;
    }
    let base = base as u64;
    let image_end = base.checked_add(IMAGE_SIZE)?;
    if vtable < base || vtable.checked_add(DISPATCH_AT as u64)? > image_end {
        return None;
    }
    let called = read_qword(vtable.checked_add(CALL_AT as u64)?)?;
    if called < base.checked_add(TEXT_START)? || called >= base.checked_add(TEXT_END)? {
        return None;
    }
    Some(vtable)
}

fn candidate(ctx: &CONTEXT, base: usize, valid: impl FnOnce(u64) -> bool) -> Option<(u64, u64)> {
    let (obj, arg, sp, bad) = (ctx.Rbx, ctx.Rsi, ctx.Rsp, ctx.Rcx);
    let base = base as u64;
    let slot = obj.checked_add(CURSOR_AT as u64)?;
    let twin = bad ^ BIT35;
    if [obj, arg, sp, bad, twin]
        .iter()
        .any(|&p| p < 0x10000 || p & 7 != 0)
        || ctx.Rdx != arg
        || !writable_range(slot, 8)
        || read_qword(obj)? != base + OBJECT_VTABLE as u64
        || read_qword(arg)? != base + ARG_VTABLE as u64
        || read_qword(slot)? != bad
        || read_qword(sp.checked_add(0x28)?)? != base + CALLER_RETURN as u64
        || read_qword(sp.checked_add(0xf8)?)? != base + OUTER_RETURN as u64
        || !valid(twin)
    {
        return None;
    }
    Some((slot, twin))
}

fn restore(slot: &AtomicU64, ctx: &mut CONTEXT, twin: u64, attempts: &AtomicU32) -> bool {
    if attempts
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
            (n < 32).then(|| n + 1)
        })
        .is_err()
        || slot
            .compare_exchange(ctx.Rcx, twin, Ordering::AcqRel, Ordering::Relaxed)
            .is_err()
    {
        return false;
    }
    ctx.Rcx = twin;
    true
}

pub(super) fn answer(record: &EXCEPTION_RECORD, ctx: &mut CONTEXT) -> bool {
    if !ENABLED.load(Ordering::Acquire)
        || record.ExceptionCode != EXCEPTION_ACCESS_VIOLATION
        || record.NumberParameters < 2
        || record.ExceptionInformation[0] != 0
        || record.ExceptionAddress as u64 != ctx.Rip
        || record.ExceptionInformation[1] as u64 != ctx.Rcx
    {
        return false;
    }
    let Some(base) = driver(ctx.Rip as usize) else {
        return false;
    };
    let Some((at, twin)) = candidate(ctx, base, |p| twin_vtable(p, base).is_some()) else {
        return false;
    };
    if !region(ctx.Rcx).is_some_and(|m| m.State != MEM_COMMIT) {
        return false;
    }
    // SAFETY: aligned, committed writable cursor of the verified live Reset
    // object. Do not overwrite a change since the checked read.
    restore(unsafe { &*(at as *const AtomicU64) }, ctx, twin, &ATTEMPTS)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reset_requires_both_returns_and_both_objects() {
        let base = 0x180000000;
        let mut obj = [0u64; CURSOR_AT / 8 + 1];
        let mut arg = [base + ARG_VTABLE as u64];
        let mut stack = [0u64; 32];
        obj[0] = base + OBJECT_VTABLE as u64;
        obj[CURSOR_AT / 8] = 0x8_b810_43b20;
        stack[5] = base + CALLER_RETURN as u64;
        stack[31] = base + OUTER_RETURN as u64;
        let mut c = CONTEXT::default();
        c.Rbx = obj.as_ptr() as u64;
        c.Rsi = arg.as_ptr() as u64;
        c.Rdx = c.Rsi;
        c.Rsp = stack.as_ptr() as u64;
        c.Rcx = obj[CURSOR_AT / 8];
        let check = || candidate(&c, base as usize, |t| t == 0x8_3810_43b20);
        assert_eq!(check(), Some((c.Rbx + CURSOR_AT as u64, c.Rcx ^ BIT35)));
        assert!(candidate(&c, base as usize, |_| false).is_none());
        for p in [&mut obj[0], &mut arg[0], &mut stack[5]] {
            *p += 1;
            assert!(check().is_none());
            *p -= 1;
        }
        stack[31] += 1;
        std::hint::black_box(&stack);
        assert!(check().is_none());
    }

    #[test]
    fn no_overwrite_or_retry_beyond_cap() {
        let mut c = CONTEXT::default();
        c.Rcx = 1;
        let slot = AtomicU64::new(2);
        let count = AtomicU32::new(30);
        assert!(!restore(&slot, &mut c, 3, &count));
        assert_eq!(c.Rcx, 1);
        c.Rcx = 2;
        assert!(restore(&slot, &mut c, 3, &count));
        assert!(!restore(&slot, &mut c, 4, &count));
        assert_eq!((slot.load(Ordering::Relaxed), c.Rcx), (3, 3));
    }

    #[test]
    fn dispatch_must_be_inside_driver_text() {
        let mut table = [0u64; 4];
        let base = table.as_ptr() as usize - 0x10000;
        let object = [table.as_ptr() as u64];
        let twin = object.as_ptr() as u64;
        for (rva, valid) in [
            (TEXT_START - 1, false),
            (TEXT_START, true),
            (TEXT_END - 1, true),
            (TEXT_END, false),
        ] {
            table[3] = base as u64 + rva;
            std::hint::black_box(&table);
            assert_eq!(twin_vtable(twin, base).is_some(), valid);
        }
    }
}
