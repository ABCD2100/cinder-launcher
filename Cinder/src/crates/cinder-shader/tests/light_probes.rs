//! Adapted from Avngr001, TrustNo1/Darner #1346 (GPL-3.0-or-later).
//! Exercise both light-probe sites in 39f0e9aeb156a61c with synthetic inputs.
//! Keep this outside the translator sources so unrelated translation keys stay stable.

use cinder_shader::{
    gfx10::{self, Fields, Operand},
    ir::{self, Exit, Program, Reg},
    structure,
};

/// `emit::by_hash::Code`.
struct Code {
    len: usize,
    fnv: u64,
    from: usize,
    to: usize,
    words: &'static [u32],
    every_host: bool,
}

const DEFRAG_SCAN: &[u32] = include!("../src/emit/by_hash/defrag_scan.rs");
const CODE: &[Code] = include!("../src/emit/by_hash/code.rs");
const LEN: usize = 333_760;
const KEY: u64 = 0x8631_d364_a1b0_2e46;
// Entry, continuation, xyz, level, incoming flags and result register.
const SITES: [(usize, usize, [usize; 3], usize, usize, usize); 2] = [
    (0x23c8, 0x2a068, [14, 23, 24], 13, 27, 20),
    (0x2b358, 0x50708, [19, 20, 21], 18, 24, 17),
];

fn rule_at(from: usize) -> &'static Code {
    CODE.iter()
        .find(|r| (r.len, r.fnv, r.from) == (LEN, KEY, from))
        .unwrap()
}

// Keep absolute PCs. Jump straight to the rule and put s_endpgm at its continuation.
// A jump elsewhere encounters invalid words instead of silently falling through NOPs.
fn placed(rule: &Code, end: usize, wave64: bool) -> Program {
    assert!(rule.every_host);
    assert_eq!(rule.words.len(), 77);
    assert_eq!(rule.to, rule.from + 77 * 4);
    let mut code = vec![0xff; rule.len];
    let entry = [
        0xbe8c_1f00,
        0x800c_ff0c,
        rule.from as u32 - 4,
        0x820d_800d,
        0xbe80_200c,
    ];
    for (at, words) in [
        (0, entry.as_slice()),
        (rule.from, rule.words),
        (end, &[0xbf81_0000]),
    ] {
        for (dst, w) in code[at..].chunks_exact_mut(4).zip(words) {
            dst.copy_from_slice(&w.to_le_bytes());
        }
    }
    let decoded = gfx10::decode(&code).unwrap();
    assert_eq!(decoded.last().unwrap().offset, end);
    let body = &decoded[4..decoded.len() - 1];
    assert_eq!(body.len(), 66);
    assert!(body.iter().flat_map(|i| &i.words).eq(rule.words));
    let program = ir::build(&code, wave64, 64).unwrap();
    structure::structure(&program).unwrap();
    program
}

#[test]
fn equal_length_alone_does_not_patch_another_program() {
    use cinder_shader::native::{ComputeIo, HwStage, NativeProgram, StageIo};
    let program = NativeProgram {
        stage: HwStage::Cs,
        wave64: false,
        vgprs: 64,
        layout: vec![],
        used: vec![],
        io: StageIo::Cs(ComputeIo {
            rsrc2: 0,
            threads: [32, 1, 1],
        }),
        code: 0xbf81_0000_u32.to_le_bytes().repeat(LEN / 4),
    };
    assert_ne!(cinder_shader::emit::code_key(&program.code), KEY);
    assert_eq!(program.patched_code(), program.code);
}

fn written_registers(from: usize) -> (&'static [u8], &'static [u8]) {
    if from == 0x23c8 {
        (
            &[7, 8, 12, 13, 14, 15, 18, 19, 75, 76, 77, 78, 80, 90, 92, 93],
            &[13, 14, 20, 21, 22, 23, 27],
        )
    } else {
        (
            &[7, 8, 12, 13, 14, 15, 18, 19, 26, 27, 75, 76, 77, 78, 84, 85],
            &[17, 18, 19, 20, 21, 22],
        )
    }
}

#[test]
fn both_probe_loops_have_the_expected_register_writes() {
    use std::collections::BTreeSet;
    assert_eq!(
        CODE.iter().filter(|r| (r.len, r.fnv) == (LEN, KEY)).count(),
        2
    );
    for (from, end, ..) in SITES {
        let (scalars, vectors) = written_registers(from);
        let expected: BTreeSet<_> = scalars
            .iter()
            .copied()
            .map(Reg::S)
            .chain(vectors.iter().copied().map(Reg::V))
            .chain([Reg::Scc])
            .collect();
        for wave64 in [false, true] {
            let program = placed(rule_at(from), end, wave64);
            let writes: BTreeSet<_> = program
                .blocks
                .iter()
                .flat_map(|b| &b.insts)
                .filter(|i| (from..from + 308).contains(&i.machine.offset))
                .flat_map(|i| i.writes.iter().map(|w| w.0))
                .collect();
            assert_eq!(writes, expected);
        }
    }
}

// Execute vector instructions for every enabled lane. Scalar instructions run
// once, with v_readfirstlane_b32 sourcing the lowest set bit of EXEC.
fn walk(
    program: &Program,
    end: usize,
    lanes: &mut [[u32; 64]],
    exec: u64,
    s: &mut [u32; 106],
    size: [u32; 2],
    mut word: impl FnMut(u32) -> u32,
) {
    use Operand::*;
    assert_ne!(exec, 0);
    let first = 1_u64 << exec.trailing_zeros();
    let (mut block, mut scc) = (0, false);
    for _ in 0..128 {
        let b = &program.blocks[block];
        if b.offset == end {
            assert_eq!(b.exit, Exit::End);
            return;
        }
        for i in &b.insts {
            let mut pending = match &i.fields {
                Fields::Valu(_) if i.name() != "v_readfirstlane_b32" => exec,
                Fields::Buffer { .. } => exec,
                _ => first,
            };
            while pending != 0 {
                let v = &mut lanes[pending.trailing_zeros() as usize];
                pending &= pending - 1;
                let read = |op| match op {
                    Scalar { code, .. } => s[code as usize],
                    Vector { reg, .. } => v[reg as usize],
                    Const(n @ 128..=192) => u32::from(n - 128),
                    Const(240) => 0.5_f32.to_bits(),
                    Const(241) => (-0.5_f32).to_bits(),
                    Literal(w) => w,
                    _ => panic!("unexpected operand {op:?}"),
                };
                let (dst, value) = match &i.fields {
                    Fields::Sopp { .. } if matches!(i.name(), "s_cbranch_scc1" | "s_branch") => {
                        continue;
                    }
                    Fields::Sop { dst, src, .. } => {
                        let a = || read(src[0]);
                        let b = || read(src[1]);
                        let value = match i.name() {
                            "s_getpc_b64" => {
                                s[13] = 0;
                                i.machine.offset as u32 + 4
                            }
                            "s_add_u32" => {
                                let (sum, carry) = a().overflowing_add(b());
                                scc = carry;
                                sum
                            }
                            "s_addc_u32" => a() + b() + u32::from(scc),
                            "s_setpc_b64" => {
                                assert_eq!(
                                    (a() as usize, s[13]),
                                    (
                                        if block == 0 {
                                            program.blocks[1].offset
                                        } else {
                                            end
                                        },
                                        0
                                    )
                                );
                                continue;
                            }
                            "s_mov_b32" => a(),
                            "s_brev_b32" => a().reverse_bits(),
                            "s_mul_i32" => a().wrapping_mul(b()),
                            "s_add_i32" => a().wrapping_add(b()),
                            "s_and_b32" => a() & b(),
                            "s_or_b32" => a() | b(),
                            "s_lshr_b32" => a() >> b(),
                            "s_cmp_le_u32" => {
                                scc = a() <= b();
                                continue;
                            }
                            "s_cmp_lt_u32" => {
                                scc = a() < b();
                                continue;
                            }
                            "s_cmp_lt_i32" => {
                                scc = (a() as i32) < b() as i32;
                                continue;
                            }
                            "s_cmp_eq_u32" => {
                                scc = a() == b();
                                continue;
                            }
                            name => panic!("{name}"),
                        };
                        (dst.unwrap(), value)
                    }
                    Fields::Valu(op) => {
                        assert_eq!((op.abs, op.neg, op.omod, op.clamp), (0, 0, 0, false));
                        let x = read(op.src[0]);
                        let f = |n: usize| f32::from_bits(read(op.src[n]));
                        (
                            op.dst.unwrap(),
                            match i.name() {
                                "v_fma_f32" => f(0).mul_add(f(1), f(2)).to_bits(),
                                "v_cvt_f32_u32" => (x as f32).to_bits(),
                                "v_cvt_u32_f32" => f(0) as u32,
                                "v_cvt_i32_f32" => f(0) as i32 as u32,
                                "v_readfirstlane_b32" | "v_mov_b32" => x,
                                name => panic!("{name}"),
                            },
                        )
                    }
                    Fields::Smem {
                        data: Some(dst),
                        base,
                        offset,
                        soffset:
                            Scalar {
                                code: gfx10::NULL, ..
                            },
                        ..
                    } => match i.name() {
                        "s_load_dwordx4" => {
                            assert_eq!(*base, Scalar { code: 4, dwords: 2 });
                            (*dst, *offset as u32)
                        }
                        "s_buffer_load_dwordx2" => {
                            assert_eq!((read(*base), *offset), (0x380, 0x408));
                            let Scalar { code, dwords: 2 } = *dst else {
                                panic!()
                            };
                            s[code as usize + 1] = size[1];
                            (*dst, size[0])
                        }
                        name => panic!("{name}"),
                    },
                    Fields::Buffer {
                        data: Some(dst),
                        addr,
                        rsrc,
                        soffset,
                        offset: 0,
                        idxen: true,
                        offen: false,
                        ..
                    } => {
                        assert_eq!(
                            (i.name(), read(*rsrc), read(*soffset)),
                            ("buffer_load_format_x", 0x640, 0)
                        );
                        (*dst, word(read(*addr)))
                    }
                    _ => panic!("{i:?}"),
                };
                match dst {
                    Scalar { code, .. } => s[code as usize] = value,
                    Vector { reg, .. } => v[reg as usize] = value,
                    _ => panic!("{dst:?}"),
                }
            }
        }
        block = match b.exit {
            Exit::Jump(to) => to,
            Exit::Branch { taken, not_taken } => {
                if scc {
                    taken
                } else {
                    not_taken
                }
            }
            _ => panic!("unexpected exit"),
        };
    }
    panic!("loop did not reach its continuation");
}

#[test]
fn a_light_probe_asks_all_eight_cells_about_it() {
    let (wide, high) = (8, 4);
    for (from, end, point, level, flags, out) in SITES {
        for wave64 in [false, true] {
            let code = placed(rule_at(from), end, wave64);
            // Both outside faces, the edge and the interior, on and between cell boundaries.
            for (cell, within) in
                (0..128).map(|n| ([n % 4, n / 4 % 4, n / 16 % 4], [0.25, 0.0][n / 64]))
            {
                let cell: [i32; 3] = std::array::from_fn(|k| {
                    [-1, 1, [wide, wide, high][k] - 1, [wide, wide, high][k]][cell[k]]
                });
                // (Towards zero: only what is a whole one below lies outside.)
                let at = |k: usize| cell[k] as f32 + if cell[k] < 0 { -within } else { within };
                for used in 0..256u32 {
                    let near = |n: i32| {
                        [
                            cell[0] + (n & 1),
                            cell[1] + (n >> 1 & 1),
                            cell[2] + (n >> 2),
                        ]
                    };
                    let index =
                        |[x, y, z]: [i32; 3]| (((2 * wide + x) * wide + y) * high + z) as u32;
                    let inside = |[x, y, z]: [i32; 3]| {
                        (0..wide).contains(&x) && (0..wide).contains(&y) && (0..high).contains(&z)
                    };
                    for incoming in [0x41_u32, 0x49, 0x8123_4567, 0x8123_456f] {
                        let mut expected = (0..8).filter(|&n| inside(near(n)));
                        let mut found = false;
                        let mut word = |i: u32| {
                            assert!(!found, "a free cell must stop the search");
                            let n = expected.next().expect("only in-bounds cells");
                            assert_eq!(index(near(n)), i);
                            found = used >> n & 1 == 0;
                            0x5000_0123 | (used >> n & 1) << 29
                        };
                        let (mut v, mut s) = ([0; 64], [0; 106]);
                        for (k, size) in [wide, wide, high].into_iter().enumerate() {
                            v[point[k]] = ((at(k) + 0.5) / size as f32 * 2.0 - 1.0).to_bits();
                        }
                        (v[level], s[flags]) = (2, incoming);
                        walk(
                            &code,
                            end,
                            std::slice::from_mut(&mut v),
                            1,
                            &mut s,
                            [wide as u32, high as u32],
                            &mut word,
                        );
                        let free = (0..8).any(|n| inside(near(n)) && used >> n & 1 == 0);
                        assert_eq!(found, free);
                        assert!(found || expected.next().is_none());
                        assert_eq!(
                            v[out],
                            incoming | (u32::from(free) << 3),
                            "{from:#x}: wave64={wave64}, {cell:?} and {within}, {used:#x}, {incoming:#x}"
                        );
                        assert_eq!(s[flags], incoming);
                    }
                }
            }
        }
    }
}

#[test]
fn first_active_lane_supplies_the_probe_for_the_whole_wave() {
    // In an 8 x 8 x 4 grid, level 1 at (1, 1, 0) has eight occupied neighbours.
    // Level 2 at (5, 4, 2) hits a free cell on the first read.
    let occupied = [292, 324, 296, 328, 293, 325, 297, 329];
    let free_cell = 690;
    for (from, end, point, level, flags, out) in SITES {
        let (scalar_writes, vector_writes) = written_registers(from);
        for (width, first) in [(32, 5), (64, 37)] {
            let code = placed(rule_at(from), end, width == 64);
            let exec = (1_u64 << first) | (1_u64 << (width - 1));
            for free in [true, false] {
                let mut lanes = vec![[0xa5a5_a5a5; 64]; width];
                for (lane, v) in lanes.iter_mut().enumerate() {
                    // Lane zero and the later enabled lane disagree with the first.
                    let probe = if (lane == first) == free {
                        [2, 5, 4, 2]
                    } else {
                        [1, 1, 1, 0]
                    };
                    v[level] = probe[0];
                    for (k, size) in [8.0, 8.0, 4.0].into_iter().enumerate() {
                        v[point[k]] = ((probe[k + 1] as f32 + 0.5) / size * 2.0 - 1.0).to_bits();
                    }
                }
                let incoming = 0x8123_4567;
                let mut s = [0x5555_5555; 106];
                s[flags] = incoming;
                let original_s = s;
                let original_v = lanes.clone();
                let mut loads = Vec::new();
                walk(&code, end, &mut lanes, exec, &mut s, [8, 4], |i| {
                    loads.push(i);
                    u32::from(i != free_cell) << 29
                });

                // Both active lanes must load the same scalar address at each step.
                let cells: &[u32] = if free { &[free_cell] } else { &occupied };
                assert_eq!(
                    loads,
                    cells.iter().flat_map(|&i| [i; 2]).collect::<Vec<_>>()
                );
                assert_eq!((s[12], s[13]), (end as u32, 0));
                assert_eq!(s[flags], incoming);
                for (reg, value) in s.iter().enumerate() {
                    if !scalar_writes.contains(&(reg as u8)) {
                        assert_eq!(*value, original_s[reg], "s{reg}");
                    }
                }
                for (lane, v) in lanes.iter().enumerate() {
                    if lane != first && lane != width - 1 {
                        assert_eq!(*v, original_v[lane], "inactive lane {lane}");
                        continue;
                    }
                    assert_eq!(v[out], incoming | (u32::from(free) << 3), "lane {lane}");
                    for (reg, value) in v.iter().enumerate() {
                        if !vector_writes.contains(&(reg as u8)) {
                            assert_eq!(*value, original_v[lane][reg], "lane {lane}, v{reg}");
                        }
                    }
                }
            }
        }
    }
}
