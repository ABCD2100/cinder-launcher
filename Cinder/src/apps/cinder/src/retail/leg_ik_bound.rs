// SPDX-License-Identifier: GPL-3.0-or-later
// Adapted from JaxeMaster/Jaxe PR #648 (GPL-3.0), linux/crates/jaxe-game/src/leg_ik_bound.rs.
// https://github.com/JaxeMaster/Jaxe/pull/648
//! Guard the nullable physics bound at component +0x928 in retail 1.0.2.1.
//! Use the original fallback branches when possible. A later clear between the
//! check and the load must also be harmless. This cannot validate dangling pointers.

#[derive(Clone, Copy, Debug)]
enum Kind {
    State,
    RootCheck,
    Pelvis,
    Foot10,
    Foot11,
    Root,
    Contact,
}
use Kind::*;

struct Site {
    at: usize,
    kind: Kind,
    signature: &'static [u8],
}

// Verify the branch or dependent arithmetic too, even when it stays in place.
const SITES: &[Site] = &[
    // async pelvis check
    Site {
        at: 0x202_15c5,
        kind: State,
        signature: &[
            0x48, 0x83, 0x7E, 0x08, 0x00, 0x0F, 0x84, 0x0D, 0x01, 0x00, 0x00,
        ],
    },
    // async pelvis deref
    Site {
        at: 0x202_1659,
        kind: Pelvis,
        signature: &[
            0x48, 0x8B, 0x80, 0x28, 0x09, 0x00, 0x00, 0xC4, 0xE2, 0x49, 0xAB, 0xC8, 0xC5, 0xF2,
            0x58, 0x40, 0x28,
        ],
    },
    // async foot check
    Site {
        at: 0x340_a363,
        kind: State,
        signature: &[0x48, 0x83, 0x7F, 0x08, 0x00, 0x74, 0x1C],
    },
    // async foot deref
    Site {
        at: 0x340_a482,
        kind: Foot11,
        signature: &[
            0x48, 0x8B, 0x80, 0x28, 0x09, 0x00, 0x00, 0xC5, 0x7A, 0x10, 0x58, 0x28,
        ],
    },
    // sync pelvis check
    Site {
        at: 0x00d_6243,
        kind: State,
        signature: &[0x48, 0x83, 0x7E, 0x08, 0x00, 0x74, 0x18],
    },
    // sync pelvis deref
    Site {
        at: 0x00d_644c,
        kind: Pelvis,
        signature: &[
            0x48, 0x8B, 0x80, 0x28, 0x09, 0x00, 0x00, 0xC4, 0xE2, 0x41, 0xAB, 0xC8, 0xC5, 0xF2,
            0x58, 0x40, 0x28,
        ],
    },
    // sync foot check
    Site {
        at: 0x00d_16ff,
        kind: State,
        signature: &[0x48, 0x83, 0x7F, 0x08, 0x00, 0x74, 0x19],
    },
    // sync foot deref
    Site {
        at: 0x00d_181c,
        kind: Foot10,
        signature: &[
            0x48, 0x8B, 0x80, 0x28, 0x09, 0x00, 0x00, 0xC5, 0x7A, 0x10, 0x50, 0x28,
        ],
    },
    // root helper check
    Site {
        at: 0x00c_aa2a,
        kind: RootCheck,
        signature: &[0x4D, 0x85, 0xF6, 0x0F, 0x94, 0xC1, 0x08, 0xC1, 0x75, 0x5F],
    },
    // root helper deref
    Site {
        at: 0x00c_aa76,
        kind: Root,
        signature: &[
            0x49, 0x8B, 0x86, 0x28, 0x09, 0x00, 0x00, 0xC5, 0xF8, 0x59, 0xC6, 0xC4, 0xE2, 0x79,
            0x18, 0x48, 0x28, 0xC5, 0xF8, 0x5C, 0xC9, 0xC4, 0xE3, 0x79, 0x0C, 0xF9, 0x04,
        ],
    },
    // contact z deref
    Site {
        at: 0x202_6fd2,
        kind: Contact,
        signature: &[
            0x48, 0x8B, 0x80, 0x28, 0x09, 0x00, 0x00, 0xC5, 0xC1, 0xC6, 0xC7, 0x01, 0xC5, 0xFA,
            0x58, 0x40, 0x28, 0xC4, 0xE3, 0x41, 0x21, 0xF8, 0x20,
        ],
    },
];

impl Site {
    fn displaced(&self) -> &'static [u8] {
        let len = match self.kind {
            State => 5,     // cmp only, keep JE
            RootCheck => 8, // keep JNE
            Root => 17,     // keep vsubps and vblendps
            Contact => 17,  // +0x202_70F7 also targets the following vinsertps
            _ => self.signature.len(),
        };
        &self.signature[..len]
    }

    // Every stub is a leaf. CALL/RET and loader padding preserve the condition
    // flags for the original JE/JNE. No stack operands or RIP-relative loads move.
    fn stub(&self) -> Vec<u8> {
        let old = self.displaced();
        match self.kind {
            State => {
                // RAX is dead on both edges. Load [rsi/rdi+8] once, and leave
                // ZF set for either a missing component or a missing bound.
                let modrm = if old[2] == 0x7e { 0x46 } else { 0x47 };
                vec![
                    0x48, 0x8b, modrm, 0x08, 0x48, 0x85, 0xc0, 0x74, 0x08, 0x48, 0x83, 0xb8, 0x28,
                    0x09, 0, 0, 0, 0xc3,
                ]
            }
            RootCheck => {
                // Preserve (r14 == 0 || al != 0). Only inspect the bound if
                // both original predicates passed. JNE takes the fallback.
                let mut code = old.to_vec();
                code.extend([
                    0x75, 0x0d, // jne ret
                    0x49, 0x83, 0xbe, 0x28, 0x09, 0, 0, 0, // cmp qword [r14+928h],0
                    0x0f, 0x94, 0xc1, 0x84, 0xc9, 0xc3,
                ]); // sete cl; test cl,cl; ret
                code
            }
            _ => self.deref_stub(),
        }
    }

    fn deref_stub(&self) -> Vec<u8> {
        let old = self.displaced();
        let mut code = Vec::new();
        // Component is freshly loaded in RAX except for the root helper's
        // nonvolatile R14, already checked on every path to +0x00C_AA76.
        if !matches!(self.kind, Root) {
            code.extend([0x48, 0x85, 0xc0, 0x74, 0x07]); // test rax,rax; je past load
        }
        code.extend_from_slice(&old[..7]); // mov rax,[rax or r14 + 928h]
        let (offset, missing): (usize, &[u8]) = match self.kind {
            // Keep vfmsub213ss even on a miss. Substitute its result for the sum.
            Pelvis => (12, &[0xc5, 0xf8, 0x28, 0xc1]), // vmovaps xmm0,xmm1
            Foot10 => (7, &[0xc4, 0x41, 0x28, 0x57, 0xd2]), // vxorps xmm10,xmm10,xmm10
            Foot11 => (7, &[0xc4, 0x41, 0x20, 0x57, 0xdb]), // vxorps xmm11,xmm11,xmm11
            // Preserve vmulps. Subtracting zero in the original vsubps keeps Z.
            Root => (11, &[0xc5, 0xf0, 0x57, 0xc9]), // vxorps xmm1,xmm1,xmm1
            // vshufpd copies Z into xmm0.low. If no offset exists, the untouched
            // vinsertps writes exactly those original bits back to the same lane.
            Contact => (12, &[]),
            State | RootCheck => unreachable!(),
        };
        code.extend_from_slice(&old[7..offset]);
        let read = &old[offset..];
        code.extend([0x48, 0x85, 0xc0, 0x74, (read.len() + 1) as u8]); // test rax,rax; je missing
        code.extend_from_slice(read); // original [rax+28h] operation
        code.push(0xc3);
        code.extend_from_slice(missing);
        code.push(0xc3);
        code
    }
}

/// # Safety
/// The caller has verified the retail build and exclusively owns the idle mapped image.
pub(super) unsafe fn install(base: usize, size: usize) {
    if base == 0 || base.checked_add(size).is_none() {
        return;
    }
    for site in SITES {
        // SAFETY: short-circuit before reading outside the mapped range.
        if site.at + site.signature.len() > size
            || unsafe {
                std::slice::from_raw_parts((base + site.at) as *const u8, site.signature.len())
            } != site.signature
        {
            tracing::warn!(at = site.at, "leg IK: retail signature mismatch");
            return;
        }
    }
    // Each guard is independent. Install local checks before the early fallbacks
    // so even a partial installation never relies on an earlier null check.
    for entry in [false, true] {
        for site in SITES
            .iter()
            .filter(|s| matches!(s.kind, State | RootCheck) == entry)
        {
            // SAFETY: verified complete instructions, no interior branch targets.
            // The leaf preserves live registers and returns to the original successor.
            if let Err(error) =
                unsafe { cinder_loader::call_stub(base + site.at, site.displaced(), &site.stub()) }
            {
                tracing::warn!(at = site.at, %error, "leg IK: installation stopped, earlier guards remain");
                return;
            }
        }
    }
    tracing::info!("leg IK: installed six local and five entry guards");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "needs CINDER_RETAIL_IMAGE"]
    fn retail_anchors_match() {
        let (file, info) = super::super::retail_image();
        for site in SITES {
            let at = info.rva_to_file_offset(site.at as u32).unwrap() as usize;
            assert_eq!(&file[at..at + site.signature.len()], site.signature);
        }
    }
    use iced_x86::{Decoder, DecoderOptions, Mnemonic, Register};

    #[test]
    fn entry_short_circuit_preserves_the_original_fallback_condition() {
        for site in SITES.iter().filter(|s| matches!(s.kind, State | RootCheck)) {
            let code = site.stub();
            let ops: Vec<_> = Decoder::new(64, &code, DecoderOptions::NONE)
                .into_iter()
                .collect();
            let check = ops
                .iter()
                .position(|i| i.memory_displacement64() == 0x928)
                .unwrap();
            let skip = ops[check - 1];
            assert_eq!(skip.near_branch_target(), ops.last().unwrap().ip());
            assert_eq!(ops[check].mnemonic(), Mnemonic::Cmp);
            match site.kind {
                State => {
                    assert_eq!(skip.mnemonic(), Mnemonic::Je);
                    assert_eq!(ops[check].memory_base(), Register::RAX);
                    assert_eq!(ops[check + 1].mnemonic(), Mnemonic::Ret);
                }
                RootCheck => {
                    assert_eq!(skip.mnemonic(), Mnemonic::Jne);
                    assert_eq!(ops[check].memory_base(), Register::R14);
                    assert_eq!(ops[check + 1].mnemonic(), Mnemonic::Sete);
                    assert_eq!(ops[check + 2].mnemonic(), Mnemonic::Test);
                }
                _ => unreachable!(),
            }
        }
    }

    #[test]
    fn windows_leaf_stubs_leave_branch_and_shared_insert_in_place() {
        for site in SITES {
            let old = site.displaced();
            let code = site.stub();
            assert!((5..=19).contains(&old.len()) && code.len() <= 48);
            let displaced = Decoder::new(64, old, DecoderOptions::NONE);
            for i in displaced {
                assert!(
                    !i.is_invalid() && !i.is_ip_rel_memory_operand() && !i.is_jcc_short_or_near()
                );
            }
            let instructions: Vec<_> = Decoder::new(64, &code, DecoderOptions::NONE)
                .into_iter()
                .collect();
            assert_eq!(instructions.last().unwrap().mnemonic(), Mnemonic::Ret);
            for i in &instructions {
                assert!(!i.is_invalid());
                if i.is_jcc_short_or_near() {
                    assert!(
                        instructions
                            .iter()
                            .any(|j| j.ip() == i.near_branch_target())
                    );
                }
            }
            let remaining = &site.signature[old.len()..];
            match site.kind {
                State => assert_eq!(
                    Decoder::new(64, remaining, DecoderOptions::NONE)
                        .decode()
                        .mnemonic(),
                    Mnemonic::Je
                ),
                RootCheck => assert_eq!(remaining, &[0x75, 0x5f]),
                Contact => {
                    assert_eq!(site.at + old.len(), 0x202_6fe3);
                    assert_eq!(remaining, &[0xc4, 0xe3, 0x41, 0x21, 0xf8, 0x20]);
                }
                _ => {}
            }
        }
    }

    #[test]
    fn null_bound_skips_read_and_returns_the_right_substitute() {
        for site in SITES {
            let expected = match site.kind {
                Pelvis => (Mnemonic::Vmovaps, Register::XMM0),
                Foot10 => (Mnemonic::Vxorps, Register::XMM10),
                Foot11 => (Mnemonic::Vxorps, Register::XMM11),
                Root => (Mnemonic::Vxorps, Register::XMM1),
                Contact => (Mnemonic::Ret, Register::None),
                _ => continue,
            };
            let code = site.stub();
            let ops: Vec<_> = Decoder::new(64, &code, DecoderOptions::NONE)
                .into_iter()
                .collect();
            let read = ops
                .iter()
                .position(|i| i.memory_base() == Register::RAX && i.memory_displacement64() == 0x28)
                .unwrap();
            assert_eq!(ops[read - 2].mnemonic(), Mnemonic::Test);
            assert_eq!(ops[read - 1].mnemonic(), Mnemonic::Je);
            assert_eq!(ops[read + 1].mnemonic(), Mnemonic::Ret);
            let fallback = ops[read + 2];
            assert_eq!(ops[read - 1].near_branch_target(), fallback.ip());
            assert_eq!((fallback.mnemonic(), fallback.op0_register()), expected);
        }
    }
}
