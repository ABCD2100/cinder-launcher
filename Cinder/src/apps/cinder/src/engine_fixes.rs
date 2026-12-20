// SPDX-License-Identifier: GPL-3.0-or-later
// Adapted from:
// - vodka-rdna cb8e29b5b8 (originally larp-more-better v0.6.3 `apps/larp/src/hair.rs`):
//   hair sun tile shadow bit 28 patch (`CINDER_HAIR_TILE_SHADOWS`, default ON)
// - PengVIn unstable 0d45d77f6e / 1fce0e4197 (`apps/pengvin/src/shadows.rs::small_light_occlusion`):
//   small-light occlusion 2-byte visibility patch (`CINDER_SMALL_LIGHT_OCCLUSION`, default ON)
// Note: VODKA PR #292 (`+0x0A15_E200` world LOD scale keep-alive) is already present
// in Cinder (`apps/cinder/src/hooks.rs::lod_scale` + `cinder-hle/src/settings.rs::lod_scale_once`).
//! Zero-cache PE visual fixes for the retail title image (`1.0.2.1`):
//!
//! 1. **Hair sun tile shadows (`CINDER_HAIR_TILE_SHADOWS`, default ON)**:
//!    When `rt_local_shadows` is at Low/Medium, the title omits bit 28 of the
//!    strand-hair draw flags at `+0x3b10a5`, so hair tiles bypass
//!    `CS_ShadowRenderTiledMiscHair*` and glow when backlit by the sun. Setting
//!    bit 28 unconditionally restores hair sun shadows without raising
//!    `rt_local_shadows` (and without touching the three boot flag bytes that
//!    control local-light RT shadows).
//! 2. **Small-light occlusion visibility (`CINDER_SMALL_LIGHT_OCCLUSION`, default ON)**:
//!    At `+0x0227afd` (mesh test) and `+0x02290b3` (box test), the title uses
//!    `setne al` (`0x0f 0x95 0xc0`) after `vptest`, inverting visibility and
//!    culling unoccluded small lights. Changing both opcodes to `sete al`
//!    (`0x0f 0x94 0xc0`) restores small-light visibility.
//!
//! Every patch checks its full byte signature before writing a single byte.

const RETAIL: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

fn bytes_match(base: usize, size: usize, rva: usize, expected: &[u8]) -> bool {
    if rva.checked_add(expected.len()).is_none_or(|end| end > size) {
        return false;
    }
    // SAFETY: `[rva, rva + expected.len())` is bounds-checked within the mapped image.
    unsafe { std::slice::from_raw_parts((base + rva) as *const u8, expected.len()) == expected }
}

fn switch_on(cinder_name: &str) -> bool {
    cinder_core::switch::asked(cinder_name).unwrap_or(true)
}

/// Installs all zero-cache PE visual fixes for the retail image at `base`
/// (`size` bytes). Call before any title thread runs.
pub(crate) fn install(hash: &str, base: usize, size: usize) {
    if !hash.eq_ignore_ascii_case(RETAIL) {
        return;
    }
    hair::install(base, size);
    small_light_occlusion::install(base, size);
}

// ============================================================================
// 1. Hair sun tile shadows bit 28 (vodka-rdna cb8e29b5b8 / lmb v0.6.3)
// ============================================================================
mod hair {
    use super::*;

    /// `cmp byte [rip+...], 0 ; je ; mov cl, [..c29] ; or cl, [..c28] ; mov eax, [rbp-10h] ;
    /// movzx ecx, cl ; and ecx, 1 ; shl ecx, 1Ch ; jmp +5`
    pub(super) const BIT28_AT: usize = 0x3b_10a5;
    pub(super) const BIT28: [u8; 35] = [
        0x80, 0x3d, 0x34, 0x9a, 0x9c, 0x08, 0x00, 0x74, 0x1a, 0x8a, 0x0d, 0x75, 0x8b, 0x9a, 0x08,
        0x0a, 0x0d, 0x6e, 0x8b, 0x9a, 0x08, 0x8b, 0x45, 0xf0, 0x0f, 0xb6, 0xc9, 0x83, 0xe1, 0x01,
        0xc1, 0xe1, 0x1c, 0xeb, 0x05,
    ];

    /// `mov eax, [rbp-10h] ; mov ecx, 10000000h ; jmp +3b10cd ; nop5`
    pub(super) const SET_BIT28: [u8; 15] = [
        0x8b, 0x45, 0xf0, 0xb9, 0x00, 0x00, 0x00, 0x10, 0xeb, 0x1e, 0x0f, 0x1f, 0x44, 0x00, 0x00,
    ];

    pub(super) fn apply(base: usize, size: usize) -> Result<(), String> {
        if !bytes_match(base, size, BIT28_AT, &BIT28) {
            return Err("signature mismatch (another build?)".into());
        }
        // SAFETY: 35-byte block verified above; first 15 bytes are three whole
        // instructions entered only at `BIT28_AT`; replacement jumps to `+0x3b10cd`.
        unsafe { cinder_loader::patch(base + BIT28_AT, &BIT28[..SET_BIT28.len()], &SET_BIT28) }
            .map_err(|e| format!("patch failed at +{BIT28_AT:#x}: {e}"))
    }

    pub(super) fn install(base: usize, size: usize) {
        if !switch_on("CINDER_HAIR_TILE_SHADOWS") {
            tracing::info!("engine fixes: hair tile shadows disabled (CINDER_HAIR_TILE_SHADOWS=0)");
            return;
        }
        match apply(base, size) {
            Ok(()) => tracing::info!(
                "engine fixes: hair sun tile shadow bit 28 enabled (CINDER_HAIR_TILE_SHADOWS=0 to disable)"
            ),
            Err(why) => tracing::warn!(%why, "engine fixes: hair sun tile shadow patch skipped"),
        }
    }
}

// ============================================================================
// 2. Small-light occlusion 2-byte fix (PengVIn unstable 0d45d77f6e)
// ============================================================================
mod small_light_occlusion {
    use super::*;

    pub(super) const MESH_RVA: usize = 0x022_7afd;
    pub(super) const BOX_RVA: usize = 0x022_90b3;

    /// `vptest xmm0, xmm0; setne al; jmp rel32`
    pub(super) const MESH_OLD: [u8; 13] = [
        0xc4, 0xe2, 0x79, 0x17, 0xc0, 0x0f, 0x95, 0xc0, 0xe9, 0x67, 0xfd, 0xff, 0xff,
    ];
    pub(super) const BOX_OLD: [u8; 13] = [
        0xc4, 0xe2, 0x79, 0x17, 0xc0, 0x0f, 0x95, 0xc0, 0xe9, 0x79, 0xfd, 0xff, 0xff,
    ];

    /// Byte offset of the `setcc` opcode byte (`0x95` -> `0x94`) within each 13-byte pattern.
    pub(super) const OPCODE_OFFSET: usize = 6;
    pub(super) const SETNE_BYTE: u8 = 0x95;
    pub(super) const SETE_BYTE: u8 = 0x94;

    pub(super) fn patched_instruction(old: &[u8; 13]) -> [u8; 3] {
        // `0x0f 0x95 0xc0` (`setne al`) -> `0x0f 0x94 0xc0` (`sete al`)
        debug_assert_eq!(old[OPCODE_OFFSET - 1], 0x0f);
        debug_assert_eq!(old[OPCODE_OFFSET], SETNE_BYTE);
        [0x0f, SETE_BYTE, old[OPCODE_OFFSET + 1]]
    }

    pub(super) fn apply(base: usize, size: usize) -> Result<(), String> {
        for (rva, expected) in [(MESH_RVA, &MESH_OLD), (BOX_RVA, &BOX_OLD)] {
            if !bytes_match(base, size, rva, expected) {
                return Err(format!("signature mismatch at +{rva:#x}"));
            }
        }
        for (rva, expected) in [(MESH_RVA, &MESH_OLD), (BOX_RVA, &BOX_OLD)] {
            let setcc_at = base + rva + (OPCODE_OFFSET - 1);
            let old_insn = &expected[OPCODE_OFFSET - 1..OPCODE_OFFSET + 2];
            let new_insn = patched_instruction(expected);
            // SAFETY: full 13-byte context verified above; patching a single
            // 3-byte `setne al` instruction to `sete al` before any title thread runs.
            unsafe { cinder_loader::patch(setcc_at, old_insn, &new_insn) }
                .map_err(|e| format!("patch failed at +{rva:#x}: {e}"))?;
        }
        Ok(())
    }

    pub(super) fn install(base: usize, size: usize) {
        if !switch_on("CINDER_SMALL_LIGHT_OCCLUSION") {
            tracing::info!(
                "engine fixes: small-light occlusion patch disabled (CINDER_SMALL_LIGHT_OCCLUSION=0)"
            );
            return;
        }
        match apply(base, size) {
            Ok(()) => tracing::info!(
                "engine fixes: small-light occlusion mesh/box visibility fixed (CINDER_SMALL_LIGHT_OCCLUSION=0 to disable)"
            ),
            Err(why) => tracing::warn!(%why, "engine fixes: small-light occlusion patch skipped"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hair_patch_jump_and_instructions_are_exact() {
        let after_jmp = hair::BIT28_AT + 10;
        assert_eq!(hair::SET_BIT28[8], 0xeb);
        assert_eq!(after_jmp + hair::SET_BIT28[9] as usize, 0x3b_10cd);
        assert_eq!(hair::BIT28[33], 0xeb);
        assert_eq!(hair::BIT28_AT + hair::BIT28.len() + hair::BIT28[34] as usize, 0x3b_10cd);
        assert_eq!(hair::SET_BIT28[3], 0xb9);
        assert_eq!(
            u32::from_le_bytes(hair::SET_BIT28[4..8].try_into().unwrap()),
            1 << 28
        );
        // Signature mismatch leaves buffer untouched.
        let image = vec![0xccu8; 0x40_0000];
        assert!(hair::apply(image.as_ptr() as usize, image.len()).is_err());
    }

    #[test]
    fn small_light_occlusion_turns_setne_into_sete() {
        assert_eq!(
            small_light_occlusion::patched_instruction(&small_light_occlusion::MESH_OLD),
            [0x0f, 0x94, 0xc0]
        );
        assert_eq!(
            small_light_occlusion::patched_instruction(&small_light_occlusion::BOX_OLD),
            [0x0f, 0x94, 0xc0]
        );
        let image = vec![0x90u8; 0x03_0000];
        assert!(small_light_occlusion::apply(image.as_ptr() as usize, image.len()).is_err());
    }
}
