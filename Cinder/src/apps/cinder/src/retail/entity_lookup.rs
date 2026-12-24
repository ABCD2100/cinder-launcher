// SPDX-License-Identifier: GPL-3.0-or-later
// Adapted from JaxeMaster/Jaxe PR #648 (GPL-3.0), linux/crates/jaxe-game/src/entity_lookup.rs.
// https://github.com/JaxeMaster/Jaxe/pull/648
//! Terminate retail 1.0.2.1's draw-list lookup on an absent table or missing entity.
//! In addition to the empty-control-byte test at +0x56C_63E1, stop after one full
//! traversal. R13 is saved by the prologue and overwritten before use on a hit.

use windows_sys::Win32::System::{
    Diagnostics::Debug::FlushInstructionCache,
    Memory::{PAGE_EXECUTE_READ, VirtualProtect},
    Threading::GetCurrentProcess,
};

/// `mov r10d, [rip + 0x3684490]` (group count at +0x876_FC48).
const CAP_LOAD_AT: usize = 0x50E_B7B1;
const CAP_LOAD: [u8; 7] = [0x44, 0x8B, 0x15, 0x90, 0x44, 0x68, 0x03];

/// `dec r10d` (`group_mask = group_count - 1`).
const DEC_CAP_AT: usize = 0x50E_B7DD;
const DEC_CAP: [u8; 3] = [0x41, 0xFF, 0xCA];

/// `mov rdx, [rip + 0x3684455]` (table pointer at +0x876_FC50).
const PTR_LOAD_AT: usize = 0x50E_B7F4;
const PTR_LOAD: [u8; 7] = [0x48, 0x8B, 0x15, 0x55, 0x44, 0x68, 0x03];

/// `vmovd xmm0, r11d; vpbroadcastb xmm0, xmm0` immediately before the probe loop.
const SETUP_XMM0_AT: usize = 0x50E_B805;
const SETUP_XMM0: [u8; 10] = [0xC4, 0xC1, 0x79, 0x6E, 0xC3, 0xC4, 0xE2, 0x79, 0x78, 0xC0];

/// Probe loop head through `je +0x50E_B9D1`:
/// `and eax, r10d; lea rbx, [rax+rax*8]; shl rbx, 4; vpcmpeqb xmm1, xmm0, [rdx+rbx];`
/// `vpmovmskb r11d, xmm1; test r11d, r11d; je +0x50E_B9D1`.
const LOOP_HEAD_AT: usize = 0x50E_B80F;
const LOOP_HEAD: [u8; 29] = [
    0x44, 0x21, 0xD0, 0x48, 0x8D, 0x1C, 0xC0, 0x48, 0xC1, 0xE3, 0x04, 0xC5, 0xF9, 0x74, 0x0C, 0x1A,
    0xC5, 0x79, 0xD7, 0xD9, 0x45, 0x85, 0xDB, 0x0F, 0x84, 0xA5, 0x01, 0x00, 0x00,
];

/// Clean `void` epilogue: `add rsp, 0x28; pop rbx..r15; ret`.
const EPILOGUE_AT: usize = 0x50E_B910;
const EPILOGUE: [u8; 17] = [
    0x48, 0x83, 0xC4, 0x28, 0x5B, 0x5D, 0x5F, 0x5E, 0x41, 0x5C, 0x41, 0x5D, 0x41, 0x5E, 0x41, 0x5F,
    0xC3,
];

/// `blsr r14d, r14d; jne +0x50E_B833; inc eax; jmp +0x50E_B80F`.
const MISS_TAIL_AT: usize = 0x50E_B9C6;
const MISS_TAIL: [u8; 18] = [
    0xC4, 0xC2, 0x08, 0xF3, 0xCE, 0x0F, 0x85, 0x62, 0xFE, 0xFF, 0xFF, 0xFF, 0xC0, 0xE9, 0x37, 0xFE,
    0xFF, 0xFF,
];

/// `inc eax; jmp +0x50E_B80F` — the unguarded miss continuation at the tail of [`MISS_TAIL`].
const MISS_NEXT_AT: usize = 0x50E_B9D1;
const MISS_NEXT: [u8; 7] = [0xFF, 0xC0, 0xE9, 0x37, 0xFE, 0xFF, 0xFF];

const MATCH_CHECK_AT: usize = 0x50E_B82C;
const MATCH_CHECK: [u8; 23] = [
    0x48, 0x01, 0xD3, 0x45, 0x0F, 0xB7, 0xF3, 0xF3, 0x45, 0x0F, 0xBC, 0xDE, 0x42, 0x39, 0x4C, 0xDB,
    0x10, 0x0F, 0x85, 0x83, 0x01, 0x00, 0x00,
];

const ANCHORS: &[(usize, &[u8])] = &[
    (
        0x50E_B750,
        &[
            0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83,
            0xEC, 0x28,
        ],
    ),
    (CAP_LOAD_AT, &CAP_LOAD),
    (DEC_CAP_AT, &DEC_CAP),
    (PTR_LOAD_AT, &PTR_LOAD),
    (SETUP_XMM0_AT, &SETUP_XMM0),
    (LOOP_HEAD_AT, &LOOP_HEAD),
    (MATCH_CHECK_AT, &MATCH_CHECK),
    (0x50E_B8A7, &[0x46, 0x0F, 0xB7, 0x6C, 0xDA, 0x14]), // movzx r13d,[rdx+r11*8+14h]
    (EPILOGUE_AT, &EPILOGUE),
    (MISS_TAIL_AT, &MISS_TAIL),
];

fn branch(code: &mut Vec<u8>, origin: usize, op: &[u8], dest: usize) -> Option<()> {
    code.extend_from_slice(op);
    let next = origin.checked_add(code.len() + 4)?;
    let disp = i32::try_from(dest as i128 - next as i128).ok()?;
    code.extend(disp.to_le_bytes());
    Some(())
}

fn jump<const N: usize>(from: usize, to: usize) -> Option<[u8; N]> {
    if N < 5 {
        return None;
    }
    let mut bytes = vec![];
    branch(&mut bytes, from, &[0xe9], to)?;
    bytes.resize(N, 0x90);
    bytes.try_into().ok()
}

// Direct branches throughout: no synthetic return addresses or live register spills.
fn guards(base: usize, page: usize) -> Option<(Vec<u8>, usize)> {
    let done = base.checked_add(EPILOGUE_AT)?;
    let probe = base.checked_add(LOOP_HEAD_AT)?;
    let mut code = vec![0x48, 0x85, 0xd2]; // test rdx,rdx
    branch(&mut code, page, &[0x0f, 0x84], done)?;
    code.extend([0x45, 0x8d, 0x6a, 0x01, 0x45, 0x85, 0xed]); // lea r13d,[r10+1]; test r13d,r13d
    branch(&mut code, page, &[0x0f, 0x84], done)?;
    code.extend(SETUP_XMM0);
    branch(&mut code, page, &[0xe9], probe)?;

    let miss = page.checked_add(code.len())?;
    code.extend([0x41, 0xff, 0xcd]); // dec r13d (one decrement per exhausted group)
    branch(&mut code, page, &[0x0f, 0x84], done)?;
    // RBX is an offset after a tag miss but a pointer after a key miss. Rebuild
    // it from the masked EAX. VPSIGNB(x,x) leaves only 0x80 negative, so a
    // tombstone does not terminate a search. Use an unaligned load.
    code.extend([
        0x48, 0x8d, 0x1c, 0xc0, 0x48, 0xc1, 0xe3, 0x04, // lea rbx,[rax+8*rax]; shl rbx,4
        0xc5, 0xfa, 0x6f, 0x0c, 0x1a, // vmovdqu xmm1,[rdx+rbx]
        0xc4, 0xe2, 0x71, 0x08, 0xc9, // vpsignb xmm1,xmm1,xmm1
        0xc5, 0x79, 0xd7, 0xd9, 0x45, 0x85, 0xdb, // vpmovmskb r11d,xmm1; test r11d,r11d
    ]);
    branch(&mut code, page, &[0x0f, 0x85], done)?;
    code.extend([0xff, 0xc0]); // inc eax
    branch(&mut code, page, &[0xe9], probe)?;
    Some((code, miss))
}

/// # Safety
/// The caller has verified the retail build and exclusively owns the idle mapped image.
pub(super) unsafe fn install(base: usize, size: usize) {
    if base == 0 || base.checked_add(size).is_none() || size < 0x876_FC50 + 8 {
        return;
    }
    for &(at, expected) in ANCHORS {
        // SAFETY: all anchors precede the table globals checked above.
        if at + expected.len() > size
            || unsafe { std::slice::from_raw_parts((base + at) as *const u8, expected.len()) }
                != expected
        {
            tracing::warn!(at, "entity lookup: retail signature mismatch");
            return;
        }
    }
    let entry = base + SETUP_XMM0_AT;
    let tail = base + MISS_NEXT_AT;
    let page = match cinder_loader::near_data(entry, 4096) {
        Ok(p) => p,
        Err(error) => {
            tracing::warn!(%error, "entity lookup: no nearby page");
            return;
        }
    };
    let Some((code, miss)) = guards(base, page) else {
        return;
    };
    let (Some(first), Some(second)) = (
        jump::<{ SETUP_XMM0.len() }>(entry, page),
        jump::<{ MISS_NEXT.len() }>(tail, miss),
    ) else {
        return;
    };
    if code.len() > 4096 {
        return;
    }
    let mut old = 0;
    // SAFETY: dedicated process-lifetime RW page, made RX before publishing either jump.
    unsafe {
        std::ptr::copy_nonoverlapping(code.as_ptr(), page as *mut u8, code.len());
        if VirtualProtect(page as *const _, 4096, PAGE_EXECUTE_READ, &mut old) == 0
            || FlushInstructionCache(GetCurrentProcess(), page as *const _, code.len()) == 0
        {
            tracing::warn!("entity lookup: could not finalize guards");
            return;
        }
    }
    // SAFETY: both sites are complete instructions with no interior branch targets.
    // Publish the counter initializer first. A failed finalization can mean that
    // a write already occurred, so never remove it under an installed miss guard.
    if let Err(error) = unsafe { cinder_loader::patch(entry, &SETUP_XMM0, &first) } {
        tracing::warn!(%error, "entity lookup: entry guard failed");
        return;
    }
    if let Err(error) = unsafe { cinder_loader::patch(tail, &MISS_NEXT, &second) } {
        tracing::warn!(%error, "entity lookup: miss guard failed");
        // SAFETY: restore only if the miss path is still completely original.
        if unsafe { std::slice::from_raw_parts(tail as *const u8, MISS_NEXT.len()) } == MISS_NEXT {
            if let Err(rollback) = unsafe { cinder_loader::patch(entry, &first, &SETUP_XMM0) } {
                tracing::warn!(%rollback, "entity lookup: entry rollback failed");
            }
        }
        return;
    }
    tracing::info!("entity lookup: installed table and probe guards");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "needs CINDER_RETAIL_IMAGE"]
    fn retail_anchors_match() {
        let (file, info) = super::super::retail_image();
        for &(rva, bytes) in ANCHORS {
            let at = info.rva_to_file_offset(rva as u32).unwrap() as usize;
            assert_eq!(&file[at..at + bytes.len()], bytes);
        }
    }
    use iced_x86::{Decoder, DecoderOptions, Mnemonic, Register};

    #[test]
    fn null_empty_and_exhausted_groups_reach_the_saved_register_epilogue() {
        let base = 0x140000000;
        for page in [base - 0x10000, base + 0x10000000] {
            let (code, miss) = guards(base, page).unwrap();
            let mut decoder = Decoder::with_ip(64, &code, page as u64, DecoderOptions::NONE);
            let mut exits = vec![];
            let mut counter_initialized = false;
            while decoder.can_decode() {
                let i = decoder.decode();
                assert!(!i.is_invalid());
                if i.mnemonic() == Mnemonic::Lea && i.op0_register() == Register::R13D {
                    assert_eq!(i.memory_base(), Register::R10);
                    assert_eq!(i.memory_displacement64(), 1);
                    counter_initialized = true;
                }
                if i.ip() == miss as u64 {
                    assert!(counter_initialized);
                    assert_eq!(
                        (i.mnemonic(), i.op0_register()),
                        (Mnemonic::Dec, Register::R13D)
                    );
                }
                if i.is_jcc_short_or_near() || i.is_jmp_short_or_near() {
                    exits.push((i.mnemonic(), i.near_branch_target() as usize - base));
                }
            }
            use Mnemonic::{Je, Jmp, Jne};
            assert_eq!(
                exits,
                [
                    (Je, EPILOGUE_AT),
                    (Je, EPILOGUE_AT),
                    (Jmp, LOOP_HEAD_AT),
                    (Je, EPILOGUE_AT),
                    (Jne, EPILOGUE_AT),
                    (Jmp, LOOP_HEAD_AT)
                ]
            );
        }
    }

    #[test]
    fn rejects_unreachable_jump_and_checks_both_miss_paths() {
        assert!(jump::<4>(0, 64).is_none());
        assert!(jump::<7>(0, 0x90000000).is_none());
        assert_eq!(&MISS_TAIL[MISS_NEXT_AT - MISS_TAIL_AT..], &MISS_NEXT);
        assert_eq!(LOOP_HEAD_AT + LOOP_HEAD.len() + 0x1a5, MISS_NEXT_AT);
        assert_eq!(SETUP_XMM0_AT + SETUP_XMM0.len(), LOOP_HEAD_AT);
    }
}
