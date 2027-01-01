//! Event-ring cursor recovery, adapted from phoenixclyde 67dda401df.
//! Never scan other heaps or guess an address. Only a lost bit at the
//! observed first store of the verified Agility runtime may be restored.
use crate::retail_faults::read;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use windows_sys::Win32::Foundation::EXCEPTION_ACCESS_VIOLATION;
use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, EXCEPTION_RECORD};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_IMAGE, MEMORY_BASIC_INFORMATION, PAGE_READWRITE, VirtualQuery,
};

static ENABLED: AtomicBool = AtomicBool::new(false);
static REPAIRED: AtomicU32 = AtomicU32::new(0);
const BIT35: u64 = 1 << 35;
const MIN_VALID_ADDRESS: u64 = 0x1_0000;
/// Most repairs one process makes before the fault goes on.
pub const REPAIR_CAP: u32 = 32;

/// Offset of the faulting `mov [rax+rcx*4], r9d` in D3D12Core.
const SITE: usize = 0xe6a79;
/// The faulting instruction and the following 21 bytes of its function.
const SITE_BYTES: [u8; 25] = [
    0x44, 0x89, 0x0c, 0x88, 0x4c, 0x89, 0x5c, 0x24, 0x38, 0x48, 0x89, 0x7c, 0x24, 0x40, 0x45, 0x85,
    0xc9, 0x74, 0x10, 0x41, 0x83, 0xf9, 0x01, 0x75, 0x34,
];
/// Return address in `ID3D12GraphicsCommandList::Reset` at `[rsp+0x78]`.
const CALLER_RETURN: usize = 0x320001;
/// Ring size stored at `[r11+0x18]`.
const RING_SIZE: u64 = 0x10000;
/// Entry capacity of the ring: `(RING_SIZE - 0x1000) / 4`.
const RING_CAPACITY: u64 = 0x3c00;
/// Bytes of the ring object the handler reads (`r11+0x00..r11+0xb8`).
const RING_SPAN: usize = 0xb8;
/// Bytes of the twin the re-executed store writes and reads.
const TWIN_SPAN: usize = 4;

pub(super) fn enable() {
    ENABLED.store(true, Ordering::Release);
}

pub(super) fn region(at: u64) -> Option<MEMORY_BASIC_INFORMATION> {
    let mut m = MEMORY_BASIC_INFORMATION::default();
    // SAFETY: metadata query only, m is a complete output buffer.
    let n = unsafe { VirtualQuery(at as *const _, &mut m, size_of_val(&m)) };
    (n == size_of_val(&m)).then_some(m)
}

pub(super) fn writable_range(at: u64, len: usize) -> bool {
    region(at).is_some_and(|m| {
        m.State == MEM_COMMIT
            && m.Protect == PAGE_READWRITE
            && (at as usize).wrapping_sub(m.BaseAddress as usize)
                <= m.RegionSize.saturating_sub(len)
    })
}

pub(super) fn read_qword(at: u64) -> Option<u64> {
    read(at as usize).map(u64::from_le_bytes)
}

pub(super) fn read_u32(at: u64) -> Option<u32> {
    read(at as usize).map(u32::from_le_bytes)
}

fn runtime(rip: usize) -> Option<usize> {
    let base = rip.checked_sub(SITE)?;
    let m = region(rip as u64)?;
    // Check the actual allocation base, image stamp, size, checksum and
    // instruction bytes without taking the Windows loader lock in a VEH.
    (m.Type == MEM_IMAGE
        && m.AllocationBase as usize == base
        && read::<4>(base + 0x120)? == *b"PE\0\0"
        && read_u32((base + 0x128) as u64)? == 0x883f_8e05
        && read_u32((base + 0x170) as u64)? == 0x4b_7000
        && read_u32((base + 0x178) as u64)? == 0x4a_7322
        && read::<25>(rip)? == SITE_BYTES)
        .then_some(base)
}

/// The exact frame shape of the ring-append fault (`D3D12Core+0xe6a79`):
/// returns `(r11, bad)` when every register, stack slot and ring field
/// matches the crash. Read-only.
fn ring_shape(context: &CONTEXT, base: usize) -> Option<(u64, u64)> {
    let r11 = context.R11;
    let bad = context.Rax;
    if r11 & 0x7 != 0 || r11 < MIN_VALID_ADDRESS || bad < MIN_VALID_ADDRESS {
        return None;
    }
    if !writable_range(r11, RING_SPAN) {
        return None;
    }
    if read_qword(r11.checked_add(0x18)?)? != RING_SIZE {
        return None;
    }
    if read_qword(r11.checked_add(0x28)?)? != context.Rbx {
        return None;
    }
    let index = read_u32(r11.checked_add(0xa0)?)? as u64;
    if index >= RING_CAPACITY || context.Rcx != index {
        return None;
    }
    if read_qword(r11.checked_add(0xb0)?)? != bad {
        return None;
    }
    let rsp = context.Rsp;
    let base = base as u64;
    if read_qword(rsp.checked_add(0x78)?)? != base.checked_add(CALLER_RETURN as u64)? {
        return None;
    }
    Some((r11, bad))
}

fn candidate(
    ctx: &CONTEXT,
    base: usize,
    fault: u64,
    writable: impl Fn(u64, usize) -> bool,
) -> Option<(u64, u64)> {
    let (object, bad) = ring_shape(ctx, base)?;
    if ctx.Rcx != 0 || bad != fault || bad & BIT35 != 0 || bad & 0xfff != 0 {
        return None;
    }
    let twin = bad | BIT35;
    let ring = read_qword(object.checked_add(0xa8)?)?;
    if ring.checked_add(0x1000)? != twin || !writable(twin, TWIN_SPAN) {
        return None;
    }
    Some((object.checked_add(0xb0)?, twin))
}

pub(super) fn answer(record: &EXCEPTION_RECORD, ctx: &mut CONTEXT) -> bool {
    if !ENABLED.load(Ordering::Acquire)
        || record.ExceptionCode != EXCEPTION_ACCESS_VIOLATION
        || record.NumberParameters < 2
        || record.ExceptionInformation[0] != 1
        || record.ExceptionAddress as u64 != ctx.Rip
        || record.ExceptionInformation[1] as u64 != ctx.Rax
    {
        return false;
    }
    let Some(base) = runtime(ctx.Rip as usize) else {
        return false;
    };
    let Some((cursor, twin)) = candidate(ctx, base, ctx.Rax, writable_range) else {
        return false;
    };
    if !region(ctx.Rax).is_some_and(|m| m.State != MEM_COMMIT) {
        return false;
    }
    if REPAIRED
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
            (n < REPAIR_CAP).then_some(n + 1)
        })
        .is_err()
    {
        return false;
    }
    // SAFETY: this thread is appending to its live ring. Its aligned cursor
    // lies inside the verified writable object. Refuse a concurrent change.
    let slot = unsafe { &*(cursor as *const AtomicU64) };
    restore(slot, ctx, twin)
}

fn restore(slot: &AtomicU64, ctx: &mut CONTEXT, twin: u64) -> bool {
    if slot
        .compare_exchange(ctx.Rax, twin, Ordering::AcqRel, Ordering::Relaxed)
        .is_err()
    {
        return false;
    }
    ctx.Rax = twin;
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    /// The crash's corrupt cursor `0x1d23ebc1000` and its bit-35 twin
    /// `0x1da3ebc1000` (ring base `0x1da3ebc0000` plus `0x1000`).
    const CRASH_BAD: u64 = 0x1_D23EB_C1000;
    const CRASH_TWIN: u64 = 0x1_DA3EB_C1000;
    const CRASH_OWNER: u64 = 0x808F_79B420;

    /// A 16-byte aligned byte buffer for frames that need alignment.
    #[repr(align(16))]
    struct Aligned<const N: usize>([u8; N]);

    fn put_q(buf: &mut [u8], at: usize, value: u64) {
        buf[at..at + 8].copy_from_slice(&value.to_le_bytes());
    }

    fn put_d(buf: &mut [u8], at: usize, value: u32) {
        buf[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn ring_context(stack: &mut [u8], ring: &mut [u8], base: usize) -> CONTEXT {
        let rsp = stack.as_mut_ptr() as u64;
        let r11 = ring.as_mut_ptr() as u64;
        put_q(stack, 0x78, (base + CALLER_RETURN) as u64);
        put_q(ring, 0x18, RING_SIZE);
        put_q(ring, 0x28, CRASH_OWNER);
        put_d(ring, 0xa0, 0);
        put_q(ring, 0xa8, CRASH_TWIN - 0x1000);
        put_q(ring, 0xb0, CRASH_BAD);
        // SAFETY: a zeroed CONTEXT is valid storage; only the fields read are set.
        let mut context: CONTEXT = unsafe { std::mem::zeroed() };
        context.Rax = CRASH_BAD;
        context.Rbx = CRASH_OWNER;
        context.Rcx = 0;
        context.R11 = r11;
        context.Rsp = rsp;
        context.Rip = (base + SITE) as u64;
        context
    }

    #[test]
    fn ring_shape_accepts_the_crash_frame_and_rejects_changes() {
        let base = 0x7FFA_CF7D_0000usize;
        let mut stack = Aligned([0u8; 0xC0]);
        let mut ring = Aligned([0u8; 0xC0]);
        let mut context = ring_context(&mut stack.0, &mut ring.0, base);
        let r11 = context.R11;
        assert_eq!(ring_shape(&context, base), Some((r11, CRASH_BAD)));

        // Wrong/unaligned r11.
        context.R11 = r11 + 1;
        assert_eq!(ring_shape(&context, base), None);
        context.R11 = 0;
        assert_eq!(ring_shape(&context, base), None);
        context.R11 = r11;

        // Wrong rax (must equal the stored cursor at [r11+0xb0]).
        context.Rax = CRASH_BAD + 4;
        assert_eq!(ring_shape(&context, base), None);
        context.Rax = CRASH_BAD;

        // Ring size at [r11+0x18] must be 0x10000.
        put_q(&mut ring.0, 0x18, 0xf000);
        assert_eq!(ring_shape(&context, base), None);
        put_q(&mut ring.0, 0x18, RING_SIZE);

        // Owner at [r11+0x28] must be rbx.
        put_q(&mut ring.0, 0x28, CRASH_OWNER ^ 0x10);
        assert_eq!(ring_shape(&context, base), None);
        put_q(&mut ring.0, 0x28, CRASH_OWNER);
        context.Rbx = CRASH_OWNER ^ 0x10;
        assert_eq!(ring_shape(&context, base), None);
        context.Rbx = CRASH_OWNER;

        // The count at [r11+0xa0] must be below the ring capacity and equal rcx.
        put_d(&mut ring.0, 0xa0, 0x3c00);
        context.Rcx = 0x3c00;
        assert_eq!(ring_shape(&context, base), None);
        put_d(&mut ring.0, 0xa0, 0);
        context.Rcx = 0x3c00;
        assert_eq!(ring_shape(&context, base), None);
        put_d(&mut ring.0, 0xa0, 7);
        context.Rcx = 0;
        assert_eq!(ring_shape(&context, base), None);
        put_d(&mut ring.0, 0xa0, 0);
        context.Rcx = 0;

        // The stored cursor at [r11+0xb0] must equal rax.
        put_q(&mut ring.0, 0xb0, CRASH_BAD + 0x1000);
        assert_eq!(ring_shape(&context, base), None);
        put_q(&mut ring.0, 0xb0, CRASH_BAD);

        // Caller return address at [rsp+0x78] must be D3D12Core base+0x320001.
        put_q(&mut stack.0, 0x78, (base + CALLER_RETURN + 1) as u64);
        assert_eq!(ring_shape(&context, base), None);
        put_q(&mut stack.0, 0x78, 0);
        assert_eq!(ring_shape(&context, base), None);
        put_q(&mut stack.0, 0x78, (base + CALLER_RETURN) as u64);
        assert_eq!(ring_shape(&context, base), Some((r11, CRASH_BAD)));
        // Another base makes the return address mismatch.
        assert_eq!(ring_shape(&context, base + 0x1000), None);
    }

    #[test]
    fn restore_only_the_confirmed_lost_bit_and_replay_the_same_store() {
        let base = 0x7ffa_cf7d_0000;
        let mut stack = Aligned([0u8; 0xc0]);
        let mut ring = Aligned([0u8; 0xc0]);
        let mut ctx = ring_context(&mut stack.0, &mut ring.0, base);
        let matches = |at, n| at == CRASH_TWIN && n == 4;
        assert_eq!(
            candidate(&ctx, base, CRASH_BAD, matches),
            Some((ctx.R11 + 0xb0, CRASH_TWIN))
        );
        assert!(candidate(&ctx, base, CRASH_BAD + 4, matches).is_none());
        assert!(candidate(&ctx, base, CRASH_BAD, |_, _| false).is_none());
        put_q(&mut ring.0, 0xa8, CRASH_TWIN - 0x2000);
        assert!(candidate(&ctx, base, CRASH_BAD, matches).is_none());
        let slot = AtomicU64::new(CRASH_BAD + 4);
        assert!(!restore(&slot, &mut ctx, CRASH_TWIN));
        assert_eq!(ctx.Rax, CRASH_BAD);
        slot.store(CRASH_BAD, Ordering::Relaxed);
        let rip = ctx.Rip;
        assert!(restore(&slot, &mut ctx, CRASH_TWIN));
        assert_eq!(
            (ctx.Rax, ctx.Rip, slot.load(Ordering::Relaxed)),
            (CRASH_TWIN, rip, CRASH_TWIN)
        );
        assert!(runtime(SITE - 1).is_none());
        assert!(runtime(ring.0.as_ptr() as usize + SITE).is_none());
    }

    #[test]
    #[ignore = "needs the deployed D3D12Core.dll"]
    fn matches_deployed_runtime() {
        let file = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../bin/D3D12/D3D12Core.dll"
        ))
        .unwrap();
        let image = cinder_pe::ImageInfo::parse(&file).unwrap();
        let at = image.rva_to_file_offset(SITE as u32).unwrap() as usize;
        assert_eq!(&file[at..at + SITE_BYTES.len()], &SITE_BYTES);
        for (off, expected) in [(0x128, 0x883f_8e05), (0x170, 0x4b_7000), (0x178, 0x4a_7322)] {
            assert_eq!(
                u32::from_le_bytes(file[off..off + 4].try_into().unwrap()),
                expected
            );
        }
    }
}
