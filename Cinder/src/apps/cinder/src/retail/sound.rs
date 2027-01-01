//! Output ring and skipped fills, after LarpCity 1cb3d989a2 (Snap).
use std::sync::atomic::AtomicU64;

const RING: usize = 0x1e7_f5bd;
const STORE: [u8; 10] = [0xc7, 0x81, 0x10, 0x0e, 0, 0, 4, 0, 0, 0];
const FILLS: [usize; 2] = [0x43a_e04b, 0x43a_e49d];
// lea rcx,[r8*4]; cmp rcx,rax; jae skip
const CHECK: [u8; 13] = [
    0x4a, 0x8d, 0x0c, 0x85, 0, 0, 0, 0, 0x48, 0x39, 0xc1, 0x73, 0x14,
];


fn blocks(value: Option<&str>) -> u8 {
    match value.map(str::trim) {
        Some("4") => 4,
        Some("12") => 12,
        _ => 8,
    }
}

// Replay the comparison without entering Rust on the mixer thread. Carry
// set means enough samples. Otherwise count and restore the exact flags.
fn compare(counter: &AtomicU64) -> Vec<u8> {
    let mut code = CHECK[..11].to_vec();
    code.extend([0x72, 19, 0x50, 0x48, 0xb8]); // jb ret; push rax; mov rax, counter
    code.extend((counter as *const _ as usize).to_le_bytes());
    code.extend([0xf0, 0x48, 0xff, 0x00, 0x58]); // lock inc qword [rax]; pop rax
    code.extend(&CHECK[8..11]);
    code.push(0xc3);
    code
}

pub(super) unsafe fn install(base: usize) -> Result<(), cinder_loader::DetourError> {
    let n = blocks(std::env::var("CINDER_AUDIO_RING_BLOCKS").ok().as_deref());
    for at in FILLS {
        // SAFETY: the caller verified the idle retail image, including the branch.
        if unsafe { std::slice::from_raw_parts((base + at) as *const u8, CHECK.len()) } != CHECK {
            tracing::warn!("audio: unfamiliar fill check, leaving the original ring");
            return Ok(());
        }
    }
    // SAFETY: only the immediate changes. Both inline sites replace two
    // whole instructions and leave the original branch and live registers intact.
    unsafe {
        if n != 4 {
            let mut store = STORE;
            store[6] = n;
            cinder_loader::patch(base + RING, &STORE, &store)?;
        }
        let stub = compare(&cinder_hle::modules::audio::SKIPPED_FILLS);
        for at in FILLS {
            cinder_loader::call_stub(base + at, &CHECK[..11], &stub)?;
        }
    }
    tracing::info!(blocks = n, "audio: output ring");
    Ok(())
}

#[test]
#[ignore = "needs CINDER_RETAIL_IMAGE"]
fn retail_ring_and_both_fills() {
    super::check_retail_sites(&[(RING, &STORE), (FILLS[0], &CHECK), (FILLS[1], &CHECK)]);
}

#[test]
fn only_short_default_and_long_rings() {
    assert_eq!(blocks(Some(" 4 ")), 4);
    assert_eq!(blocks(Some("12")), 12);
    for v in [
        None,
        Some("8"),
        Some("0"),
        Some("-4"),
        Some("16"),
        Some("bad"),
    ] {
        assert_eq!(blocks(v), 8);
    }
}

#[test]
fn skipped_fill_counter_preserves_the_original_branch() {
    use windows_sys::Win32::System::Memory::*;
    // mov rax,rdx; call stub; setae al; movzx eax,al; ret
    let mut code = vec![
        0x48, 0x89, 0xd0, 0xe8, 7, 0, 0, 0, 0x0f, 0x93, 0xc0, 0x0f, 0xb6, 0xc0, 0xc3,
    ];
    let calls = AtomicU64::new(0);
    code.extend(compare(&calls));
    // SAFETY: isolated test page. RDX = ready, R8 = frames, calls outlives the code.
    unsafe {
        let p = VirtualAlloc(
            std::ptr::null(),
            code.len(),
            MEM_COMMIT | MEM_RESERVE,
            PAGE_EXECUTE_READWRITE,
        );
        assert!(!p.is_null());
        std::ptr::copy_nonoverlapping(code.as_ptr(), p.cast(), code.len());
        let run: extern "system" fn(u64, u64, u64) -> u32 = std::mem::transmute(p);
        for ready in [1025, 1024, 0, 1023, 4096] {
            assert_eq!(run(0, ready, 256), u32::from(ready <= 1024));
        }
        VirtualFree(p, 0, MEM_RELEASE);
    }
    assert_eq!(calls.load(std::sync::atomic::Ordering::Relaxed), 3);
}
