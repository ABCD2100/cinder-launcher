//! A fault in the title's entity test (`hooks::entity`).
//!
//! Ported from Clancy (`ka1qux/clancy-larp` `entity_test.rs`).
//!
//! A search of entities near a place (the closest-vehicle native and three
//! others) looks up each entity's model. For an unknown model, `r14` is 0 and
//! the read `[r14+8]` at +0x4aad563 crashes. Such an entity now leaves by the
//! function's own "no match" exit (+0x4aad5e9) after verifying every byte of
//! the code it relies on. `CINDER_ENTITY_FAULT=1` leaves the fault to end the run.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows_sys::Win32::Foundation::EXCEPTION_ACCESS_VIOLATION;
use windows_sys::Win32::System::Diagnostics::Debug::EXCEPTION_POINTERS;

use crate::hooks::entity;

pub(crate) fn no_match(
    base: usize,
    rip: usize,
    r14: usize,
    kind: usize,
    address: usize,
    read: impl Fn(usize, &mut [u8]) -> bool,
) -> Option<usize> {
    if kind != 0
        || r14 != 0
        || address != entity::MODEL_FIELD
        || rip != base.checked_add(entity::MODEL_READ)?
    {
        return None;
    }
    let mut found = [0u8; 32];
    for &(rva, want) in entity::CODE {
        let found = found.get_mut(..want.len())?;
        if !read(base.checked_add(rva)?, found) || found != want {
            return None;
        }
    }
    base.checked_add(entity::NO_MATCH)
}

fn kept_fault() -> bool {
    static KEEP: OnceLock<bool> = OnceLock::new();
    *KEEP.get_or_init(|| std::env::var("CINDER_ENTITY_FAULT").is_ok_and(|v| v.trim() == "1"))
}

/// For the vectored handler: the entity test's read of a model the title's
/// lookup does not know leaves by the test's "no match" (`true`: continue
/// execution there).
///
/// # Safety
/// `info` comes from the system, for an exception being dispatched on this
/// thread, with its record and context non-null.
pub(crate) unsafe fn past_unknown_model(info: *mut EXCEPTION_POINTERS) -> bool {
    static PASSED: AtomicU64 = AtomicU64::new(0);
    // SAFETY: the caller checked both pointers.
    let (record, context) = unsafe { (&*(*info).ExceptionRecord, &mut *(*info).ContextRecord) };
    if record.ExceptionCode != EXCEPTION_ACCESS_VIOLATION
        || record.NumberParameters < 2
        || record.ExceptionInformation[0] != 0
        || record.ExceptionInformation[1] != entity::MODEL_FIELD
        || context.R14 != 0
        || kept_fault()
    {
        return false;
    }
    let rip = context.Rip as usize;
    let Some((image, rva)) = crate::crash::module_and_offset(rip) else {
        return false;
    };
    if !crate::hooks::is_1_0_2_1(&image) {
        return false;
    }
    let read = |at: usize, buf: &mut [u8]| {
        if at == 0 || !crate::crash::readable(at, buf.len()) {
            return false;
        }
        // SAFETY: `buf.len()` bytes at `at` are committed readable memory.
        unsafe { std::ptr::copy_nonoverlapping(at as *const u8, buf.as_mut_ptr(), buf.len()) };
        true
    };
    let (kind, address) = (record.ExceptionInformation[0], record.ExceptionInformation[1]);
    let Some(resume) = no_match(rip - rva, rip, context.R14 as usize, kind, address, read) else {
        return false;
    };
    context.Rip = resume as u64;
    let n = PASSED.fetch_add(1, Relaxed) + 1;
    if n.is_power_of_two() {
        tracing::warn!(
            at = format_args!("title+{rva:#x}"),
            address = format_args!("{address:#x}"),
            passed = n,
            "entity: the title's entity test read an unknown model: that entity counts as no match and the game \
             goes on (said at the 1st, 2nd, 4th... time; CINDER_ENTITY_FAULT=1 ends the run there instead)"
        );
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: usize = 0x7ffe_3bc1_c000;

    fn code(patch: Option<(usize, &[u8])>) -> impl Fn(usize, &mut [u8]) -> bool {
        let mut regions: Vec<(usize, Vec<u8>)> = entity::CODE
            .iter()
            .map(|&(rva, b)| (BASE + rva, b.to_vec()))
            .collect();
        if let Some((at, bytes)) = patch {
            for (start, b) in &mut regions {
                if at >= *start && at + bytes.len() <= *start + b.len() {
                    b[at - *start..at - *start + bytes.len()].copy_from_slice(bytes);
                }
            }
        }
        move |at: usize, buf: &mut [u8]| {
            regions
                .iter()
                .find(|(start, b)| at >= *start && at + buf.len() <= start + b.len())
                .map(|(start, b)| buf.copy_from_slice(&b[at - start..at - start + buf.len()]))
                .is_some()
        }
    }

    #[test]
    fn an_unknown_model_leaves_by_the_tests_own_no_match() {
        assert_eq!(
            no_match(BASE, BASE + entity::MODEL_READ, 0, 0, 8, code(None)),
            Some(BASE + entity::NO_MATCH)
        );
    }

    #[test]
    fn any_other_fault_is_left_to_end_the_run() {
        let at = BASE + entity::MODEL_READ;
        assert!(no_match(BASE, at, 0x1000, 0, 8, code(None)).is_none());
        assert!(no_match(BASE, at, 0, 1, 8, code(None)).is_none());
        assert!(no_match(BASE, at, 0, 0, 0x10, code(None)).is_none());
        assert!(no_match(BASE, at, 0, 8, 8, code(None)).is_none());
        assert!(no_match(BASE, at + 4, 0, 0, 8, code(None)).is_none());
        assert!(no_match(BASE, BASE + entity::NO_MATCH, 0, 0, 8, code(None)).is_none());
        for &(rva, bytes) in entity::CODE {
            for i in 0..bytes.len() {
                let changed = [bytes[i] ^ 0xff];
                let read = code(Some((BASE + rva + i, &changed)));
                assert!(no_match(BASE, at, 0, 0, 8, read).is_none(), "{rva:#x}+{i}");
            }
        }
        assert!(no_match(BASE, at, 0, 0, 8, |_: usize, _: &mut [u8]| false).is_none());
    }

    #[test]
    fn the_layout_fits_the_checks() {
        assert!(entity::CODE.iter().all(|(_, b)| !b.is_empty() && b.len() <= 32));
        assert!(entity::CODE.iter().any(|&(rva, b)| rva == entity::MODEL_READ && b[..4] == [0x49, 0x8b, 0x4e, 0x08]));
        assert!(entity::CODE.iter().any(|&(rva, b)| rva == entity::NO_MATCH && b[..4] == [0x31, 0xed, 0x89, 0xe8]));
    }
}
