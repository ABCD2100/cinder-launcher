//! clancy 11a2ac6820 and d89b16bb9b. Keep the title's destructor,
//! register saves and wheel loop. Claim the contact once, before destroying it.
const LOAD: usize = 0x518_d317;
const READ: [u8; 7] = [0x48, 0x8b, 0x81, 0xc0, 0, 0, 0];
const TEST: [u8; 5] = [0x48, 0x85, 0xc0, 0x75, 0x55];
const CLEAR: [u8; 11] = [0x48, 0xc7, 0x81, 0xc0, 0, 0, 0, 0, 0, 0, 0];
// xor eax,eax; xchg [rcx+0xc0],rax; ret. The following test sets flags anew.
const CLAIM: [u8; 10] = [0x31, 0xc0, 0x48, 0x87, 0x81, 0xc0, 0, 0, 0, 0xc3];
const BACK: (usize, &[u8]) = (0x518_d38a, &[0x48, 0x89, 0xf1, 0xeb, 0x94]);
const TASKS: usize = 0x5ab_b940;
const ASK: [u8; 5] = [0xe8, 0xfb, 0x35, 0x61, 0xff];
const COUNT: u32 = 100_000;
const SITES: &[(usize, &[u8])] = &[
    (LOAD, &READ),
    (LOAD + 7, &TEST),
    (LOAD + 12, &CLEAR),
    BACK,
    (
        0x518_d378,
        &[
            0x4c, 0x8b, 0, 0x48, 0x89, 0xce, 0x48, 0x89, 0xc1, 0xba, 1, 0, 0, 0, 0x41, 0xff, 0x50,
            8,
        ],
    ),
];

pub(super) unsafe fn install(base: usize) -> Result<(), cinder_loader::DetourError> {
    // SAFETY: the verified idle image is mapped. A write failure aborts startup.
    unsafe {
        if SITES.iter().all(|&(at, code)| {
            std::slice::from_raw_parts((base + at) as *const u8, code.len()) == code
        }) {
            cinder_loader::call_stub(base + LOAD, &READ, &CLAIM)?;
            // Both the empty path and the path after the destructor return here.
            // Neither may clear a newer contact.
            cinder_loader::patch(base + LOAD + 12, &CLEAR, &[0x90; 11])?;
        }
        let mut result = [0xb8; 5]; // mov eax, COUNT
        result[1..].copy_from_slice(&COUNT.to_le_bytes());
        cinder_loader::patch(base + TASKS, &ASK, &result)?;
    }
    Ok(())
}

#[test]
#[ignore = "needs CINDER_RETAIL_IMAGE"]
fn retail_contact_release_and_worker_pool() {
    super::check_retail_sites(SITES);
    super::check_retail_sites(&[(TASKS, &ASK)]);
}

#[test]
fn contact_paths_and_worker_count() {
    assert_eq!(BACK.0 + 5 - 0x6c, LOAD + 12);
    assert_eq!(LOAD + 12 + 0x55, 0x518_d378);
    assert_eq!(TASKS + 5 - 0x9eca05, 0x50c_ef40);
    const { assert!(COUNT > 55_000 && COUNT < 0x1fffe) };
}

#[test]
fn two_workers_cannot_claim_the_same_contact() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use windows_sys::Win32::System::Memory::*;
    let object = [const { AtomicUsize::new(0) }; 25];
    let contact = &object[0xc0 / 8];
    contact.store(42, Ordering::Relaxed);
    // SAFETY: aligned atomic slot, isolated test page, both workers joined before free.
    unsafe {
        let code = VirtualAlloc(
            std::ptr::null(),
            CLAIM.len(),
            MEM_COMMIT | MEM_RESERVE,
            PAGE_EXECUTE_READWRITE,
        );
        assert!(!code.is_null());
        std::ptr::copy_nonoverlapping(CLAIM.as_ptr(), code.cast(), CLAIM.len());
        let claim: extern "system" fn(*const AtomicUsize) -> usize = std::mem::transmute(code);
        let mut pair = std::thread::scope(|scope| {
            let other = scope.spawn(|| claim(object.as_ptr()));
            [claim(object.as_ptr()), other.join().unwrap()]
        });
        pair.sort();
        assert_eq!(pair, [0, 42]);
        assert_eq!(contact.load(Ordering::Relaxed), 0);
        VirtualFree(code, 0, MEM_RELEASE);
    }
}
