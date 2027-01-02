//! Clean-up of a finished module before it is written: the lowering emits
//! one instruction after another as the console code names them, and
//! nothing stands between it and the driver's compiler. Every pass here is
//! exact: the module computes the same values and has the same effects for
//! every input.
//!
//! - [`DEAD`]: instructions without an effect whose result nothing reads
//!   are left out (the lowering computes every dword of every register a
//!   console instruction writes; a guarded write reads the register's old
//!   value whether anything reads the new one or not).
//! - [`FOLD`]: integer arithmetic on constants is done here, and identities
//!   (`x + 0`, `x & -1`, a select between a value and itself, a cast there
//!   and back, a join of one value) give their operand. Float arithmetic is
//!   left alone: `x + 0.0` and `x * 1.0` are not `x` for every `x`.
//! - [`REUSE`]: an instruction without an effect whose operands are those
//!   of an earlier one that every path to it has run gives that one's
//!   result (a descriptor handle made again in each block, an index clamped
//!   again, a register read as a float again).
//! - [`FACTS`]: in the blocks only one side of a branch leads to, the
//!   branch's condition is that side's constant, and so is what the
//!   condition was made of (both terms of an `and` that held, the opposite
//!   comparison). The lowering branches on a lane's condition and then
//!   guards each instruction behind the branch with the same condition.
//! - [`LOADS`]: within a block, a read of the same place as an earlier read
//!   gives that one's result while no store, atomic, barrier or other call
//!   with an effect stands between them (another thread's unsynchronised
//!   store may fall between any two reads or before both: the title's code
//!   cannot tell which).
//! - [`FIXED`]: a read of a buffer the program cannot change gives the
//!   result of the same read in a block above it (one every path to it has
//!   run), as a value without an effect does: in a program that stores to
//!   no buffer, every buffer read; in any program, the reads of the host's
//!   own tables (the lists of view slots, the views' shifts and strides).
//!   The handles and bounds made from a slot so read are then one value
//!   for [`REUSE`]. A read whose first place is inside a branch or a loop
//!   stays there. Not by the view's kind alone: a program can hold a
//!   writable view of memory its read-only views lie in (one of the whole
//!   graphics heap, where its constants are).
//!
//! Which passes run is `emit::shader_opt()` (`CINDER_SHADER_OPT`), part of
//! the translation and so of the shader cache's key.

mod values;

use std::hash::{Hash, Hasher};

use super::{
    Attr, Bin, Cast, Const, Func, FxHashMap, FxHasher, Inst, MdDef, Module, Op, Term, Ty, TypeDef,
    V, PACKED_HALF_STEPS, for_each_operand, pred, successors,
};
use crate::emit::shader::{ROOT_CBV_SPACE, SLOT_SHIFTS, SLOT_STRIDES, SLOT_TABLES};

/// Dead-code elimination.
pub const DEAD: u32 = 1;
/// Constants folded, identities removed.
pub const FOLD: u32 = 2;
/// One instruction for one value.
pub const REUSE: u32 = 4;
/// What a branch taken says about its condition.
pub const FACTS: u32 = 8;
/// One read for one place within a block, while nothing is stored.
pub const LOADS: u32 = 16;
/// One read for one place of a buffer the program cannot change, over the
/// blocks above it.
pub const FIXED: u32 = 64;
/// Not a pass over the module: the lowering of a first-lane read in a
/// wave64 program run as two host waves skips the exchange that asks which
/// half has a lane where every lane is in EXEC (`lower.rs`,
/// `v_readfirstlane_b32`).
pub const FIRST: u32 = 32;
/// The passes over the module.
pub const MODULE: u32 = DEAD | FOLD | REUSE | FACTS | LOADS | FIXED;
/// Every pass.
pub const ALL: u32 = MODULE | FIRST;

/// Static IEEE-754 properties of an `f32` SSA value for bit-exact
/// `v_mul_legacy_f32` select folding.
#[derive(Clone, Copy, Default)]
struct FloatNonNeg {
    /// `Some(e)` proves the value is strictly finite (never `±Inf` or `NaN`)
    /// with `|v| <= 2^e`.
    bound: Option<f32>,
    /// Proves the IEEE-754 sign bit is `0` for every non-NaN outcome (never
    /// `-0.0`, never negative, and never a negative subnormal that flushes to
    /// `-0.0` under FTZ).
    nonneg_zero: bool,
    /// Proves the value is finite in `[0, 1]`, allowing either sign of zero.
    /// This suffices for `1 - v`, but not for dropping a zero guard on `v`.
    unit_interval: bool,
}

/// A bounded proof over one SSA root. Reserve the conservative answer
/// before descending so a back edge cannot prove its own premise. Entries
/// live only for this walk: simplification can change an instruction in place.
struct ProofMemo<T, const N: usize> {
    entries: [(u32, T); N],
    len: usize,
}

impl<T: Copy + Default, const N: usize> ProofMemo<T, N> {
    fn new() -> Self {
        Self { entries: [(0, T::default()); N], len: 0 }
    }

    fn prove(&mut self, id: u32, visit: impl FnOnce(&mut Self) -> T) -> T {
        if let Some((_, answer)) = self.entries[..self.len].iter().find(|(i, _)| *i == id) {
            return *answer;
        }
        let slot = self.len;
        if slot == N {
            return T::default();
        }
        self.entries[slot].0 = id;
        self.len += 1;
        let answer = visit(self);
        self.entries[slot].1 = answer;
        answer
    }
}

/// [`Module::heap_index_kinds`]: the index of a heap handle that is not marked non-uniform.
const UNIFORM_INDEX: u8 = 1;
/// [`Module::heap_index_kinds`]: the index of a heap handle marked non-uniform.
const NON_UNIFORM_INDEX: u8 = 2;

/// What the instructions a module writes use, of the features a shader
/// declares by flag (the validator's "flags must match usage").
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Usage {
    /// A wave or quad operation.
    pub wave_ops: bool,
    /// A 64-bit integer, as a result or an operand.
    pub int64: bool,
    /// A typed load of several components from a UAV.
    pub typed_uav_loads: bool,
    /// A handle from the view heap.
    pub heap_views: bool,
    /// A handle from the sampler heap.
    pub heap_samplers: bool,
    /// A 64-bit atomic.
    pub atomic64: bool,
    /// A native 16-bit type (`half` or `i16`), as a result or an operand.
    pub native_16bit: bool,
}

const EMPTY_SLOT: u32 = u32::MAX;

/// Result of looking up (and inserting on miss) an instruction in [`InstSet`].
#[derive(Debug)]
enum Lookup {
    /// Identical earlier instruction already present in the set.
    Hit(V),
    /// Newly inserted with this hash (pass `(hash, inst_idx)` to [`InstSet::remove`]).
    Inserted(u64),
    /// Instruction kind is not value-numbered (Phi, Store, AtomicRmw, CmpXchg).
    Unkeyable,
}

/// Open-addressed hash set of instruction indices (`u32`) keyed by structural
/// value-numbering equality over `insts` and `types`, with backward-shift
/// deletion (zero tombstones, zero `Key`/`Vec<V>` heap allocations).
#[derive(Default)]
struct InstSet {
    slots: Vec<(u64, u32)>,
    len: usize,
}

#[derive(Clone, Copy)]
struct KeyCtx<'a> {
    insts: &'a [Inst],
    types: &'a [TypeDef],
    funcs: &'a [Func],
    consts: &'a [(Ty, Const)],
    fast_fp: bool,
}

#[inline]
fn call_commutes(ctx: &KeyCtx<'_>, f: u32, args: &[V]) -> bool {
    if !ctx.fast_fp {
        return false;
    }
    let Some(&V::Const(op_c)) = args.first() else {
        return false;
    };
    let Const::Int(op) = ctx.consts[op_c as usize].1 else {
        return false;
    };
    let name = ctx.funcs[f as usize].name.as_str();
    (name == "dx.op.binary.f32" && args.len() == 3 && matches!(op, 35 | 36))
        || (name == "dx.op.tertiary.f32" && args.len() == 4 && op == 46)
}

#[inline]
fn inst_key_hash(ctx: &KeyCtx<'_>, i: u32) -> Option<u64> {
    let inst = &ctx.insts[i as usize];
    let mut h = FxHasher::default();
    match &inst.op {
        Op::Bin(op, a, b) => {
            // Integer sums, products and bit operations whichever way round;
            // float ones commute when fast_fp is enabled.
            let commutes = matches!(op, Bin::Add | Bin::Mul | Bin::And | Bin::Or | Bin::Xor)
                && (matches!(ctx.types[inst.ty.0 as usize], TypeDef::Int(_))
                    || (ctx.fast_fp && matches!(ctx.types[inst.ty.0 as usize], TypeDef::Float)));
            let (a, b) = if commutes && b < a { (*b, *a) } else { (*a, *b) };
            h.add(0);
            h.add(u64::from(*op as u8));
            a.hash(&mut h);
            b.hash(&mut h);
        }
        Op::Cast(op, v) => {
            h.add(1);
            h.add(u64::from(*op as u8));
            h.add(u64::from(inst.ty.0));
            v.hash(&mut h);
        }
        Op::Cmp(p, a, b) => {
            h.add(2);
            h.add(u64::from(*p));
            a.hash(&mut h);
            b.hash(&mut h);
        }
        Op::Select(c, t, f) => {
            h.add(3);
            c.hash(&mut h);
            t.hash(&mut h);
            f.hash(&mut h);
        }
        Op::Extract(a, n) => {
            h.add(4);
            a.hash(&mut h);
            h.add(u64::from(*n));
        }
        Op::Call(f, args) => {
            h.add(5);
            h.add(u64::from(*f));
            h.add(args.len() as u64);
            if call_commutes(ctx, *f, args) {
                args[0].hash(&mut h);
                let (x, y) = if args[2] < args[1] {
                    (args[2], args[1])
                } else {
                    (args[1], args[2])
                };
                x.hash(&mut h);
                y.hash(&mut h);
                for a in &args[3..] {
                    a.hash(&mut h);
                }
            } else {
                for a in args {
                    a.hash(&mut h);
                }
            }
        }
        Op::Gep(ty, p, idx) => {
            h.add(6);
            h.add(u64::from(ty.0));
            p.hash(&mut h);
            h.add(idx.len() as u64);
            for x in idx {
                x.hash(&mut h);
            }
        }
        Op::Load(p) => {
            h.add(7);
            p.hash(&mut h);
        }
        _ => return None,
    }
    Some(h.finish())
}

#[inline]
fn inst_key_eq(ctx: &KeyCtx<'_>, a_idx: u32, b_idx: u32) -> bool {
    let ia = &ctx.insts[a_idx as usize];
    let ib = &ctx.insts[b_idx as usize];
    match (&ia.op, &ib.op) {
        (Op::Bin(op1, x1, y1), Op::Bin(op2, x2, y2)) => {
            if op1 != op2 {
                return false;
            }
            let c1 = matches!(op1, Bin::Add | Bin::Mul | Bin::And | Bin::Or | Bin::Xor)
                && (matches!(ctx.types[ia.ty.0 as usize], TypeDef::Int(_))
                    || (ctx.fast_fp && matches!(ctx.types[ia.ty.0 as usize], TypeDef::Float)));
            let c2 = matches!(op2, Bin::Add | Bin::Mul | Bin::And | Bin::Or | Bin::Xor)
                && (matches!(ctx.types[ib.ty.0 as usize], TypeDef::Int(_))
                    || (ctx.fast_fp && matches!(ctx.types[ib.ty.0 as usize], TypeDef::Float)));
            let (x1, y1) = if c1 && y1 < x1 { (*y1, *x1) } else { (*x1, *y1) };
            let (x2, y2) = if c2 && y2 < x2 { (*y2, *x2) } else { (*x2, *y2) };
            x1 == x2 && y1 == y2
        }
        (Op::Cast(op1, v1), Op::Cast(op2, v2)) => op1 == op2 && ia.ty == ib.ty && v1 == v2,
        (Op::Cmp(p1, x1, y1), Op::Cmp(p2, x2, y2)) => p1 == p2 && x1 == x2 && y1 == y2,
        (Op::Select(c1, t1, f1), Op::Select(c2, t2, f2)) => c1 == c2 && t1 == t2 && f1 == f2,
        (Op::Extract(x1, n1), Op::Extract(x2, n2)) => x1 == x2 && n1 == n2,
        (Op::Call(f1, args1), Op::Call(f2, args2)) => {
            if f1 != f2 || args1.len() != args2.len() {
                return false;
            }
            if call_commutes(ctx, *f1, args1) {
                let (a1, b1) = if args1[2] < args1[1] {
                    (args1[2], args1[1])
                } else {
                    (args1[1], args1[2])
                };
                let (a2, b2) = if args2[2] < args2[1] {
                    (args2[2], args2[1])
                } else {
                    (args2[1], args2[2])
                };
                args1[0] == args2[0] && a1 == a2 && b1 == b2 && args1[3..] == args2[3..]
            } else {
                args1 == args2
            }
        }
        (Op::Gep(ty1, p1, idx1), Op::Gep(ty2, p2, idx2)) => {
            ty1 == ty2 && p1 == p2 && idx1 == idx2
        }
        (Op::Load(p1), Op::Load(p2)) => p1 == p2,
        _ => false,
    }
}

impl InstSet {
    fn grow(&mut self) {
        let new_cap = (self.slots.len() * 2).max(16);
        let mask = new_cap - 1;
        let mut next = vec![(0u64, EMPTY_SLOT); new_cap];
        for &(h, cur) in &self.slots {
            if cur == EMPTY_SLOT {
                continue;
            }
            let mut idx = (h as usize) & mask;
            while next[idx].1 != EMPTY_SLOT {
                idx = (idx + 1) & mask;
            }
            next[idx] = (h, cur);
        }
        self.slots = next;
    }

    fn get_or_insert(&mut self, ctx: &KeyCtx<'_>, i: u32) -> Lookup {
        let Some(hash) = inst_key_hash(ctx, i) else {
            return Lookup::Unkeyable;
        };
        if !self.slots.is_empty() {
            let mask = self.slots.len() - 1;
            let mut idx = (hash as usize) & mask;
            loop {
                let (h, cur) = self.slots[idx];
                if cur == EMPTY_SLOT {
                    if (self.len + 1) * 10 < self.slots.len() * 7 {
                        self.slots[idx] = (hash, i);
                        self.len += 1;
                        return Lookup::Inserted(hash);
                    }
                    break;
                }
                if h == hash && inst_key_eq(ctx, cur, i) {
                    return Lookup::Hit(V::Inst(cur));
                }
                idx = (idx + 1) & mask;
            }
        }
        self.grow();
        let mask = self.slots.len() - 1;
        let mut idx = (hash as usize) & mask;
        while self.slots[idx].1 != EMPTY_SLOT {
            idx = (idx + 1) & mask;
        }
        self.slots[idx] = (hash, i);
        self.len += 1;
        Lookup::Inserted(hash)
    }

    fn remove(&mut self, hash: u64, i: u32) {
        if self.slots.is_empty() {
            return;
        }
        let mask = self.slots.len() - 1;
        let mut idx = (hash as usize) & mask;
        loop {
            let cur = self.slots[idx].1;
            debug_assert_ne!(cur, EMPTY_SLOT, "InstSet::remove of absent entry");
            if cur == EMPTY_SLOT {
                return;
            }
            if cur == i {
                break;
            }
            idx = (idx + 1) & mask;
        }
        let mut hole = idx;
        let mut next = (hole + 1) & mask;
        loop {
            let (h, cur) = self.slots[next];
            if cur == EMPTY_SLOT {
                break;
            }
            let ideal = (h as usize) & mask;
            let dist_hole = hole.wrapping_sub(ideal) & mask;
            let dist_next = next.wrapping_sub(ideal) & mask;
            if dist_hole < dist_next {
                self.slots[hole] = (h, cur);
                hole = next;
            }
            next = (next + 1) & mask;
        }
        self.slots[hole] = (0, EMPTY_SLOT);
        self.len -= 1;
    }

    #[inline]
    fn clear(&mut self) {
        if self.len > 0 {
            self.slots.fill((0, EMPTY_SLOT));
            self.len = 0;
        }
    }
}

/// Precomputed per-function flags for [`Module::merge`]'s [`FIXED`] pass so
/// instruction loops compare integer IDs instead of matching `dx.op.` strings.
struct FixedFuncs {
    buf_load: Vec<bool>,
    annotate: Option<u32>,
    binding: Option<u32>,
}

/// Precomputed per-function category for [`Module::usage`].
#[derive(Clone, Copy)]
enum UsageCall {
    Other,
    Wave,
    Heap,
    Atomic64,
    TypedLoad,
}

/// The blocks reached from the entry, each after the blocks that dominate
/// it, and each block's children in the dominator tree.
struct Tree {
    idom: Vec<usize>,
    order: Vec<usize>,
    children: Vec<Vec<usize>>,
    /// Per block: the reached blocks that branch to it, once per edge.
    preds: Vec<Vec<usize>>,
}

/// The comparison that holds exactly when `p` does not (floats 0-15,
/// integers 32-41).
fn opposite(p: u8) -> u8 {
    match p {
        0..=15 => 15 - p,
        pred::EQ => pred::NE,
        pred::NE => pred::EQ,
        pred::IUGT => pred::IULE,
        pred::IULE => pred::IUGT,
        pred::IUGE => pred::IULT,
        pred::IULT => pred::IUGE,
        pred::SGT => pred::SLE,
        pred::SLE => pred::SGT,
        pred::SGE => pred::SLT,
        _ => pred::SGE,
    }
}

/// What holds in the block being walked: values that are a known bit there
/// (direct-indexed by instruction ID: `0 = unknown, 1 = false, 2 = true`), and
/// comparisons (by their operands) with a known outcome, backed by flat undo
/// stacks to avoid per-block heap allocations during the dominator-tree walk.
struct Facts {
    bits: Vec<u8>,
    bits_undo: Vec<u32>,
    compares: FxHashMap<(u8, V, V), bool>,
    compares_undo: Vec<(u8, V, V)>,
}

impl Facts {
    fn new(num_insts: usize) -> Self {
        Self {
            bits: vec![0; num_insts],
            bits_undo: Vec::new(),
            compares: FxHashMap::default(),
            compares_undo: Vec::new(),
        }
    }
}

fn mask(bits: u32) -> u64 {
    if bits >= 64 { !0 } else { (1 << bits) - 1 }
}

/// `x` of `bits` bits as a signed number.
fn signed(bits: u32, x: u64) -> i64 {
    if bits < 64 && x >> (bits - 1) & 1 != 0 {
        (x | !mask(bits)) as i64
    } else {
        x as i64
    }
}

/// What `v` stands for after the replacements so far.
fn resolve(repl: &[Option<V>], mut v: V) -> V {
    while let V::Inst(i) = v {
        match repl[i as usize] {
            Some(r) => v = r,
            None => break,
        }
    }
    v
}

/// Replaces every value `op` reads by `f` of it.
fn map_operands(op: &mut Op, mut f: impl FnMut(V) -> V) {
    match op {
        Op::Bin(_, a, b) | Op::Cmp(_, a, b) | Op::Store(a, b) | Op::AtomicRmw(_, a, b) => {
            *a = f(*a);
            *b = f(*b);
        }
        Op::Cast(_, v) | Op::Extract(v, _) | Op::Load(v) => *v = f(*v),
        Op::Select(a, b, c) | Op::CmpXchg(a, b, c) => {
            *a = f(*a);
            *b = f(*b);
            *c = f(*c);
        }
        Op::Call(_, args) => args.iter_mut().for_each(|a| *a = f(*a)),
        Op::Phi(inc) => inc.iter_mut().for_each(|x| x.0 = f(x.0)),
        Op::Gep(_, p, idx) => {
            *p = f(*p);
            idx.iter_mut().for_each(|i| *i = f(*i));
        }
    }
}

/// What a call does besides returning its result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Effect {
    /// Nothing, and the result depends on the arguments alone for the whole
    /// run of the shader (arithmetic, handles, inputs, constant buffers,
    /// resource sizes).
    Pure,
    /// Nothing, but the result depends on memory a store may change
    /// (buffer and texture reads).
    Reads,
    /// Nothing, but the result depends on which lanes run the instruction
    /// (wave and quad operations).
    Lanes,
    /// Stores, atomics, barriers, outputs, discards: always kept.
    Writes,
}

pub(super) fn effect(f: &Func) -> Effect {
    let name = f.name.strip_prefix("dx.op.").unwrap_or(&f.name);
    match f.attr {
        Some(Attr::ReadNone) => Effect::Pure,
        // A shader cannot write a constant buffer, resize a resource or
        // change its lane's number.
        Some(Attr::ReadOnly)
            if name.starts_with("cbufferLoadLegacy")
                || name.starts_with("getDimensions")
                || name == "waveGetLaneIndex" =>
        {
            Effect::Pure
        }
        Some(Attr::ReadOnly) if name.starts_with("wave") => Effect::Lanes,
        Some(Attr::ReadOnly) => Effect::Reads,
        // Declared with the attribute of calls that have effects, and have
        // none: they read the other lanes' values.
        _ if name.starts_with("wave") || name.starts_with("quad") => Effect::Lanes,
        _ => Effect::Writes,
    }
}

/// Decodes IEEE-754 binary16 bits into `f32` (preserving Inf/NaN classification).
pub(crate) fn f16_to_f32(bits: u16) -> f32 {
    let sign = u32::from(bits & 0x8000) << 16;
    let exp = u32::from((bits >> 10) & 0x1F);
    let mant = u32::from(bits & 0x03FF);
    let out = if exp == 0 {
        if mant == 0 {
            sign
        } else {
            let shift = mant.leading_zeros() - 21;
            let e = 127 - 14 - shift;
            let m = (mant << (shift + 13)) & 0x7F_FFFF;
            sign | (e << 23) | m
        }
    } else if exp == 0x1F {
        sign | 0x7F80_0000 | (mant << 13) | u32::from(mant != 0)
    } else {
        sign | ((exp + 112) << 23) | (mant << 13)
    };
    f32::from_bits(out)
}

impl Module {
    /// Re-wraps or folds native `half` `Add`/`Sub`/`Mul` and `tertiary.f16` FMad
    /// instructions when folding/constant-propagation turns an operand into `±0.0h`
    /// after lowering.
    fn guard_folded_half_zeros(&mut self) -> bool {
        if !self.types.iter().any(|t| matches!(t, TypeDef::Half)) {
            return false;
        }
        enum HalfZeroCand {
            Bin {
                op: Bin,
                zero_bits: u16,
                other: V,
                expect_neg_other: u16,
            },
            Fma {
                a: V,
                b: V,
                c: V,
            },
        }
        let const_half = |m: &Self, v: V| m.half_k(v);
        let half_zero_op = |m: &Self, id: u32| -> Option<HalfZeroCand> {
            let inst = &m.insts[id as usize];
            if !matches!(m.types[inst.ty.0 as usize], TypeDef::Half) {
                return None;
            }
            match &inst.op {
                Op::Bin(op @ (Bin::Add | Bin::Sub | Bin::Mul), a, b) => {
                    let (op, a, b) = (*op, *a, *b);
                    let ka = const_half(m, a).filter(|k| (k & 0x7FFF) == 0);
                    let kb = const_half(m, b).filter(|k| (k & 0x7FFF) == 0);
                    match (op, ka, kb) {
                        (Bin::Mul, Some(k), _) => Some(HalfZeroCand::Bin { op, zero_bits: k, other: b, expect_neg_other: 0 }),
                        (Bin::Mul, None, Some(k)) => Some(HalfZeroCand::Bin { op, zero_bits: k, other: a, expect_neg_other: 0 }),
                        (Bin::Add, Some(k), _) => Some(HalfZeroCand::Bin { op, zero_bits: k, other: b, expect_neg_other: 0x8000 }),
                        (Bin::Add, None, Some(k)) => Some(HalfZeroCand::Bin { op, zero_bits: k, other: a, expect_neg_other: 0x8000 }),
                        (Bin::Sub, Some(k), _) => Some(HalfZeroCand::Bin { op, zero_bits: k, other: b, expect_neg_other: 0x0000 }),
                        (Bin::Sub, None, Some(k)) => Some(HalfZeroCand::Bin {
                            op,
                            zero_bits: k ^ 0x8000,
                            other: a,
                            expect_neg_other: 0x8000,
                        }),
                        _ => None,
                    }
                }
                Op::Call(f, args)
                    if m.funcs[*f as usize].name == "dx.op.tertiary.f16"
                        && args.len() == 4
                        && m.int_value(args[0]) == Some(46) =>
                {
                    let (a, b, c) = (args[1], args[2], args[3]);
                    let has_zero = [a, b, c]
                        .into_iter()
                        .any(|v| const_half(m, v).is_some_and(|k| (k & 0x7FFF) == 0));
                    has_zero.then_some(HalfZeroCand::Fma { a, b, c })
                }
                _ => None,
            }
        };

        let mut candidates: FxHashMap<u32, HalfZeroCand> = FxHashMap::default();
        for blk in &self.blocks {
            for &id in &blk.body {
                if let Some(info) = half_zero_op(self, id) {
                    candidates.insert(id, info);
                }
            }
        }
        if candidates.is_empty() {
            return false;
        }

        let strip_bitcast = |m: &Self, mut v: V| -> V {
            while let V::Inst(i) = v {
                if let Op::Cast(Cast::Bitcast, inner) = m.insts[i as usize].op {
                    v = inner;
                } else {
                    break;
                }
            }
            v
        };
        let is_half_zero_select = |m: &Self, user_id: u32, raw_id: u32, other: V| -> bool {
            let Op::Select(cond, _, f) = m.insts[user_id as usize].op else {
                return false;
            };
            if f != V::Inst(raw_id) {
                return false;
            }
            let V::Inst(ci) = cond else {
                return false;
            };
            let Op::Cmp(pred::EQ, x, y) = m.insts[ci as usize].op else {
                return false;
            };
            let tested = if m.int_k(y) == Some((16, 0)) {
                x
            } else if m.int_k(x) == Some((16, 0)) {
                y
            } else {
                return false;
            };
            let target = strip_bitcast(m, other);
            if strip_bitcast(m, tested) == target {
                return true;
            }
            if let V::Inst(ai) = tested
                && let Op::Bin(Bin::And, a0, a1) = m.insts[ai as usize].op
            {
                let unwrapped = if m.int_k(a1) == Some((16, 0x7FFF)) {
                    Some(a0)
                } else if m.int_k(a0) == Some((16, 0x7FFF)) {
                    Some(a1)
                } else {
                    None
                };
                if let Some(u) = unwrapped {
                    return strip_bitcast(m, u) == target;
                }
            }
            false
        };

        let mut unguarded_use: FxHashMap<u32, bool> = FxHashMap::default();
        let mut guard_selects: std::collections::HashSet<u32> = std::collections::HashSet::new();
        for blk in &self.blocks {
            for &user_id in blk.phis.iter().chain(&blk.body) {
                for_each_operand(&self.insts[user_id as usize].op, |v| {
                    if let V::Inst(target) = v
                        && let Some(cand) = candidates.get(&target)
                    {
                        match *cand {
                            HalfZeroCand::Bin { other, .. } => {
                                if is_half_zero_select(self, user_id, target, other) {
                                    guard_selects.insert(user_id);
                                } else {
                                    unguarded_use.insert(target, true);
                                }
                            }
                            HalfZeroCand::Fma { .. } => {
                                unguarded_use.insert(target, true);
                            }
                        }
                    }
                });
            }
            if let Some(term) = blk.term {
                let mut check = |v: V| {
                    if let V::Inst(target) = v
                        && candidates.contains_key(&target)
                    {
                        unguarded_use.insert(target, true);
                    }
                };
                match term {
                    Term::CondBr(c, _, _) => check(c),
                    Term::Ret | Term::Br(_) => {}
                }
            }
        }

        let mut repl: FxHashMap<u32, V> = FxHashMap::default();
        for b in 0..self.blocks.len() {
            let body = std::mem::take(&mut self.blocks[b].body);
            for id in body {
                self.blocks[b].body.push(id);
                let Some(cand) = candidates.get(&id) else {
                    continue;
                };
                if !unguarded_use.get(&id).copied().unwrap_or(false) {
                    continue;
                }
                let replacement = match *cand {
                    HalfZeroCand::Bin {
                        op,
                        zero_bits,
                        other,
                        expect_neg_other,
                    } => {
                        if op == Bin::Mul {
                            if let Some(ob) = const_half(self, other) {
                                self.f16(Self::fold_half_mul_zero(zero_bits, ob))
                            } else {
                                self.emit_half_mul_guard(b, zero_bits, other)
                            }
                        } else if let Some(ob) = const_half(self, other) {
                            if (ob & 0x7FFF) == 0 {
                                let bits = if zero_bits == 0x8000 && ob == expect_neg_other {
                                    0x8000
                                } else {
                                    0x0000
                                };
                                self.f16(bits)
                            } else {
                                continue;
                            }
                        } else {
                            let g = self.emit_half_zero_sum_guard(
                                b,
                                zero_bits,
                                other,
                                expect_neg_other,
                                V::Inst(id),
                            );
                            if let V::Inst(gid) = g {
                                guard_selects.insert(gid);
                            }
                            g
                        }
                    }
                    HalfZeroCand::Fma { a, b: fb_in, c } => {
                        let za = const_half(self, a).filter(|k| (k & 0x7FFF) == 0);
                        let zb = const_half(self, fb_in).filter(|k| (k & 0x7FFF) == 0);
                        let zc = const_half(self, c).filter(|k| (k & 0x7FFF) == 0);
                        if let (Some(ka), Some(kb), Some(kc)) =
                            (const_half(self, a), const_half(self, fb_in), const_half(self, c))
                        {
                            // One operand is ±0.0h, so either the product is ±0 or the addend is ±0
                            // and the 22-bit product fits exactly in f32; f32 mul_add + RNE rounds once.
                            let r = f16_to_f32(ka).mul_add(f16_to_f32(kb), f16_to_f32(kc));
                            let bits = if r.is_nan() {
                                0x7E00
                            } else {
                                crate::emit::lower::f16_bits_rne_model(r.to_bits(), false) as u16
                            };
                            self.f16(bits)
                        } else if let Some((zero_bits, other)) = za.map(|k| (k, fb_in)).or_else(|| zb.map(|k| (k, a)))
                        {
                            // Compute (±0.0h) * other without a literal zero multiply (drivers fold
                            // 0 * Inf + c to c, dropping NaN), then add c; if c is also ±0.0h, guard
                            // the zero sum so signed zero is preserved.
                            let prod = if let Some(ob) = const_half(self, other) {
                                self.f16(Self::fold_half_mul_zero(zero_bits, ob))
                            } else {
                                self.emit_half_mul_guard(b, zero_bits, other)
                            };
                            if let Some(cz) = zc {
                                let raw = self.bin(b, Bin::Add, prod, c);
                                let g = self.emit_half_zero_sum_guard(b, cz, prod, 0x8000, raw);
                                if let V::Inst(gid) = g {
                                    guard_selects.insert(gid);
                                }
                                g
                            } else {
                                self.bin(b, Bin::Add, prod, c)
                            }
                        } else {
                            // c is ±0.0h and neither a nor b is a literal zero. The product of two
                            // halves has at most 22 mantissa bits and exponent in [-48, 30], so it is
                            // exact in f32 without underflow or rounding; fptrunc rounds once.
                            let cz = zc.expect("Fma candidate has a zero operand");
                            let f32t = self.float();
                            let f16t = self.half();
                            let widen = |m: &mut Self, v: V| -> V {
                                if let Some(k) = const_half(m, v)
                                    && (k & 0x7FFF) <= 0x7C00
                                {
                                    m.f32(f16_to_f32(k).to_bits())
                                } else {
                                    m.cast(b, Cast::FpExt, v, f32t)
                                }
                            };
                            let (fa, fb) = (widen(self, a), widen(self, fb_in));
                            let prod32 = self.bin(b, Bin::Mul, fa, fb);
                            let h = self.cast(b, Cast::FpTrunc, prod32, f16t);
                            if cz == 0x8000 {
                                // p + (-0.0) has the exact sign of p for every value including ±0.0.
                                h
                            } else {
                                // p + (+0.0) flips -0.0 to +0.0 while keeping tiny negative products
                                // (whose f32 value is strictly negative, not -0.0f) as -0.0h.
                                let i32t = self.int(32);
                                let bits = self.cast(b, Cast::Bitcast, prod32, i32t);
                                let neg0 = self.i32(0x8000_0000);
                                let is_neg0 = self.cmp(b, pred::EQ, bits, neg0);
                                let pos0 = self.f16(0x0000);
                                self.select(b, is_neg0, pos0, h)
                            }
                        }
                    }
                };
                repl.insert(id, replacement);
            }
        }
        if repl.is_empty() {
            return false;
        }
        let remap = |v: V| -> V {
            let mut cur = v;
            while let V::Inst(i) = cur {
                match repl.get(&i) {
                    Some(&next) => cur = next,
                    None => break,
                }
            }
            cur
        };
        for (idx, inst) in self.insts.iter_mut().enumerate() {
            if guard_selects.contains(&(idx as u32)) {
                continue;
            }
            map_operands(&mut inst.op, remap);
        }
        for blk in &mut self.blocks {
            if let Some(term) = &mut blk.term {
                match term {
                    Term::CondBr(c, _, _) => *c = remap(*c),
                    Term::Ret | Term::Br(_) => {}
                }
            }
        }
        true
    }

    /// Reads a `half` packed into a dword from where it was computed. The lowering does this
    /// too ([`Module::packed_half`]), but a register write under a lane mask only turns out to
    /// be unconditional here, once the mask is known.
    fn unpack_halves(&mut self) -> bool {
        if !self.types.iter().any(|t| matches!(t, TypeDef::Half)) {
            return false;
        }
        let mut changed = false;
        for b in 0..self.blocks.len() {
            let users: Vec<(u32, V, Cast)> = self.blocks[b]
                .body
                .iter()
                .filter_map(|&id| match self.insts[id as usize].op {
                    Op::Cast(Cast::Trunc, x)
                        if self.int_bits(self.insts[id as usize].ty) == Some(16)
                            && self.int_bits(self.type_of(x)) == Some(32) =>
                    {
                        Some((id, x, Cast::Bitcast))
                    }
                    Op::Call(f, ref args) if self.funcs[f as usize].name == "dx.op.legacyF16ToF32" => {
                        Some((id, args[1], Cast::FpExt))
                    }
                    _ => None,
                })
                // (a constant is for the folds of constants)
                .filter(|&(_, x, _)| matches!(x, V::Inst(_)))
                .collect();
            for (id, x, read) in users {
                // What the search adds goes to the end of the block: move it before its reader.
                let end = self.blocks[b].body.len();
                let half = self.packed_half_within(
                    b,
                    x,
                    false,
                    read == Cast::FpExt,
                    None,
                    &mut { PACKED_HALF_STEPS },
                );
                let added = self.blocks[b].body.split_off(end);
                let Some(h @ V::Inst(_)) = half else { continue };
                let body = &mut self.blocks[b].body;
                if let Some(at) = body.iter().position(|&i| i == id) {
                    body.splice(at..at, added);
                    self.insts[id as usize].op = Op::Cast(read, h);
                    changed = true;
                }
            }
        }
        changed
    }


    /// Adapted via victory-bogdy #869 from larp-amd PR 1366, commit 076c3ea0
    /// (GPL-3.0, LeagueRaINi PR 1026, via vodka and hodenbaer 44b30536).
    /// On affected drivers AMD's D3D12 compiler takes the wrong side of a repeated count test
    /// after a record search (RX 7900 XTX, driver 32.0.32029.2010; RDNA 3
    /// and 3.5 by Radeon GPU Analyzer; LeagueRaINi, larp-amd PR 1026): the
    /// console code tests `count == 0` before each of two record searches,
    /// the translation joins the first search's "not found" (-1) on the skip
    /// path with what it found and asks whether the join is -1, and the
    /// "found" side tests `count == 0` again. Every lane then leaves and the
    /// program stores no vertex.
    ///
    /// A record other than -1 proves the first search ran, so the count was
    /// not 0 there: the repeated branch gets that constant. Only that branch
    /// changes. Keeping the skip edge into the join is important: otherwise
    /// `REUSE` can share a handle from inside the divergent search loop with
    /// code after it, which loses lanes on some compilers (WARP).
    fn fold_ped_search(&mut self) -> bool {
        if self.blocks.is_empty() {
            return false;
        }
        let tree = self.dominator_tree();
        let dominates = |a: usize, mut b: usize| {
            while a != b && b != 0 {
                b = tree.idom[b];
            }
            a == b
        };
        let compare = |test: V, k: u32| {
            let V::Inst(i) = test else { return None };
            let Op::Cmp(op, a, b) = self.insts[i as usize].op else {
                return None;
            };
            if !matches!(op, pred::EQ | pred::NE) {
                return None;
            }
            let constant = Some((32, u64::from(k)));
            if self.int_k(a) == constant {
                Some((b, op == pred::EQ))
            } else if self.int_k(b) == constant {
                Some((a, op == pred::EQ))
            } else {
                None
            }
        };
        for &join in &tree.order {
            let Some(Term::CondBr(test, yes, no)) = self.blocks[join].term else {
                continue;
            };
            let Some((V::Inst(phi), equal)) = compare(test, u32::MAX) else {
                continue;
            };
            let found = if equal { no } else { yes };
            if yes == no
                || found == 0
                || tree.preds[found][..] != [join]
                || !self.blocks[join].phis.contains(&phi)
            {
                continue;
            }
            let Op::Phi(incoming) = &self.insts[phi as usize].op else {
                continue;
            };
            let missing = |v| self.int_k(v) == Some((32, u64::from(u32::MAX)));
            if !incoming.iter().any(|&(v, _)| missing(v))
                || incoming.len() != tree.preds[join].len()
                || incoming
                    .iter()
                    .any(|&(_, from)| !tree.preds[join].contains(&from))
                || tree.preds[join]
                    .iter()
                    .any(|p| !incoming.iter().any(|(_, from)| from == p))
            {
                continue;
            }
            // Every incoming edge that could give a record must be on the
            // non-empty side of the same count test. Search its dominators.
            let Some(mut arm) = incoming.iter().find_map(|&(v, p)| (!missing(v)).then_some(p)) else {
                continue;
            };
            while arm != 0 {
                if let [first] = tree.preds[arm][..]
                    && incoming.iter().all(|&(v, p)| missing(v) || dominates(arm, p))
                    && dominates(first, join)
                    && !dominates(arm, join)
                    && let Some(Term::CondBr(c, t, f)) = self.blocks[first].term
                    && t != f
                    && let Some((V::Inst(_), empty)) = compare(c, 0)
                    && arm == (if empty { f } else { t })
                    && let Some((again, t, f)) =
                        tree.order.iter().find_map(|&b| match self.blocks[b].term {
                            Some(Term::CondBr(test, t, f))
                                if test == c && t != f && dominates(found, b) =>
                            {
                                Some((b, t, f))
                            }
                            _ => None,
                        })
                {
                    let known = self.bool(!empty);
                    self.blocks[again].term = Some(Term::CondBr(known, t, f));
                    return true;
                }
                arm = tree.idom[arm];
            }
        }
        false
    }

    /// Runs the clean-up passes named in `passes` ([`ALL`]: every one).
    pub(crate) fn optimise(&mut self, passes: u32) {
        let effects = (passes & (FOLD | REUSE | FACTS | LOADS | FIXED | DEAD) != 0)
            .then(|| self.effects());
        let mut dead_clean = false;
        if passes & (FOLD | REUSE | FACTS | LOADS | FIXED) != 0 {
            let effects = effects.as_deref().expect("effects computed");
            // Values merged in one round can make two joins the same in
            // the next (a loop's registers that only go round), and a
            // branch that goes one way leaves blocks with one way in.
            let amd = super::super::lower::host_is_amd();
            let mut ped = ped_search_enabled(
                super::super::by_hash::current_hash(),
                super::super::host_is_rdna3(),
                passes,
            );
            let plain_branches = amd && super::super::lower::amd_plain_branches();
            let mut local_mode = if amd && passes & REUSE != 0 { cse_local_mode() } else { 0 };
            if self.local_lane_masks {
                local_mode |= 2;
            }
            for _ in 0..4 {
                let mut changed = self.merge(passes, effects, local_mode);
                if ped && self.fold_ped_search() {
                    ped = false;
                    changed = true;
                }
                let mut reached = None;
                if passes & FOLD != 0 {
                    changed |= self.retype_float_phis();
                    if super::super::wave_uniform_opt() {
                        changed |= self.fold_uniform_wave_reads();
                    }
                    changed |= self.guard_folded_half_zeros();
                    changed |= self.unpack_halves();
                    let pruned = self.prune();
                    changed |= pruned;
                    let plain = plain_branches && self.branch_on_plain_conditions();
                    changed |= plain;
                    if changed {
                        dead_clean = false;
                    }
                    if passes & DEAD != 0 && !dead_clean {
                        // Drop dead ALU and unread phis first so dead diamonds
                        // become empty trampolines for `simplify_cfg`.
                        reached = Some(self.drop_dead_insts(effects));
                        dead_clean = true;
                    }
                    let simplified = self.simplify_cfg(reached);
                    if simplified {
                        dead_clean = false;
                    }
                    changed |= simplified;
                } else if changed {
                    dead_clean = false;
                }
                if !changed {
                    break;
                }
            }
        }
        if passes & LOADS != 0 && super::super::coalesce_raw_stores() && self.coalesce_raw_stores() {
            dead_clean = false;
        }
        // Reuse during placement can expose another negated branch or leave
        // dead operands. Keep the final Radeon branch fix and DCE after it.
        if self.place_shared && self.place_shared_values(passes, cse_local_mode(), values::MIN_MERGED, values::MIN_SHARE) {
            dead_clean = false;
        }
        // Diamond folding and the late merges can leave a branch on a fresh
        // negation, which RDNA's compiler can take the wrong way (black
        // terrain): made plain again before the dead code goes, so the xor
        // goes with it (upstream vodka #3969).
        if passes & FOLD != 0
            && !self.blocks.is_empty()
            && super::super::lower::host_is_amd()
            && super::super::lower::amd_plain_branches()
            && self.branch_on_plain_conditions()
        {
            // A late rewrite can make the last xor dead after the last DCE round.
            dead_clean = false;
        }
        if passes & DEAD != 0 {
            if !dead_clean {
                let effects = effects.as_deref().expect("effects computed");
                self.drop_dead_insts(effects);
            }
            self.drop_unused_functions();
            self.drop_unused_tables();
        } else if self.fast_fp && passes & FOLD != 0 {
            // Folding can remove the last call to an intrinsic. Its unused
            // declaration is invalid even when instruction DCE is disabled.
            self.drop_unused_functions();
        }
    }

    /// Per function: what a call of it does.
    pub(super) fn effects(&self) -> Vec<Effect> {
        self.funcs.iter().map(effect).collect()
    }

    /// The blocks reached from the entry.
    pub(super) fn reached(&self) -> Vec<bool> {
        let mut seen = vec![false; self.blocks.len()];
        if self.blocks.is_empty() {
            return seen;
        }
        let mut stack = vec![0usize];
        seen[0] = true;
        while let Some(b) = stack.pop() {
            for &s in successors(self.blocks[b].term).iter() {
                if !seen[s] {
                    seen[s] = true;
                    stack.push(s);
                }
            }
        }
        seen
    }

    fn dominator_tree(&self) -> Tree {
        let n = self.blocks.len();
        let succs = |b: usize| successors(self.blocks[b].term);
        // Reverse postorder, as `write` lays the blocks out.
        let mut seen = vec![false; n];
        let mut post = Vec::new();
        let mut stack = vec![(0usize, 0usize)];
        seen[0] = true;
        while let Some(top) = stack.last_mut() {
            let (b, k) = *top;
            top.1 += 1;
            match succs(b).get(k) {
                Some(&s) if !seen[s] => {
                    seen[s] = true;
                    stack.push((s, 0));
                }
                Some(_) => {}
                None => {
                    post.push(b);
                    stack.pop();
                }
            }
        }
        post.reverse();
        let order = post;
        let mut number = vec![usize::MAX; n];
        for (k, &b) in order.iter().enumerate() {
            number[b] = k;
        }
        let mut preds = vec![Vec::new(); n];
        for &b in &order {
            for &s in succs(b).iter() {
                preds[s].push(b);
            }
        }
        // Immediate dominators (Cooper, Harvey and Kennedy's iteration).
        let mut idom = vec![usize::MAX; n];
        idom[0] = 0;
        let mut changed = true;
        while changed {
            changed = false;
            for &b in &order[1..] {
                let mut new = usize::MAX;
                for &p in &preds[b] {
                    if idom[p] == usize::MAX {
                        continue;
                    }
                    if new == usize::MAX {
                        new = p;
                        continue;
                    }
                    let (mut x, mut y) = (p, new);
                    while x != y {
                        while number[x] > number[y] {
                            x = idom[x];
                        }
                        while number[y] > number[x] {
                            y = idom[y];
                        }
                    }
                    new = x;
                }
                if idom[b] != new {
                    idom[b] = new;
                    changed = true;
                }
            }
        }
        let mut children = vec![Vec::new(); n];
        for &b in &order[1..] {
            children[idom[b]].push(b);
        }
        Tree {
            idom,
            order,
            children,
            preds,
        }
    }

    /// Notes that `v` (an i1) is `holds` in the block being walked, and what
    /// follows from it for the values `v` was made of.
    fn learn(&self, v: V, holds: bool, facts: &mut Facts, depth: u32) {
        let V::Inst(i) = v else { return };
        if facts.bits[i as usize] != 0 {
            return;
        }
        facts.bits[i as usize] = if holds { 2 } else { 1 };
        facts.bits_undo.push(i);
        if depth == 0 {
            return;
        }
        match self.insts[i as usize].op {
            // Both terms of an `and` that holds hold; neither of an `or`
            // that does not.
            Op::Bin(Bin::And, a, b) if holds => {
                self.learn(a, true, facts, depth - 1);
                self.learn(b, true, facts, depth - 1);
            }
            Op::Bin(Bin::Or, a, b) if !holds => {
                self.learn(a, false, facts, depth - 1);
                self.learn(b, false, facts, depth - 1);
            }
            Op::Bin(Bin::Xor, a, b) => {
                let (x, k) = match (self.int_k(a), self.int_k(b)) {
                    (None, Some((1, k))) => (a, k),
                    (Some((1, k)), None) => (b, k),
                    _ => return,
                };
                self.learn(x, holds != (k != 0), facts, depth - 1);
            }
            // The opposite comparison of the same operands.
            Op::Cmp(p, a, b) => {
                let key = (opposite(p), a, b);
                if let std::collections::hash_map::Entry::Vacant(e) = facts.compares.entry(key) {
                    e.insert(!holds);
                    facts.compares_undo.push(key);
                }
            }
            _ => {}
        }
    }

    /// Whether `f` with `args` is `dx.op.binary.i32` `UMin` (opcode 40),
    /// returning its two operands `(a, b)`.
    fn umin_args(&self, f: u32, args: &[V]) -> Option<(V, V)> {
        if args.len() == 3
            && self.int_k(args[0]) == Some((32, 40))
            && self.funcs[f as usize].name == "dx.op.binary.i32"
        {
            Some((args[1], args[2]))
        } else {
            None
        }
    }

    /// VC #372, restricted to adjacent scalar writes at literal offsets.
    /// A symbolic base can wrap even when its displacements are ordered.
    /// Never move a write across a load, an atomic, a barrier or another call.
    fn coalesce_raw_stores(&mut self) -> bool {
        let mut changed = false;
        for b in 0..self.blocks.len() {
            let mut read = 0;
            let mut kept = 0;
            while read < self.blocks[b].body.len() {
                let mut last = self.blocks[b].body[read];
                read += 1;
                if let Some((func, handle, start, value)) = self.raw_scalar_store(last) {
                    let mut values = [value; 4];
                    let mut width = 1;
                    while width < 4 && read < self.blocks[b].body.len() {
                        let next = self.blocks[b].body[read];
                        let Some((f, h, at, v)) = self.raw_scalar_store(next) else { break };
                        if (f, h) != (func, handle) || start.checked_add(4 * width as u32) != Some(at) {
                            break;
                        }
                        last = next;
                        read += 1;
                        values[width] = v;
                        width += 1;
                    }
                    if width > 1 {
                        // The last store sees all the operands of the preceding ones.
                        let offset = self.i32(start);
                        let mask = self.i8((1u8 << width) - 1);
                        let Op::Call(_, args) = &mut self.insts[last as usize].op else { unreachable!() };
                        args[2] = offset;
                        args[4..4 + width].copy_from_slice(&values[..width]);
                        args[8] = mask;
                        changed = true;
                    }
                }
                self.blocks[b].body[kept] = last;
                kept += 1;
            }
            self.blocks[b].body.truncate(kept);
        }
        changed
    }

    fn raw_scalar_store(&self, i: u32) -> Option<(u32, V, u32, V)> {
        let Op::Call(f, args) = &self.insts[i as usize].op else { return None };
        let [op, handle, offset, element, value, x, y, z, mask, align] = args[..] else { return None };
        if !matches!(self.funcs[*f as usize].name.as_str(), "dx.op.rawBufferStore.i32" | "dx.op.rawBufferStore.f32")
            || self.int_k(op) != Some((32, 140))
            || self.int_k(mask) != Some((8, 1))
            || self.int_k(align) != Some((32, 4))
            || self.is_undef(handle) || self.is_undef(value)
            || ![element, x, y, z].into_iter().all(|v| self.is_undef(v))
        {
            return None;
        }
        let (32, at) = self.int_k(offset)? else { return None };
        let at = u32::try_from(at).ok()?;
        at.is_multiple_of(4).then_some((*f, handle, at, value))
    }

    /// Whether `v` is a `Const::Undef`.
    fn is_undef(&self, v: V) -> bool {
        matches!(v, V::Const(i) if self.consts[i as usize].1 == Const::Undef)
    }

    fn raw_load_mask(&self, args: &[V]) -> Option<u8> {
        if args.len() != 6 || self.int_k(args[0]) != Some((32, 139)) {
            return None;
        }
        let (_, m) = self.int_k(args[4])?;
        let mask = u8::try_from(m).ok()?;
        (1..=15).contains(&mask).then_some(mask)
    }

    // Even identical SSA operands can choose opposite zero signs through
    // undef. Only follow producers whose results are stable across uses.
    fn is_legacy_square(&self, a: V, b: V) -> bool {
        a == b && self.stable_square_input(a, &mut ProofMemo::new())
    }

    fn stable_square_input(&self, v: V, memo: &mut ProofMemo<bool, 32>) -> bool {
        if let V::Const(c) = v {
            return match &self.consts[c as usize].1 {
                Const::Int(_) | Const::Float(_) | Const::Half(_) => true,
                Const::Aggregate(fields) => {
                    fields.iter().all(|&x| self.int_k(V::Const(x)).is_some())
                }
                Const::Undef => false,
            };
        }
        let V::Inst(i) = v else { return false };
        memo.prove(i, |memo| self.stable_square_inst(i, memo))
    }

    fn stable_square_inst(&self, i: u32, memo: &mut ProofMemo<bool, 32>) -> bool {
        let mut stable = |x| self.stable_square_input(x, memo);
        let inst = &self.insts[i as usize];
        match &inst.op {
            Op::Cast(Cast::Bitcast | Cast::UiToFp | Cast::SiToFp, x) => stable(*x),
            Op::Bin(Bin::Add | Bin::Sub | Bin::Mul | Bin::And | Bin::Or | Bin::Xor, x, y)
            | Op::Cmp(_, x, y) => stable(*x) && stable(*y),
            // Opcode 4 also names integer division, which can produce poison.
            Op::Bin(Bin::SDiv, x, y) if self.types[inst.ty.0 as usize] == TypeDef::Float => {
                self.float_k(*y).is_some_and(f32::is_normal) && stable(*x)
            }
            Op::Bin(Bin::Shl | Bin::LShr | Bin::AShr, x, y) => {
                matches!(self.int_k(*y), Some((32, 0..=31))) && stable(*x)
            }
            Op::Select(c, x, y) => stable(*c) && stable(*x) && stable(*y),
            Op::Phi(incoming) => {
                (1..=8).contains(&incoming.len()) && incoming.iter().all(|&(x, _)| stable(x))
            }
            Op::Call(f, args) => match self.funcs[*f as usize].name.as_str() {
                "dx.op.unary.f32" => {
                    matches!(args.as_slice(), [op, x]
                        if matches!(self.int_value(*op), Some(6 | 7 | 12 | 13 | 24)) && stable(*x))
                }
                "dx.op.binary.f32" => {
                    matches!(args.as_slice(), [op, x, y]
                        if matches!(self.int_value(*op), Some(35 | 36)) && stable(*x) && stable(*y))
                }
                "dx.op.tertiary.f32" => {
                    matches!(args.as_slice(), [op, x, y, z]
                        if self.int_value(*op) == Some(46) && stable(*x) && stable(*y) && stable(*z))
                }
                "dx.op.binary.i32" => {
                    self.umin_args(*f, args).is_some_and(|(x, y)| stable(x) && stable(y))
                }
                "dx.op.threadIdInGroup.i32"
                | "dx.op.createHandleFromBinding"
                | "dx.op.createHandleFromHeap"
                | "dx.op.annotateHandle" => args.iter().copied().all(stable),
                _ => false,
            },
            Op::Extract(V::Inst(j), lane) if *lane < 4 => {
                let Op::Call(f, args) = &self.insts[*j as usize].op else { return false };
                match self.funcs[*f as usize].name.as_str() {
                    "dx.op.cbufferLoadLegacy.i32" => args.iter().copied().all(stable),
                    // Raw buffers take an unused undef element offset. Only
                    // lanes requested by the mask have a defined result.
                    "dx.op.rawBufferLoad.i32" | "dx.op.rawBufferLoad.f32" => {
                        self.raw_load_mask(args).is_some_and(|mask| mask & (1 << lane) != 0)
                            && (self.is_undef(args[3]) || stable(args[3]))
                            && stable(args[1])
                            && stable(args[2])
                            && stable(args[5])
                    }
                    _ => false,
                }
            }
            _ => false,
        }
    }

    fn is_pos_normal_f32_const(&self, v: V) -> bool {
        self.float_k(v).is_some_and(|k| k.is_normal() && k > 0.0)
    }

    /// For a finite magnitude just above a power of two, a rounded f32
    /// logarithm can miss the extra bit. Bound all subnormals by 2^-126.
    fn magnitude_ceiling(x: f32) -> f32 {
        let bits = x.abs().to_bits();
        let biased = bits >> 23;
        if biased == 0 {
            return -126.0;
        }
        (biased + u32::from(bits & 0x7f_ffff != 0)) as f32 - 127.0
    }

    /// Computes conservative, sound [`FloatNonNeg`] properties of an `f32` SSA
    /// value, valid under both FTZ=0 and FTZ=1.
    fn float_nonneg_info(&self, v: V) -> FloatNonNeg {
        const MAX_DEPTH: u32 = 8;
        self.float_nonneg_rec(v, MAX_DEPTH, &mut ProofMemo::new())
    }

    fn float_nonneg_rec(&self, v: V, depth: u32, memo: &mut ProofMemo<FloatNonNeg, 64>) -> FloatNonNeg {
        if let Some(f) = self.float_k(v) {
            return FloatNonNeg {
                bound: f.is_finite().then(|| Self::magnitude_ceiling(f)),
                nonneg_zero: !f.is_nan() && f.is_sign_positive(),
                unit_interval: (0.0..=1.0).contains(&f),
            };
        }
        let V::Inst(i) = v else {
            return FloatNonNeg::default();
        };
        if !matches!(self.types[self.insts[i as usize].ty.0 as usize], TypeDef::Float) {
            return FloatNonNeg::default();
        }
        let Some(depth) = depth.checked_sub(1) else {
            return FloatNonNeg::default();
        };
        memo.prove(i, |memo| self.float_nonneg_inst(i, depth, memo))
    }

    fn float_nonneg_inst(&self, i: u32, depth: u32, memo: &mut ProofMemo<FloatNonNeg, 64>) -> FloatNonNeg {
        let mut info = |x: V| self.float_nonneg_rec(x, depth, memo);
        // Derived arithmetic caps below 2^126 to rule out overflow into `±Inf`.
        let held = |e: f32| (e < 126.0).then_some(e);
        match &self.insts[i as usize].op {
            Op::Cast(Cast::UiToFp, x) => {
                let Some(bits) = self.int_bits(self.type_of(*x)) else {
                    return FloatNonNeg::default();
                };
                if bits <= 64 {
                    FloatNonNeg {
                        bound: Some(bits as f32),
                        nonneg_zero: true,
                        unit_interval: bits == 1,
                    }
                } else {
                    FloatNonNeg::default()
                }
            }
            Op::Cast(Cast::SiToFp, x) => {
                let Some(bits) = self.int_bits(self.type_of(*x)) else {
                    return FloatNonNeg::default();
                };
                if bits <= 64 {
                    FloatNonNeg {
                        bound: Some(bits as f32),
                        nonneg_zero: false,
                        unit_interval: false,
                    }
                } else {
                    FloatNonNeg::default()
                }
            }
            Op::Cast(Cast::Bitcast, x) => {
                if let V::Inst(j) = *x
                    && let Op::Cast(Cast::Bitcast, y) = self.insts[j as usize].op
                    && self.type_of(y) == self.insts[i as usize].ty
                {
                    return info(y);
                }
                FloatNonNeg::default()
            }
            Op::Bin(Bin::Add, a, b) => {
                let (pa, pb) = (info(*a), info(*b));
                FloatNonNeg {
                    bound: pa.bound.zip(pb.bound).and_then(|(ea, eb)| held(ea.max(eb) + 1.0)),
                    nonneg_zero: pa.nonneg_zero && pb.nonneg_zero,
                    unit_interval: false,
                }
            }
            Op::Bin(Bin::Sub, a, b) => {
                let (pa, pb) = (info(*a), info(*b));
                if pb.unit_interval
                    && let Some(ka) = self.float_k(*a)
                    && ka.is_finite()
                    && ka >= 1.0
                {
                    return FloatNonNeg {
                        bound: pa.bound,
                        nonneg_zero: true,
                        unit_interval: ka == 1.0,
                    };
                }
                FloatNonNeg {
                    bound: pa.bound.zip(pb.bound).and_then(|(ea, eb)| held(ea.max(eb) + 1.0)),
                    nonneg_zero: false,
                    unit_interval: false,
                }
            }
            Op::Bin(Bin::Mul, a, b) => {
                let (pa, pb) = (info(*a), info(*b));
                let same = self.is_legacy_square(*a, *b);
                FloatNonNeg {
                    bound: pa.bound.zip(pb.bound).and_then(|(ea, eb)| held(ea + eb)),
                    nonneg_zero: same || (pa.nonneg_zero && pb.nonneg_zero),
                    unit_interval: (pa.unit_interval && pb.unit_interval)
                        || (same && pa.bound.is_some_and(|e| e <= 0.0)),
                }
            }
            // As in max_abs_f32, binary opcode 4 is FDiv for a float result.
            Op::Bin(Bin::SDiv, a, b) => {
                let Some(k) = self.float_k(*b).filter(|k| k.is_normal()) else {
                    return FloatNonNeg::default();
                };
                // The exponent field gives the lower power of two exactly,
                // even one ULP below the next power (e.g. 0x417f_ffff).
                let lower = (k.abs().to_bits() >> 23) as f32 - 127.0;
                let bound = info(*a).bound.and_then(|e| held(e - lower));
                // Only an unsigned conversion or a constant +0 or >= 1 has
                // this proof. A nonzero result must remain normal under FTZ.
                let whole = match *a {
                    V::Inst(i) => matches!(self.insts[i as usize].op, Op::Cast(Cast::UiToFp, _)),
                    _ => self.float_k(*a).is_some_and(|x| x.to_bits() == 0 || x >= 1.0),
                };
                FloatNonNeg {
                    bound,
                    nonneg_zero: bound.is_some() && whole && k > 0.0 && lower < 125.0,
                    unit_interval: false,
                }
            }
            Op::Select(_, a, b) => {
                let (pa, pb) = (info(*a), info(*b));
                FloatNonNeg {
                    bound: pa.bound.zip(pb.bound).map(|(ea, eb)| ea.max(eb)),
                    nonneg_zero: pa.nonneg_zero && pb.nonneg_zero,
                    unit_interval: pa.unit_interval && pb.unit_interval,
                }
            }
            Op::Phi(incoming) => {
                if incoming.is_empty() || incoming.len() > 8 {
                    return FloatNonNeg::default();
                }
                let mut acc = info(incoming[0].0);
                for &(val, _) in &incoming[1..] {
                    let p = info(val);
                    acc.bound = acc.bound.zip(p.bound).map(|(ea, eb)| ea.max(eb));
                    acc.nonneg_zero &= p.nonneg_zero;
                    acc.unit_interval &= p.unit_interval;
                    if acc.bound.is_none() && !acc.nonneg_zero {
                        return FloatNonNeg::default();
                    }
                }
                acc
            }
            Op::Call(f, args) => {
                let Some((_, code)) = args.first().and_then(|&a| self.int_k(a)) else {
                    return FloatNonNeg::default();
                };
                match (self.funcs[*f as usize].name.as_str(), code, &args[1..]) {
                    // Saturate clamps infinities and maps NaN to zero, but can
                    // preserve -0 on a tie. Only inherit a proven clear sign.
                    ("dx.op.unary.f32", 7, [x]) => FloatNonNeg {
                        bound: Some(0.0),
                        nonneg_zero: info(*x).nonneg_zero,
                        unit_interval: true,
                    },
                    // FAbs: clears bit 31 unconditionally.
                    ("dx.op.unary.f32", 6, [x]) => {
                        let px = info(*x);
                        FloatNonNeg {
                            bound: px.bound,
                            nonneg_zero: true,
                            unit_interval: px.unit_interval,
                        }
                    }
                    // Exp (2^x): sign bit is always 0 for non-NaN; |x| <= 2^e <= 64 -> 2^x <= 2^(2^e).
                    ("dx.op.unary.f32", 21, [x]) => {
                        let px = info(*x);
                        FloatNonNeg {
                            bound: px.bound.and_then(|e| (e <= 6.0).then(|| 2f32.powf(e).ceil())),
                            nonneg_zero: true,
                            unit_interval: false,
                        }
                    }
                    // Rsqrt: rsqrt(-0.0) == -Inf, so require x already nonneg_zero.
                    ("dx.op.unary.f32", 25, [x]) => {
                        let px = info(*x);
                        FloatNonNeg {
                            bound: None,
                            nonneg_zero: px.nonneg_zero,
                            unit_interval: false,
                        }
                    }
                    // Sqrt: IEEE sqrt(-0.0) == -0.0, so require x already nonneg_zero.
                    ("dx.op.unary.f32", 24, [x]) => {
                        let px = info(*x);
                        if px.nonneg_zero {
                            FloatNonNeg {
                                bound: px.bound.map(|e| (e * 0.5).ceil()),
                                nonneg_zero: true,
                                unit_interval: px.unit_interval,
                            }
                        } else {
                            FloatNonNeg::default()
                        }
                    }
                    // Frc: finite nonneg input -> [+0.0, 1.0); conservative on negative/-0.0.
                    ("dx.op.unary.f32", 22, [x]) => {
                        let px = info(*x);
                        if px.bound.is_some() {
                            FloatNonNeg {
                                bound: Some(0.0),
                                nonneg_zero: px.nonneg_zero,
                                unit_interval: px.nonneg_zero,
                            }
                        } else {
                            FloatNonNeg::default()
                        }
                    }
                    // Cos / Sin of finite input -> [-1.0, 1.0].
                    ("dx.op.unary.f32", 12 | 13, [x]) => {
                        let px = info(*x);
                        FloatNonNeg {
                            bound: px.bound.map(|_| 0.0),
                            nonneg_zero: false,
                            unit_interval: false,
                        }
                    }
                    // Round_ne / Round_ni / Round_pi / Round_z.
                    ("dx.op.unary.f32", 26..=29, [x]) => {
                        let px = info(*x);
                        FloatNonNeg {
                            bound: px.bound.map(|e| e.ceil().max(0.0)),
                            nonneg_zero: px.nonneg_zero,
                            unit_interval: px.unit_interval,
                        }
                    }
                    // FMax / FMin: strictly positive normal constant in FMax guarantees
                    // result >= k > 0.0 (even for -0.0, -Inf, or NaN); FMax(x, +0.0) is
                    // intentionally NOT treated as nonneg_zero (IEEE-754-2008 max(-0.0, +0.0)).
                    ("dx.op.binary.f32", 35 | 36, [a, b]) => {
                        let (pa, pb) = (info(*a), info(*b));
                        let mut bound = pa.bound.zip(pb.bound).map(|(ea, eb)| ea.max(eb));
                        let mut clamp_unit = false;
                        if bound.is_none() {
                            let other = if code == 35 { 36 } else { 35 };
                            let (inner, outer_k) =
                                if self.float_k(*b).is_some() { (*a, *b) } else { (*b, *a) };
                            if let Some(ko) = self.float_k(outer_k).filter(|k| k.is_finite())
                                && let V::Inst(j) = inner
                                && let Op::Call(ifn, iargs) = &self.insts[j as usize].op
                                && self.funcs[*ifn as usize].name == "dx.op.binary.f32"
                                && iargs.first().and_then(|&x| self.int_k(x)).map(|x| x.1)
                                    == Some(other)
                                && let Some(&inner_k) =
                                    iargs[1..].iter().find(|&&x| self.float_k(x).is_some())
                                && let Some(ki) = self.float_k(inner_k).filter(|k| k.is_finite())
                            {
                                let eo = Self::magnitude_ceiling(ko);
                                let ei = Self::magnitude_ceiling(ki);
                                bound = Some(eo.max(ei));
                                clamp_unit = self.is_pos_normal_f32_const(outer_k)
                                    && self.is_pos_normal_f32_const(inner_k)
                                    && ko <= 1.0
                                    && ki <= 1.0;
                            }
                        }
                        let nonneg_zero = if code == 35 {
                            (pa.nonneg_zero && pb.nonneg_zero)
                                || self.is_pos_normal_f32_const(*a)
                                || self.is_pos_normal_f32_const(*b)
                        } else {
                            pa.nonneg_zero && pb.nonneg_zero
                        };
                        let unit_interval = (pa.unit_interval && pb.unit_interval) || clamp_unit;
                        FloatNonNeg {
                            bound,
                            nonneg_zero,
                            unit_interval,
                        }
                    }
                    // FMad(a, b, c) = a * b + c.
                    ("dx.op.tertiary.f32", 46, [a, b, c]) => {
                        let (pa, pb, pc) = (info(*a), info(*b), info(*c));
                        let ab_nonneg = self.is_legacy_square(*a, *b) || (pa.nonneg_zero && pb.nonneg_zero);
                        FloatNonNeg {
                            bound: pa
                                .bound
                                .zip(pb.bound)
                                .zip(pc.bound)
                                .and_then(|((ea, eb), ec)| held((ea + eb).max(ec) + 1.0)),
                            nonneg_zero: ab_nonneg && pc.nonneg_zero,
                            unit_interval: false,
                        }
                    }
                    _ => FloatNonNeg::default(),
                }
            }
            _ => FloatNonNeg::default(),
        }
    }

    /// The caller matched the zero comparisons against the multiply operands.
    /// With a single comparison only the *other* operand must be finite:
    /// infinity or NaN on the tested side keeps the original product.
    fn legacy_product_is_exact(&self, a: V, b: V, single_guard: Option<V>) -> bool {
        if self.is_legacy_square(a, b) {
            return true;
        }
        if self.is_provably_finite_f32(a, 6)
            && self.is_provably_finite_f32(b, 6)
            && self.is_provably_nonneg_f32(a, 6)
            && self.is_provably_nonneg_f32(b, 6)
        {
            return true;
        }
        let pa = self.float_nonneg_info(a);
        if !pa.nonneg_zero {
            return false;
        }
        let pb = self.float_nonneg_info(b);
        pb.nonneg_zero
            && (pa.bound.is_some() || single_guard == Some(a) || self.is_pos_normal_f32_const(b))
            && (pb.bound.is_some() || single_guard == Some(b) || self.is_pos_normal_f32_const(a))
    }

    pub(super) fn int_bits(&self, ty: Ty) -> Option<u32> {
        match self.types[ty.0 as usize] {
            TypeDef::Int(bits) => Some(bits),
            _ => None,
        }
    }

    /// Whether `bits` is an IEEE 754 binary16 signaling NaN (`0x7c01..=0x7dff` or `0xfc01..=0xfdff`).
    pub(super) fn is_f16_snan(bits: u16) -> bool {
        (bits & 0x7e00) == 0x7c00 && (bits & 0x01ff) != 0
    }


    /// Whether constant `v` (`from -> to`) can be bitcast without emitting an instruction.
    fn can_const_bitcast(&self, v: V, from: Ty, to: Ty) -> bool {
        let V::Const(c) = v else { return false };
        let Some(to_ty) = self.types.get(to.0 as usize) else {
            return false;
        };
        let to_float = matches!(to_ty, TypeDef::Float);
        let to_half = matches!(to_ty, TypeDef::Half);
        match self.consts.get(c as usize).map(|(_, k)| k) {
            Some(Const::Int(bits)) if to_float && self.int_bits(from) == Some(32) => {
                let b32 = *bits as u32;
                !((b32 & 0x7fc0_0000) == 0x7f80_0000 && (b32 & 0x003f_ffff) != 0)
            }
            Some(Const::Int(bits)) if to_half && self.int_bits(from) == Some(16) => {
                !Self::is_f16_snan(*bits as u16)
            }
            Some(Const::Float(_)) if self.int_bits(to) == Some(32) => true,
            Some(Const::Undef) => true,
            _ => false,
        }
    }

    /// Whether `v` (`from -> to`) can be reinterpreted without emitting a bitcast instruction.
    fn can_free_bitcast(&self, v: V, from: Ty, to: Ty) -> bool {
        if let V::Inst(j) = v
            && let Op::Cast(Cast::Bitcast, z) = self.insts[j as usize].op
            && self.type_of(z) == to
        {
            return true;
        }
        self.can_const_bitcast(v, from, to)
    }

    /// Constant bitcast `from -> to` without emitting an instruction,
    /// rejecting signaling-NaN integer bit patterns into `f32`.
    fn const_bitcast(&mut self, v: V, from: Ty, to: Ty) -> Option<V> {
        let V::Const(c) = v else { return None };
        let to_ty = self.types.get(to.0 as usize)?;
        let to_float = matches!(to_ty, TypeDef::Float);
        let to_half = matches!(to_ty, TypeDef::Half);
        match self.consts.get(c as usize)?.1 {
            Const::Int(bits) if to_float && self.int_bits(from) == Some(32) => {
                let b32 = bits as u32;
                if (b32 & 0x7fc0_0000) == 0x7f80_0000 && (b32 & 0x003f_ffff) != 0 {
                    return None;
                }
                Some(self.f32(b32))
            }
            Const::Int(bits) if to_half && self.int_bits(from) == Some(16) => {
                let b16 = bits as u16;
                if Self::is_f16_snan(b16) {
                    return None;
                }
                Some(self.f16(b16))
            }
            Const::Half(bits) if self.int_bits(to) == Some(16) => Some(self.i16(bits)),
            Const::Float(bits) if self.int_bits(to) == Some(32) => {
                Some(self.int_const(to, i64::from(bits as i32)))
            }
            Const::Undef => Some(self.undef(to)),
            _ => None,
        }
    }

    /// Reinterprets `v` (`from -> to`) for free when `v` is an inverse bitcast
    /// from `to` or a bitcastable constant.
    fn free_bitcast(&mut self, v: V, from: Ty, to: Ty) -> Option<V> {
        if let V::Inst(j) = v
            && let Op::Cast(Cast::Bitcast, z) = self.insts[j as usize].op
            && self.type_of(z) == to
        {
            return Some(z);
        }
        self.const_bitcast(v, from, to)
    }

    /// An integer constant's width and value (the bits of that width).
    pub(crate) fn int_k(&self, v: V) -> Option<(u32, u64)> {
        let V::Const(i) = v else { return None };
        let (ty, Const::Int(x)) = &self.consts[i as usize] else {
            return None;
        };
        let bits = self.int_bits(*ty)?;
        Some((bits, *x as u64 & mask(bits)))
    }

    /// The constant `x` of the integer type `ty`, kept sign-extended as
    /// [`Module::i32`] and [`Module::bool`] keep theirs.
    fn k(&mut self, ty: Ty, bits: u32, x: u64) -> V {
        self.int_const(ty, signed(bits, x & mask(bits)))
    }

    /// The value instruction `i` is known to have without it, if any: a
    /// constant or an earlier value. May instead give `i` simpler operands
    /// (`changed` says so).
    fn simplify(&mut self, i: u32, strict_out: Option<&[bool]>, changed: &mut bool) -> Option<V> {
        let ty = self.insts[i as usize].ty;
        match self.insts[i as usize].op {
            Op::Bin(op, a, b) => {
                if self.fast_fp && matches!(self.types[ty.0 as usize], TypeDef::Float) {
                    let fa = self.f32_value(a).filter(|x| x.is_finite());
                    let fb = self.f32_value(b).filter(|x| x.is_finite());
                    if let (Some(x), Some(y)) = (fa, fb) {
                        let r = match op {
                            Bin::Add => Some(x + y),
                            Bin::Sub => Some(x - y),
                            Bin::Mul => Some(x * y),
                            Bin::SDiv if y != 0.0 => Some(x / y),
                            _ => None,
                        };
                        if let Some(r) = r.filter(|r| r.is_finite()) {
                            return Some(self.f32(r.to_bits()));
                        }
                    }
                    match (op, fa, fb) {
                        (Bin::Add, _, Some(y)) if y == 0.0 => return Some(a),
                        (Bin::Add, Some(x), _) if x == 0.0 => return Some(b),
                        (Bin::Sub, _, Some(y)) if y == 0.0 => return Some(a),
                        (Bin::Sub, _, _) if !self.fast_fp_strict && a == b => {
                            return Some(self.f32(0));
                        }
                        (Bin::Mul, _, Some(y)) if y == 1.0 => return Some(a),
                        (Bin::Mul, Some(x), _) if x == 1.0 => return Some(b),
                        (Bin::Mul, _, Some(y)) if !self.fast_fp_strict && y == 0.0 => {
                            return Some(self.f32(0));
                        }
                        (Bin::Mul, Some(x), _) if !self.fast_fp_strict && x == 0.0 => {
                            return Some(self.f32(0));
                        }
                        (Bin::SDiv, _, Some(y)) if y == 1.0 => return Some(a),
                        (Bin::SDiv, None, Some(y)) if y.is_normal() => {
                            let inv = 1.0f32 / y;
                            let pow2 = y.to_bits() & 0x007F_FFFF == 0;
                            let in_strict = strict_out.is_some_and(|s| s[i as usize]);
                            if inv.is_normal() && (pow2 || !in_strict) {
                                let inv_v = self.f32(inv.to_bits());
                                self.insts[i as usize].op = Op::Bin(Bin::Mul, a, inv_v);
                                *changed = true;
                            }
                            return None;
                        }
                        _ => return None,
                    }
                }
                // Floats: `x + 0.0`, `x * 1.0` and the like are not `x` for
                // every `x` (a negative zero, a signalling NaN).
                let bits = self.int_bits(ty)?;
                let (ka, kb) = (self.int_k(a).map(|k| k.1), self.int_k(b).map(|k| k.1));
                let all = mask(bits);
                if let (Some(x), Some(y)) = (ka, kb) {
                    // A shift by the width or more and a division by zero
                    // have no defined result: left as they are.
                    let amount = u32::try_from(y).ok().filter(|&y| y < bits);
                    let r = match op {
                        Bin::Add => x.wrapping_add(y),
                        Bin::Sub => x.wrapping_sub(y),
                        Bin::Mul => x.wrapping_mul(y),
                        Bin::And => x & y,
                        Bin::Or => x | y,
                        Bin::Xor => x ^ y,
                        Bin::Shl => x << amount?,
                        Bin::LShr => x >> amount?,
                        Bin::AShr => (signed(bits, x) >> amount?) as u64,
                        Bin::UDiv if y != 0 => x / y,
                        Bin::URem if y != 0 => x % y,
                        _ => return None,
                    };
                    return Some(self.k(ty, bits, r));
                }
                match (op, ka, kb) {
                    (
                        Bin::Add | Bin::Sub | Bin::Or | Bin::Xor | Bin::Shl | Bin::LShr | Bin::AShr,
                        _,
                        Some(0),
                    ) => return Some(a),
                    (Bin::Add | Bin::Or | Bin::Xor, Some(0), _) => return Some(b),
                    (Bin::Mul | Bin::UDiv, _, Some(1)) => return Some(a),
                    (Bin::Mul, Some(1), _) => return Some(b),
                    (Bin::Mul | Bin::And, _, Some(0)) => return Some(b),
                    (Bin::Mul | Bin::And, Some(0), _) => return Some(a),
                    (Bin::And, _, Some(m)) if m == all => return Some(a),
                    (Bin::And, Some(m), _) if m == all => return Some(b),
                    (Bin::Or, _, Some(m)) if m == all => return Some(b),
                    (Bin::Or, Some(m), _) if m == all => return Some(a),
                    (Bin::And | Bin::Or, _, _) if a == b => return Some(a),
                    (Bin::Sub | Bin::Xor, _, _) if a == b => return Some(self.k(ty, bits, 0)),
                    _ => {}
                }
                // Only a constant logical right shift proves the upper bits zero.
                // Keep the explicit half-word form under BARE_HIGH_HALVES control.
                if bits == 32 && op == Bin::And {
                    for (value, keep) in [(a, kb), (b, ka)] {
                        let (V::Inst(j), Some(keep)) = (value, keep) else { continue };
                        let Op::Bin(Bin::LShr, _, by) = self.insts[j as usize].op else { continue };
                        let Some((32, n @ 1..=31)) = self.int_k(by) else { continue };
                        if (n, keep) != (16, 0xffff) && (all >> n) & !keep == 0 {
                            return Some(value);
                        }
                    }
                }
                // Reassociate constant pairs under `fast_fp`: `(x op k1) op k2 -> x op (k1 op k2)`.
                if self.fast_fp && matches!(op, Bin::Add | Bin::And | Bin::Or | Bin::Xor) {
                    let (inner_v, k2) = match (ka, kb) {
                        (None, Some(k)) => (a, k),
                        (Some(k), None) => (b, k),
                        _ => return None,
                    };
                    if let V::Inst(j) = inner_v
                        && let Op::Bin(op2, x, y) = self.insts[j as usize].op
                        && op2 == op
                    {
                        let pair = match (self.int_k(x), self.int_k(y)) {
                            (None, Some((_, k1))) => Some((x, k1)),
                            (Some((_, k1)), None) => Some((y, k1)),
                            _ => None,
                        };
                        if let Some((base, k1)) = pair {
                            let combined = match op {
                                Bin::Add => k1.wrapping_add(k2) & all,
                                Bin::And => k1 & k2,
                                Bin::Or => k1 | k2,
                                Bin::Xor => k1 ^ k2,
                                _ => unreachable!(),
                            };
                            if matches!(op, Bin::Add | Bin::Or | Bin::Xor) && combined == 0 {
                                return Some(base);
                            }
                            if op == Bin::And && combined == all {
                                return Some(base);
                            }
                            if op == Bin::And && combined == 0 {
                                return Some(self.k(ty, bits, 0));
                            }
                            let kc = self.k(ty, bits, combined);
                            self.insts[i as usize].op = Op::Bin(op, base, kc);
                            *changed = true;
                        }
                    }
                }
                None
            }
            Op::Cmp(p, a, b) if p <= pred::TRUE => {
                // Two float constants compare one way (`v_mul_legacy` asks
                // whether its constant factor is zero).
                let (V::Const(x), V::Const(y)) = (a, b) else {
                    return None;
                };
                let (Const::Float(x), Const::Float(y)) =
                    (&self.consts[x as usize].1, &self.consts[y as usize].1)
                else {
                    return None;
                };
                let (x, y) = (f32::from_bits(*x), f32::from_bits(*y));
                let unordered = x.is_nan() || y.is_nan();
                // Bits 0-2 of a predicate: equal, greater, less; bit 3:
                // or unordered.
                let holds = if unordered {
                    p & 8 != 0
                } else {
                    (p & 1 != 0 && x == y) || (p & 2 != 0 && x > y) || (p & 4 != 0 && x < y)
                };
                Some(self.bool(holds))
            }
            Op::Cmp(p, a, b) => {
                if !(pred::EQ..=pred::SLE).contains(&p) {
                    return None;
                }
                let holds = |x: u64, y: u64, bits: u32| {
                    let (sx, sy) = (signed(bits, x), signed(bits, y));
                    match p {
                        pred::EQ => x == y,
                        pred::NE => x != y,
                        pred::IUGT => x > y,
                        pred::IUGE => x >= y,
                        pred::IULT => x < y,
                        pred::IULE => x <= y,
                        pred::SGT => sx > sy,
                        pred::SGE => sx >= sy,
                        pred::SLT => sx < sy,
                        _ => sx <= sy,
                    }
                };
                if let (Some((bits, x)), Some((_, y))) = (self.int_k(a), self.int_k(b)) {
                    return Some(self.bool(holds(x, y, bits)));
                }
                if a == b {
                    return Some(self.bool(holds(0, 0, 32)));
                }
                // A bit widened and tested again is the bit.
                if p == pred::NE
                    && self.int_k(b).is_some_and(|k| k.1 == 0)
                    && let V::Inst(z) = a
                    && let Op::Cast(Cast::ZExt, x) = self.insts[z as usize].op
                    && self.type_of(x) == ty
                {
                    return Some(x);
                }
                None
            }
            Op::Select(mut c, mut t, mut f) => {
                if let Some((_, c)) = self.int_k(c) {
                    return Some(if c != 0 { t } else { f });
                }
                let mut inner = false;
                // `select (xor c, true), t, f` -> `select c, f, t`.
                if let V::Inst(ci) = c
                    && let Op::Bin(Bin::Xor, x, y) = self.insts[ci as usize].op
                {
                    let flipped = match (self.int_k(x), self.int_k(y)) {
                        (None, Some((1, 1))) => Some(x),
                        (Some((1, 1)), None) => Some(y),
                        _ => None,
                    };
                    if let Some(orig_c) = flipped {
                        c = orig_c;
                        std::mem::swap(&mut t, &mut f);
                        inner = true;
                    }
                }
                // Under the same condition an inner select is one of its
                // operands (two guarded writes of one register in a row).
                while let V::Inst(x) = t
                    && let Op::Select(c2, t2, _) = self.insts[x as usize].op
                    && c2 == c
                {
                    (t, inner) = (t2, true);
                }
                while let V::Inst(x) = f
                    && let Op::Select(c2, _, f2) = self.insts[x as usize].op
                    && c2 == c
                {
                    (f, inner) = (f2, true);
                }
                if t == f {
                    return Some(t);
                }
                if self.int_bits(ty) == Some(1) {
                    let kt = self.int_k(t).map(|k| k.1);
                    let kf = self.int_k(f).map(|k| k.1);
                    match (kt, kf) {
                        (Some(1), Some(0)) => return Some(c),
                        (Some(0), Some(1)) => {
                            let one = self.bool(true);
                            self.insts[i as usize].op = Op::Bin(Bin::Xor, c, one);
                            *changed = true;
                            return None;
                        }
                        (_, Some(0)) => {
                            self.insts[i as usize].op = Op::Bin(Bin::And, c, t);
                            *changed = true;
                            return None;
                        }
                        (Some(1), _) => {
                            self.insts[i as usize].op = Op::Bin(Bin::Or, c, f);
                            *changed = true;
                            return None;
                        }
                        _ => {}
                    }
                }
                if self.types[ty.0 as usize] == TypeDef::Float
                    && self.float_k(t).is_some_and(|k| k.to_bits() == 0)
                    && let V::Inst(m_id) = f
                    && self.insts[m_id as usize].ty == ty
                    && let Op::Bin(Bin::Mul, ma, mb) = self.insts[m_id as usize].op
                {
                    let eq_zero_operand = |m: &Self, v: V| -> Option<V> {
                        let V::Inst(ci) = v else { return None };
                        let Op::Cmp(pred::OEQ, x, y) = m.insts[ci as usize].op else {
                            return None;
                        };
                        if m.float_k(y).is_some_and(|k| k == 0.0) {
                            Some(x)
                        } else if m.float_k(x).is_some_and(|k| k == 0.0) {
                            Some(y)
                        } else {
                            None
                        }
                    };
                    // Each rule below gives the select's own value, the sign of a zero
                    // product included: a finite or nonzero factor alone does not, as
                    // `-3 * 0` is -0 where the select gives +0.
                    if let Some(z_arg) = eq_zero_operand(self, c)
                        && (z_arg == ma || z_arg == mb)
                    {
                        // Half-finite legacy_mul: `select(fcmp oeq z_arg, 0.0, 0.0, fmul(ma, mb))`.
                        if self.is_provably_nonzero_finite_f32(z_arg) {
                            return Some(f);
                        }
                        if self.legacy_product_is_exact(ma, mb, Some(z_arg)) {
                            return Some(f);
                        }
                    } else if let V::Inst(oi) = c
                        && let Op::Bin(Bin::Or, c1, c2) = self.insts[oi as usize].op
                        && let (Some(z1), Some(z2)) =
                            (eq_zero_operand(self, c1), eq_zero_operand(self, c2))
                        && ((z1 == ma && z2 == mb) || (z1 == mb && z2 == ma))
                    {
                        // Full legacy_mul: `select(or(fcmp oeq a, 0.0, fcmp oeq b, 0.0), 0.0, fmul(a, b))`.
                        let nz_a = self.is_provably_nonzero_finite_f32(ma);
                        let nz_b = self.is_provably_nonzero_finite_f32(mb);
                        if nz_a && nz_b {
                            return Some(f);
                        }
                        // A proven nonzero factor already removes its comparison.
                        let single = if nz_a { Some(mb) } else if nz_b { Some(ma) } else { None };
                        if self.legacy_product_is_exact(ma, mb, single) {
                            return Some(f);
                        }
                        let (c_ma, c_mb) = if z1 == ma { (c1, c2) } else { (c2, c1) };
                        if nz_a {
                            c = c_mb;
                            inner = true;
                        } else if nz_b {
                            c = c_ma;
                            inner = true;
                        }
                    }
                }
                if inner {
                    self.insts[i as usize].op = Op::Select(c, t, f);
                    *changed = true;
                }
                None
            }
            Op::Cast(op, x) => {
                let from = self.type_of(x);
                let through = match x {
                    V::Inst(y) => match self.insts[y as usize].op {
                        Op::Cast(op2, z) => Some((op2, z)),
                        _ => None,
                    },
                    _ => None,
                };
                match op {
                    Cast::Bitcast => {
                        if from == ty {
                            return Some(x);
                        }
                        // There and back: the bits are the same.
                        if let Some((Cast::Bitcast, z)) = through
                            && self.type_of(z) == ty
                        {
                            return Some(z);
                        }
                        let is_i32_f32_pair = (self.int_bits(from) == Some(32)
                            && self.types[ty.0 as usize] == TypeDef::Float)
                            || (self.types[from.0 as usize] == TypeDef::Float
                                && self.int_bits(ty) == Some(32));
                        if is_i32_f32_pair
                            && let V::Inst(s) = x
                            && let Op::Select(c, a, b) = self.insts[s as usize].op
                            && self.can_free_bitcast(a, from, ty)
                            && self.can_free_bitcast(b, from, ty)
                        {
                            let a2 = self.free_bitcast(a, from, ty).expect("pre-checked a");
                            let b2 = self.free_bitcast(b, from, ty).expect("pre-checked b");
                            self.insts[i as usize].op = Op::Select(c, a2, b2);
                            *changed = true;
                            return None;
                        }
                        self.const_bitcast(x, from, ty)
                    }
                    Cast::ZExt | Cast::SExt | Cast::Trunc => {
                        let to = self.int_bits(ty)?;
                        if let Some((bits, k)) = self.int_k(x) {
                            let k = if op == Cast::SExt {
                                signed(bits, k) as u64
                            } else {
                                k
                            };
                            return Some(self.k(ty, to, k));
                        }
                        // Widened and narrowed again.
                        if op == Cast::Trunc
                            && let Some((Cast::ZExt | Cast::SExt, z)) = through
                            && self.type_of(z) == ty
                        {
                            return Some(z);
                        }
                        None
                    }
                    _ => None,
                }
            }
            Op::Call(f, ref args) if self.fast_fp => {
                let name = self.funcs[f as usize].name.as_str();
                match (name, args.as_slice()) {
                    ("dx.op.tertiary.f32", &[opcode, a, b, c])
                        if self.int_value(opcode) == Some(46) =>
                    {
                        let fa = self.f32_value(a).filter(|x| x.is_finite());
                        let fb = self.f32_value(b).filter(|x| x.is_finite());
                        let fc = self.f32_value(c).filter(|x| x.is_finite());
                        if let (Some(x), Some(y), Some(z)) = (fa, fb, fc) {
                            let r = x.mul_add(y, z);
                            if r.is_finite() {
                                return Some(self.f32(r.to_bits()));
                            }
                        }
                        if !self.fast_fp_strict && (fa == Some(0.0) || fb == Some(0.0)) {
                            return Some(c);
                        }
                        if fa == Some(1.0) {
                            self.insts[i as usize].op = Op::Bin(Bin::Add, b, c);
                            *changed = true;
                            return None;
                        }
                        if fb == Some(1.0) {
                            self.insts[i as usize].op = Op::Bin(Bin::Add, a, c);
                            *changed = true;
                            return None;
                        }
                        if fc == Some(0.0) {
                            self.insts[i as usize].op = Op::Bin(Bin::Mul, a, b);
                            *changed = true;
                            return None;
                        }
                        None
                    }
                    ("dx.op.binary.f32", &[opcode, a, b]) => {
                        let op = self.int_value(opcode);
                        if !matches!(op, Some(35 | 36)) {
                            return None;
                        }
                        if a == b {
                            return Some(a);
                        }
                        if let (Some(x), Some(y)) = (
                            self.f32_value(a).filter(|v| v.is_finite()),
                            self.f32_value(b).filter(|v| v.is_finite()),
                        ) {
                            let r = if op == Some(35) { x.max(y) } else { x.min(y) };
                            return Some(self.f32(r.to_bits()));
                        }
                        None
                    }
                    ("dx.op.unary.f32", &[opcode, a]) => {
                        let op = self.int_value(opcode);
                        if op == Some(7) {
                            if let Some(x) = self.f32_value(a).filter(|v| v.is_finite()) {
                                return Some(self.f32(x.clamp(0.0, 1.0).to_bits()));
                            }
                            if let V::Inst(inner) = a
                                && let Op::Call(inner_f, ref inner_args) =
                                    self.insts[inner as usize].op
                                && self.funcs[inner_f as usize].name == "dx.op.unary.f32"
                                && inner_args.len() == 2
                                && self.int_value(inner_args[0]) == Some(7)
                            {
                                return Some(a);
                            }
                        } else if op == Some(6)
                            && let Some(x) = self.f32_value(a).filter(|v| v.is_finite())
                        {
                            return Some(self.f32(x.abs().to_bits()));
                        }
                        None
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// What kind of instruction `i` is for merging.
    fn class(&self, effects: &[Effect], i: u32) -> Effect {
        match &self.insts[i as usize].op {
            Op::Bin(..)
            | Op::Cast(..)
            | Op::Cmp(..)
            | Op::Select(..)
            | Op::Extract(..)
            | Op::Gep(..) => Effect::Pure,
            Op::Load(p) => {
                // A constant table reads the same whatever is stored.
                let base = match *p {
                    V::Inst(g) => match &self.insts[g as usize].op {
                        Op::Gep(_, base, _) => *base,
                        _ => *p,
                    },
                    _ => *p,
                };
                // A constant table reads the same whatever is stored (not a thread's
                // own variable, `Module::private_global`).
                match base {
                    V::Global(g) if self.globals[g as usize].is_constant_table() => Effect::Pure,
                    _ => Effect::Reads,
                }
            }
            Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => Effect::Writes,
            Op::Phi(_) => Effect::Lanes,
            Op::Call(f, _) => effects[*f as usize],
        }
    }

    /// Whether the program holds a store to a buffer or an atomic (texture
    /// stores change no buffer).
    fn stores_to_buffers(&self) -> bool {
        let is_store: Vec<bool> = self
            .funcs
            .iter()
            .map(|f| {
                let name = f.name.strip_prefix("dx.op.").unwrap_or(&f.name);
                name.starts_with("bufferStore")
                    || name.starts_with("rawBufferStore")
                    || name.starts_with("atomic")
            })
            .collect();
        if !is_store.iter().any(|&s| s) {
            return false;
        }
        self.blocks.iter().flat_map(|blk| &blk.body).any(|&i| {
            matches!(self.insts[i as usize].op, Op::Call(f, _) if is_store[f as usize])
        })
    }

    fn fixed_funcs(&self) -> FixedFuncs {
        let mut buf_load = Vec::with_capacity(self.funcs.len());
        let mut annotate = None;
        let mut binding = None;
        for (idx, f) in self.funcs.iter().enumerate() {
            let name = f.name.as_str();
            let short = name.strip_prefix("dx.op.").unwrap_or(name);
            buf_load.push(short.starts_with("rawBufferLoad") || short.starts_with("bufferLoad"));
            if name == "dx.op.annotateHandle" {
                annotate = Some(idx as u32);
            } else if name == "dx.op.createHandleFromBinding" {
                binding = Some(idx as u32);
            }
        }
        FixedFuncs { buf_load, annotate, binding }
    }

    /// [`FIXED`]: whether `i` reads a buffer the program cannot change:
    /// any buffer read where the program stores to none (`every`), else a
    /// read of one of the host's own tables, which no view of the title's
    /// lies in.
    fn fixed_read(&self, i: u32, every: bool, ff: &FixedFuncs) -> bool {
        let call = |v: V, expected_fn: Option<u32>| -> Option<&[V]> {
            let target = expected_fn?;
            let V::Inst(a) = v else { return None };
            let Op::Call(f, args) = &self.insts[a as usize].op else {
                return None;
            };
            (*f == target).then_some(&args[..])
        };
        let Op::Call(f, args) = &self.insts[i as usize].op else {
            return false;
        };
        if !ff.buf_load[*f as usize] {
            return false;
        }
        if every {
            return true;
        }
        // The handle's binding: (first, last, space, class), class 0 an SRV.
        let binding = || -> Option<bool> {
            let annotated = call(*args.get(1)?, ff.annotate)?;
            let made = call(*annotated.get(1)?, ff.binding)?;
            let V::Const(bind) = *made.get(1)? else {
                return None;
            };
            let Const::Aggregate(fields) = &self.consts[bind as usize].1 else {
                return None;
            };
            let field = |n: usize| match self.consts[*fields.get(n)? as usize].1 {
                Const::Int(x) => Some(x as u64 & 0xffff_ffff),
                _ => None,
            };
            let tables = [SLOT_TABLES, SLOT_SHIFTS, SLOT_STRIDES].map(u64::from);
            Some(tables.contains(&field(0)?) && field(2)? == u64::from(ROOT_CBV_SPACE) && field(3)? == 0)
        };
        binding().unwrap_or(false)
    }

    /// Per instruction: how the handles `createHandleFromHeap` makes with it as their index
    /// take it, [`UNIFORM_INDEX`] and [`NON_UNIFORM_INDEX`] (0: none does).
    ///
    /// A buffer's size query gets a handle of its own with a non-uniform index (the lowering's
    /// `size_view_handle`: AMD's `amdxc64` crashes, null read at 0x8, when a `getDimensions`
    /// shares a uniform heap handle with the buffer's loads). Its index is computed apart from
    /// the loads' handle's, the same way: one value for both, after a merge of the two, crashes
    /// the same compiler again (22 compute programs of the title on an RX 9070 XT, 25.x
    /// drivers). [`Self::merge`] keeps two such indices apart.
    fn heap_index_kinds(&self) -> Vec<u8> {
        let mut kinds = vec![0u8; self.insts.len()];
        for &i in self.blocks.iter().flat_map(|b| b.phis.iter().chain(&b.body)) {
            let Op::Call(f, args) = &self.insts[i as usize].op else { continue };
            if !self.funcs[*f as usize].name.starts_with("dx.op.createHandleFromHeap") {
                continue;
            }
            // (opcode, index, samplerHeap, nonUniformIndex)
            let (Some(&V::Inst(index)), Some(&flag)) = (args.get(1), args.get(3)) else {
                continue;
            };
            kinds[index as usize] |= match self.int_k(flag) {
                Some((_, 0)) => UNIFORM_INDEX,
                _ => NON_UNIFORM_INDEX,
            };
        }
        kinds
    }

    /// `x` where `v` is the first lane's read (`dx.op.waveReadLaneFirst.*`) of `x`.
    fn first_lane_of(&self, v: V) -> Option<V> {
        let V::Inst(i) = v else { return None };
        let Op::Call(f, args) = &self.insts[i as usize].op else {
            return None;
        };
        match &args[..] {
            &[op, x]
                if self.funcs[*f as usize]
                    .name
                    .starts_with("dx.op.waveReadLaneFirst.")
                    && self.int_k(op) == Some((32, 118)) =>
            {
                Some(x)
            }
            _ => None,
        }
    }

    /// Per instruction, whether it is a `createHandleFromHeap` feeding a `getDimensions`
    /// query (directly or through `annotateHandle`, `Phi`, or `Select`). Such handles retain
    /// their non-uniform mark to avoid AMD `amdxc64` crashes and preserve `heap_index_kinds`
    /// separation.
    fn sized_heap_handles(&self) -> Vec<bool> {
        let mut sized = vec![false; self.insts.len()];
        let mut visited = vec![false; self.insts.len()];
        let mut work = Vec::new();
        for &i in self.blocks.iter().flat_map(|b| b.phis.iter().chain(&b.body)) {
            let Op::Call(f, args) = &self.insts[i as usize].op else {
                continue;
            };
            if !self.funcs[*f as usize].name.starts_with("dx.op.getDimensions") {
                continue;
            }
            if let Some(V::Inst(hi)) = args.get(1).copied()
                && !visited[hi as usize]
            {
                visited[hi as usize] = true;
                work.push(hi);
            }
        }
        while let Some(hi) = work.pop() {
            match &self.insts[hi as usize].op {
                Op::Call(g, a) => match self.funcs[*g as usize].name.as_str() {
                    "dx.op.annotateHandle" => {
                        if let Some(V::Inst(src)) = a.get(1).copied()
                            && !visited[src as usize]
                        {
                            visited[src as usize] = true;
                            work.push(src);
                        }
                    }
                    "dx.op.createHandleFromHeap" => {
                        sized[hi as usize] = true;
                    }
                    _ => {}
                },
                Op::Phi(incoming) => {
                    for &(v, _) in incoming {
                        if let V::Inst(src) = v
                            && !visited[src as usize]
                        {
                            visited[src as usize] = true;
                            work.push(src);
                        }
                    }
                }
                Op::Select(_, t, f) => {
                    for &v in [t, f] {
                        if let V::Inst(src) = v
                            && !visited[src as usize]
                        {
                            visited[src as usize] = true;
                            work.push(src);
                        }
                    }
                }
                _ => {}
            }
        }
        sized
    }

    /// Fixed-point wave-uniformity analysis across the dominator tree and natural loops.
    /// Returns `None` if the reachable CFG is irreducible (contains a non-back-edge cycle),
    /// so wave-uniform folding never mis-analyzes irreducible loops.
    fn wave_uniform(&self) -> Option<WaveUniform<'_>> {
        let n = self.blocks.len();
        let tree = self.dominator_tree();
        let mut idom = vec![usize::MAX; n];
        idom[0] = 0;
        for &b in &tree.order {
            for &c in &tree.children[b] {
                idom[c] = b;
            }
        }
        let mut block_of = vec![usize::MAX; self.insts.len()];
        for &b in &tree.order {
            for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                block_of[i as usize] = b;
            }
        }
        let uni = block_of.iter().map(|&b| b != usize::MAX).collect();
        let mut u = WaveUniform {
            m: self,
            block_of,
            preds: tree.preds,
            idom,
            loops: Vec::new(),
            parted: Vec::new(),
            uni,
        };
        // Hecht-Ullman reducibility check: the reachable CFG is reducible iff
        // removing all dominator back-edges leaves a DAG.
        let mut color = vec![0u8; n];
        let mut dfs: Vec<(usize, usize)> = Vec::new();
        for &start in &tree.order {
            if color[start] != 0 {
                continue;
            }
            color[start] = 1;
            dfs.push((start, 0));
            while let Some((cur, idx)) = dfs.last_mut() {
                let b = *cur;
                let succs: [Option<usize>; 2] = match self.blocks[b].term {
                    Some(Term::Br(t)) => [Some(t), None],
                    Some(Term::CondBr(_, t, f)) => [Some(t), Some(f)],
                    _ => [None, None],
                };
                if *idx < 2 {
                    let s_opt = succs[*idx];
                    *idx += 1;
                    if let Some(s) = s_opt
                        && !u.dominates(s, b)
                    {
                        if color[s] == 1 {
                            return None;
                        }
                        if color[s] == 0 {
                            color[s] = 1;
                            dfs.push((s, 0));
                        }
                    }
                } else {
                    color[b] = 2;
                    dfs.pop();
                }
            }
        }
        for &h in &tree.order {
            let latches: Vec<usize> = u.preds[h]
                .iter()
                .copied()
                .filter(|&p| u.dominates(h, p))
                .collect();
            if latches.is_empty() {
                continue;
            }
            let mut body = vec![false; n];
            body[h] = true;
            let mut stack = latches;
            while let Some(x) = stack.pop() {
                if !body[x] {
                    body[x] = true;
                    stack.extend(&u.preds[x]);
                }
            }
            u.loops.push(body);
        }
        u.parted = vec![false; u.loops.len()];
        loop {
            let mut changed = false;
            for i in 0..self.insts.len() {
                if u.uni[i] && !u.op(i as u32) {
                    u.uni[i] = false;
                    changed = true;
                }
            }
            for l in 0..u.loops.len() {
                if !u.parted[l] && (0..n).any(|x| u.loops[l][x] && u.lane_branch(x).is_some()) {
                    u.parted[l] = true;
                    changed = true;
                }
            }
            if !changed {
                return Some(u);
            }
        }
    }

    /// Gate [`Self::fold_uniform_wave_reads`] by an explicit flag for race-free tests.
    #[cfg(test)]
    pub(crate) fn fold_uniform_wave_reads_with(&mut self, enabled: bool) -> bool {
        if enabled {
            self.fold_uniform_wave_reads()
        } else {
            false
        }
    }

    pub(crate) fn has_live_discard(&self) -> bool {
        let Some(&discard) = self.func_ids.get("dx.op.discard") else { return false };
        let reached = self.reached();
        self.blocks.iter().enumerate().any(|(b, block)| {
            reached[b] && block.body.iter().any(|&id| {
                matches!(&self.insts[id as usize].op, Op::Call(f, args)
                    if *f == discard && self.int_value(args[1]) != Some(0))
            })
        })
    }

    /// Whether every reachable instruction in this module is free of
    /// pixel-shader side effects that make `ForceEarlyDepthStencil`
    /// (`flags::EARLY_DEPTH`) unsound: discards (raw or synthesized),
    /// buffer/texture stores, atomics, ray queries / inline tracing,
    /// and coverage/depth/stencil exports.
    pub(crate) fn safe_for_early_depth(&self) -> bool {
        let reached = self.reached();
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &id in blk.phis.iter().chain(&blk.body) {
                let f = match &self.insts[id as usize].op {
                    Op::Call(f, _) => f,
                    // Only a store rooted in our own mutable private global is
                    // known not to affect another invocation. Unknown pointers
                    // and memory atomics conservatively block recovery.
                    Op::Store(V::Global(g), _) if self.globals[*g as usize].mutable
                        && self.globals[*g as usize].space == 0 => continue,
                    Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => return false,
                    _ => continue,
                };
                let full = self.funcs[*f as usize].name.as_str();
                let name = full.strip_prefix("dx.op.").unwrap_or(full);
                if name == "discard"
                    || name.starts_with("discard.")
                    || name.starts_with("rawBufferStore")
                    || name.starts_with("bufferStore")
                    || name.starts_with("bufferUpdateCounter")
                    || name.starts_with("textureStore")
                    || name.starts_with("writeSamplerFeedback")
                    || name.starts_with("atomicBinOp")
                    || name.starts_with("atomicCompareExchange")
                    || name.starts_with("allocateRayQuery")
                    || name.starts_with("rayQuery")
                    || name.starts_with("traceRay")
                    || name.starts_with("coverage")
                    || name.starts_with("outputDepth")
                    || name.starts_with("outputStencil")
                    || name.starts_with("outputCoverage")
                {
                    return false;
                }
            }
        }
        true
    }

    /// [`FOLD`]: folds `waveReadLaneFirst(x)` to `x` when `x` is wave-uniform, and clears
    /// redundant `nonUniformIndex` marks on non-sized `createHandleFromHeap` calls with
    /// wave-uniform indices (preserving `heap_index_kinds` separation and respecting
    /// `self.keep_non_uniform` for `CINDER_HEAP_NONUNIFORM`).
    fn fold_uniform_wave_reads(&mut self) -> bool {
        if self.blocks.is_empty() {
            return false;
        }
        let (repl, heap) = {
            let Some(u) = self.wave_uniform() else {
                return false;
            };
            let sized = self.sized_heap_handles();
            let mut repl: Vec<Option<V>> = vec![None; self.insts.len()];
            let mut handle_users: Vec<Vec<u32>> = vec![Vec::new(); self.insts.len()];
            for (i, &b) in u.block_of.iter().enumerate() {
                if b == usize::MAX {
                    continue;
                }
                for_each_operand(&self.insts[i].op, |v| {
                    if let V::Inst(src) = v {
                        handle_users[src as usize].push(i as u32);
                    }
                });
            }
            let handle_escapes = |h_id: usize, index: V| -> bool {
                let mut seen: std::collections::HashSet<usize> = std::collections::HashSet::new();
                let mut work = vec![h_id];
                seen.insert(h_id);
                while let Some(cur) = work.pop() {
                    for &uid in &handle_users[cur] {
                        let u_idx = uid as usize;
                        let ub = u.block_of[u_idx];
                        if ub == usize::MAX || !u.is_u(index, ub) {
                            return true;
                        }
                        match &self.insts[u_idx].op {
                            Op::Phi(_) | Op::Select(_, _, _) => return true,
                            Op::Call(g, _)
                                if self.funcs[*g as usize].name == "dx.op.annotateHandle" =>
                            {
                                if seen.insert(u_idx) {
                                    work.push(u_idx);
                                }
                            }
                            _ => {}
                        }
                    }
                }
                false
            };

            let mut cand_heap: Vec<(usize, V)> = Vec::new();
            let mut kept_raw: Vec<V> = Vec::new();
            for (i, &b) in u.block_of.iter().enumerate() {
                if b == usize::MAX {
                    continue;
                }
                let Op::Call(f, args) = &self.insts[i].op else {
                    continue;
                };
                if let Some(x) = self.first_lane_of(V::Inst(i as u32))
                    && u.is_u(x, b)
                {
                    repl[i] = Some(x);
                } else if self.funcs[*f as usize].name == "dx.op.createHandleFromHeap"
                    && let &[_, index, _, per_lane] = &args[..]
                    && !matches!(self.int_k(per_lane), Some((_, 0)))
                {
                    if !self.keep_non_uniform
                        && self.int_k(per_lane) == Some((1, 1))
                        && !sized[i]
                        && u.is_u(index, b)
                        && !handle_escapes(i, index)
                    {
                        cand_heap.push((i, index));
                    } else {
                        kept_raw.push(index);
                    }
                }
            }
            let kept_non_uniform_indices: std::collections::HashSet<V> = kept_raw
                .into_iter()
                .map(|index| resolve(&repl, index))
                .collect();
            let heap: Vec<usize> = cand_heap
                .into_iter()
                .filter(|&(_, index)| !kept_non_uniform_indices.contains(&resolve(&repl, index)))
                .map(|(i, _)| i)
                .collect();
            (repl, heap)
        };
        if !heap.is_empty() {
            let no = self.bool(false);
            for &i in &heap {
                if let Op::Call(_, args) = &mut self.insts[i].op {
                    args[3] = no;
                }
            }
        }
        if repl.iter().all(Option::is_none) {
            return !heap.is_empty();
        }
        let (blocks, insts) = (&mut self.blocks, &mut self.insts);
        for blk in blocks.iter_mut() {
            blk.body.retain(|&i| repl[i as usize].is_none());
            if let Some(Term::CondBr(c, t, f)) = blk.term {
                blk.term = Some(Term::CondBr(resolve(&repl, c), t, f));
            }
        }
        for blk in blocks.iter() {
            for &i in blk.phis.iter().chain(&blk.body) {
                map_operands(&mut insts[i as usize].op, |v| resolve(&repl, v));
            }
        }
        true
    }

    // vodka #4113: keep selected expressions in the current block's CSE table.
    fn cse_local_extra(&self, i: u32, mode: u8) -> bool {
        if mode == 0 {
            return false;
        }
        match &self.insts[i as usize].op {
            Op::Call(f, _) if mode & 1 != 0 => {
                let name = self.funcs[*f as usize].name.as_str();
                name == "dx.op.createHandleFromBinding" || name == "dx.op.annotateHandle"
            }
            Op::Bin(Bin::And | Bin::Or | Bin::Xor, _, _) if mode & 2 != 0 => {
                matches!(self.types[self.insts[i as usize].ty.0 as usize], TypeDef::Int(1))
            }
            _ => false,
        }
    }

    /// [`FOLD`], [`REUSE`], [`FACTS`], [`LOADS`] and [`FIXED`]: one walk over the
    /// dominator tree. Returns whether anything changed.
    fn merge(&mut self, passes: u32, effects: &[Effect], local_mode: u8) -> bool {
        if self.blocks.is_empty() {
            return false;
        }
        self.merge_on_tree(passes, effects, local_mode, &self.dominator_tree())
    }

    // No branch target or function declaration changes in a merge. Placement
    // can reuse both analyses until it gives control back to CFG cleanup.
    fn merge_on_tree(&mut self, passes: u32, effects: &[Effect], local_mode: u8, tree: &Tree) -> bool {
        let mut index_kinds = self.heap_index_kinds();
        // Two values that index handles of different kinds stay two (see
        // `heap_index_kinds`); a merge makes the kept one index both kinds.
        let kinds_apart = |kinds: &[u8], i: u32, first: V| {
            let V::Inst(f) = first else { return false };
            let (a, b) = (kinds[i as usize], kinds[f as usize]);
            a != 0 && b != 0 && a != b
        };
        // A value kept apart from the first of its key (by kind, above) is the
        // first of its own kind for that key: later equal values of that kind
        // merge into it rather than each staying apart. One map for `known`
        // (undone as the walk leaves a block, like `known`), one for the
        // block's reads and one for its joins (both cleared with theirs).
        let mut alt_known: FxHashMap<(u32, u8), u32> = FxHashMap::default();
        let mut alt_known_undo: Vec<(u32, u8)> = Vec::new();
        let mut alt_read: FxHashMap<(u32, u8), u32> = FxHashMap::default();
        let mut alt_joins: FxHashMap<(u32, u8), u32> = FxHashMap::default();
        let fixed = (passes & FIXED != 0).then(|| (!self.stores_to_buffers(), self.fixed_funcs()));
        let strict_out = (self.fast_fp && passes & FOLD != 0).then(|| self.strict_output_insts());
        let mut repl: Vec<Option<V>> = vec![None; self.insts.len()];
        let mut changed = false;
        // Joins of one value: until none is left (one gone can leave
        // another with one value).
        if passes & FOLD != 0 {
            let mut again = true;
            while again {
                again = false;
                for &b in &tree.order {
                    for &p in &self.blocks[b].phis {
                        if repl[p as usize].is_some() {
                            continue;
                        }
                        let Op::Phi(incoming) = &self.insts[p as usize].op else {
                            continue;
                        };
                        let mut one = None;
                        let mut same = true;
                        for &(v, _) in incoming {
                            let v = resolve(&repl, v);
                            if v == V::Inst(p) {
                                continue;
                            }
                            match one {
                                None => one = Some(v),
                                Some(o) if o == v => {}
                                Some(_) => same = false,
                            }
                        }
                        if let (true, Some(v)) = (same, one) {
                            repl[p as usize] = Some(v);
                            again = true;
                            changed = true;
                        }
                    }
                }
            }
        }
        // The values every path to the block being walked has computed
        // (those of the blocks above it in the tree, and its own so far).
        let mut known = InstSet::default();
        // Unlike reads, pure local expressions survive stores. Never publish
        // them to descendants or put their slots on the dominator undo stack.
        let mut local = InstSet::default();
        let mut known_undo: Vec<(u64, u32)> = Vec::new();
        // The reads of the block being walked since its last store.
        let mut read = InstSet::default();
        let mut facts = Facts::new(self.insts.len());
        let mut joins: FxHashMap<Vec<(usize, V)>, V> = FxHashMap::default();
        let (yes, no) = (self.bool(true), self.bool(false));
        enum Step {
            Enter(usize),
            Leave(usize, usize, usize, usize),
        }
        let mut steps = vec![Step::Enter(0)];
        while let Some(step) = steps.pop() {
            let b = match step {
                Step::Enter(b) => b,
                Step::Leave(known_mark, bits_mark, cmp_mark, alt_mark) => {
                    for (hash, idx) in known_undo.drain(known_mark..) {
                        known.remove(hash, idx);
                    }
                    for key in alt_known_undo.drain(alt_mark..) {
                        alt_known.remove(&key);
                    }
                    for idx in facts.bits_undo.drain(bits_mark..) {
                        facts.bits[idx as usize] = 0;
                    }
                    for k in facts.compares_undo.drain(cmp_mark..) {
                        facts.compares.remove(&k);
                    }
                    continue;
                }
            };
            local.clear();
            let known_mark = known_undo.len();
            let bits_mark = facts.bits_undo.len();
            let cmp_mark = facts.compares_undo.len();
            let alt_mark = alt_known_undo.len();
            // Reached from one block alone, by one side of its branch: the
            // condition is that side's, here and in every block below.
            if passes & FACTS != 0
                && let [p] = tree.preds[b][..]
                && let Some(Term::CondBr(c, t, f)) = self.blocks[p].term
                && t != f
            {
                self.learn(resolve(&repl, c), b == t, &mut facts, 8);
            }
            let has_bits = !facts.bits_undo.is_empty();
            let known_bit = |facts_bits: &[u8], v: V| match v {
                V::Inst(idx) => match facts_bits[idx as usize] {
                    2 => yes,
                    1 => no,
                    _ => v,
                },
                _ => v,
            };
            read.clear();
            alt_read.clear();
            // Two joins of the same values from the same blocks are one.
            if passes & REUSE != 0 && self.blocks[b].phis.len() > 1 {
                joins.clear();
                alt_joins.clear();
                for &p in &self.blocks[b].phis {
                    if repl[p as usize].is_some() {
                        continue;
                    }
                    let ty = self.insts[p as usize].ty;
                    let Op::Phi(incoming) = &self.insts[p as usize].op else {
                        continue;
                    };
                    let mut key: Vec<(usize, V)> = Vec::with_capacity(incoming.len() + 1);
                    for &(v, from) in incoming {
                        key.push((from, resolve(&repl, v)));
                    }
                    key.sort_unstable();
                    // The type too: an undefined value of one type is not
                    // that of another.
                    key.push((ty.0 as usize, V::Global(u32::MAX)));
                    match joins.get(&key) {
                        Some(&first) if !kinds_apart(&index_kinds, p, first) => {
                            if let V::Inst(f) = first {
                                index_kinds[f as usize] |= index_kinds[p as usize];
                            }
                            repl[p as usize] = Some(first);
                            changed = true;
                        }
                        Some(&first) => {
                            // Apart by kind: the first of this kind, if any.
                            let V::Inst(f) = first else { unreachable!() };
                            let slot = (f, index_kinds[p as usize]);
                            match alt_joins.get(&slot) {
                                Some(&r) => {
                                    repl[p as usize] = Some(V::Inst(r));
                                    changed = true;
                                }
                                None => {
                                    alt_joins.insert(slot, p);
                                }
                            }
                        }
                        None => {
                            joins.insert(key, V::Inst(p));
                        }
                    }
                }
            }
            let body = std::mem::take(&mut self.blocks[b].body);
            let mut kept = Vec::with_capacity(body.len());
            for i in body {
                map_operands(&mut self.insts[i as usize].op, |v| {
                    let v = resolve(&repl, v);
                    if !has_bits {
                        return v;
                    }
                    let bit = known_bit(&facts.bits, v);
                    changed |= bit != v;
                    bit
                });
                if !facts.compares.is_empty()
                    && let Op::Cmp(p, x, y) = self.insts[i as usize].op
                    && let Some(&holds) = facts.compares.get(&(p, x, y))
                {
                    repl[i as usize] = Some(if holds { yes } else { no });
                    changed = true;
                    continue;
                }
                if passes & FOLD != 0
                    && let Some(v) = self.simplify(i, strict_out.as_deref(), &mut changed)
                {
                    repl[i as usize] = Some(v);
                    changed = true;
                    continue;
                }
                let class = self.class(effects, i);
                let unchanging = match class {
                    Effect::Pure => passes & REUSE != 0,
                    Effect::Reads => fixed
                        .as_ref()
                        .is_some_and(|(every, ff)| self.fixed_read(i, *every, ff)),
                    _ => false,
                };
                if unchanging {
                    let ctx = KeyCtx {
                        insts: &self.insts,
                        types: &self.types,
                        funcs: &self.funcs,
                        consts: &self.consts,
                        fast_fp: self.fast_fp,
                    };
                    let keep_local = self.cse_local_extra(i, local_mode);
                    let table = if keep_local { &mut local } else { &mut known };
                    match table.get_or_insert(&ctx, i) {
                        Lookup::Hit(first) if !kinds_apart(&index_kinds, i, first) => {
                            if let V::Inst(f) = first {
                                index_kinds[f as usize] |= index_kinds[i as usize];
                            }
                            repl[i as usize] = Some(first);
                            changed = true;
                            continue;
                        }
                        Lookup::Hit(first) => {
                            // Apart by kind: the first of this kind, if any.
                            let V::Inst(f) = first else { unreachable!() };
                            let slot = (f, index_kinds[i as usize]);
                            if let Some(&r) = alt_known.get(&slot) {
                                repl[i as usize] = Some(V::Inst(r));
                                changed = true;
                                continue;
                            }
                            alt_known.insert(slot, i);
                            alt_known_undo.push(slot);
                        }
                        Lookup::Inserted(hash) if !keep_local => known_undo.push((hash, i)),
                        Lookup::Inserted(_) => {}
                        Lookup::Unkeyable => {}
                    }
                }
                // Reads of memory, and wave operations (the same lanes run
                // the whole block): the block's own earlier one.
                if passes & LOADS != 0
                    && matches!(class, Effect::Reads | Effect::Lanes)
                    && let Lookup::Hit(first) = read.get_or_insert(
                        &KeyCtx {
                            insts: &self.insts,
                            types: &self.types,
                            funcs: &self.funcs,
                            consts: &self.consts,
                            fast_fp: self.fast_fp,
                        },
                        i,
                    )
                {
                    if !kinds_apart(&index_kinds, i, first) {
                        if let V::Inst(f) = first {
                            index_kinds[f as usize] |= index_kinds[i as usize];
                        }
                        repl[i as usize] = Some(first);
                        changed = true;
                        continue;
                    }
                    // Apart by kind: the first of this kind, if any.
                    let V::Inst(f) = first else { unreachable!() };
                    let slot = (f, index_kinds[i as usize]);
                    if let Some(&r) = alt_read.get(&slot) {
                        repl[i as usize] = Some(V::Inst(r));
                        changed = true;
                        continue;
                    }
                    alt_read.insert(slot, i);
                }
                if class == Effect::Writes {
                    read.clear();
                    alt_read.clear();
                }
                kept.push(i);
            }
            self.blocks[b].body = kept;
            if let Some(Term::CondBr(c, t, f)) = self.blocks[b].term {
                let c = resolve(&repl, c);
                let c = if has_bits { known_bit(&facts.bits, c) } else { c };
                self.blocks[b].term = Some(Term::CondBr(c, t, f));
            }
            steps.push(Step::Leave(known_mark, bits_mark, cmp_mark, alt_mark));
            for &c in tree.children[b].iter().rev() {
                steps.push(Step::Enter(c));
            }
        }
        if !changed {
            return false;
        }
        self.rewrite_values(&repl);
        true
    }

    fn rewrite_values(&mut self, repl: &[Option<V>]) {
        // Everything that read a replaced value reads its replacement
        // (joins read values from blocks walked after them).
        for blk in &mut self.blocks {
            blk.phis.retain(|&p| repl[p as usize].is_none());
            if let Some(Term::CondBr(c, t, f)) = blk.term {
                blk.term = Some(Term::CondBr(resolve(repl, c), t, f));
            }
        }
        let (blocks, insts) = (&self.blocks, &mut self.insts);
        for blk in blocks {
            for &i in blk.phis.iter().chain(&blk.body) {
                map_operands(&mut insts[i as usize].op, |v| resolve(repl, v));
            }
        }
    }

    /// [`FOLD`]: a branch on a constant goes one way. The side not taken
    /// loses the branching block's values at its joins, and so do the joins
    /// of blocks that nothing reaches any more. Returns whether a branch
    /// changed.
    fn prune(&mut self) -> bool {
        let mut changed = false;
        for b in 0..self.blocks.len() {
            let Some(Term::CondBr(c, t, f)) = self.blocks[b].term else {
                continue;
            };
            // Both sides one block: two edges into it, left as they are.
            if t == f {
                continue;
            }
            let Some((_, k)) = self.int_k(c) else {
                continue;
            };
            let (taken, not) = if k != 0 { (t, f) } else { (f, t) };
            self.blocks[b].term = Some(Term::Br(taken));
            changed = true;
            for n in 0..self.blocks[not].phis.len() {
                let p = self.blocks[not].phis[n];
                if let Op::Phi(incoming) = &mut self.insts[p as usize].op {
                    incoming.retain(|&(_, from)| from != b);
                }
            }
        }
        if !changed {
            return false;
        }
        let reached = self.reached();
        let (blocks, insts) = (&self.blocks, &mut self.insts);
        for (_, blk) in blocks.iter().enumerate().filter(|(b, _)| reached[*b]) {
            for &p in &blk.phis {
                if let Op::Phi(incoming) = &mut insts[p as usize].op {
                    incoming.retain(|&(_, from)| reached[from]);
                }
            }
        }
        true
    }

    /// The value `v` is the negation of: `x` where `v` is `xor x, true` (either way round).
    fn negated(&self, v: V) -> Option<V> {
        let V::Inst(i) = v else { return None };
        let Op::Bin(Bin::Xor, a, b) = self.insts[i as usize].op else {
            return None;
        };
        if self.int_k(b) == Some((1, 1)) {
            Some(a)
        } else if self.int_k(a) == Some((1, 1)) {
            Some(b)
        } else {
            None
        }
    }

    /// A branch on the negation of a condition goes on the condition itself, its two
    /// targets exchanged: `br (xor c, true), a, b` becomes `br c, b, a` (Clancy `323ac5194a`).
    /// AMD's DXIL compiler can miscompile negated-condition branches (missing direct sunlight).
    fn branch_on_plain_conditions(&mut self) -> bool {
        let mut changed = false;
        for b in 0..self.blocks.len() {
            let Some(Term::CondBr(mut c, mut t, mut f)) = self.blocks[b].term else {
                continue;
            };
            if t == f {
                continue;
            }
            let mut plain = false;
            for _ in 0..64 {
                let Some(x) = self.negated(c) else { break };
                c = x;
                std::mem::swap(&mut t, &mut f);
                plain = true;
            }
            if plain {
                self.blocks[b].term = Some(Term::CondBr(c, t, f));
                changed = true;
            }
        }
        changed
    }

    /// Simplifies the CFG in place by folding identical-target conditional
    /// branches (`CondBr(_, t, t)` -> `Br(t)`), threading empty phi-free
    /// trampolines into phi-free targets, and coalescing single-predecessor
    /// unconditional chains (`a: Br(b)` into `a`).
    fn simplify_cfg(&mut self, reached: Option<Vec<bool>>) -> bool {
        let n = self.blocks.len();
        if n <= 1 {
            return false;
        }
        let mut reached = reached.unwrap_or_else(|| self.reached());
        let mut pred_count = vec![0usize; n];
        for b in 0..n {
            if !reached[b] {
                continue;
            }
            for &s in successors(self.blocks[b].term).iter() {
                pred_count[s] += 1;
            }
        }
        let resolve_opt = |repl: &[Option<V>], v: V| -> V {
            if repl.is_empty() { v } else { resolve(repl, v) }
        };
        let mut repl: Vec<Option<V>> = Vec::new();
        let mut phi_marks = vec![0u32; self.insts.len()];
        let mut phi_gen = 0u32;
        let mut any_changed = false;
        let mut any_phi_replaced = false;

        loop {
            let mut round = false;

            // 1. Fold `CondBr(_, t, t)` -> `Br(t)` when every phi in `t`
            // agrees on a single incoming value for `b`.
            for b in 0..n {
                if !reached[b] {
                    continue;
                }
                let Some(Term::CondBr(_, t, f)) = self.blocks[b].term else {
                    continue;
                };
                if t != f {
                    continue;
                }
                let mut can_fold = true;
                for &p in &self.blocks[t].phis {
                    let Op::Phi(incoming) = &self.insts[p as usize].op else {
                        can_fold = false;
                        break;
                    };
                    let mut vals = incoming
                        .iter()
                        .filter(|&&(_, from)| from == b)
                        .map(|&(v, _)| resolve_opt(&repl, v));
                    if let Some(first) = vals.next()
                        && !vals.all(|v| v == first)
                    {
                        can_fold = false;
                        break;
                    }
                }
                if !can_fold {
                    continue;
                }
                for &p in &self.blocks[t].phis {
                    if let Op::Phi(incoming) = &mut self.insts[p as usize].op {
                        let mut kept_one = false;
                        incoming.retain(|&(_, from)| {
                            if from == b {
                                if kept_one {
                                    return false;
                                }
                                kept_one = true;
                            }
                            true
                        });
                    }
                }
                self.blocks[b].term = Some(Term::Br(t));
                pred_count[t] -= 1;
                round = true;
                any_changed = true;
            }

            // 2. Coalesce single-predecessor unconditional fallthrough `a -> b`.
            for a in 0..n {
                if !reached[a] {
                    continue;
                }
                while let Some(Term::Br(b)) = self.blocks[a].term {
                    if b == 0 || b == a || pred_count[b] != 1 {
                        break;
                    }
                    let mut phi_vals: Vec<(u32, V)> = Vec::new();
                    let mut ok = true;
                    if !self.blocks[b].phis.is_empty() {
                        phi_gen += 1;
                        for &pid in &self.blocks[b].phis {
                            phi_marks[pid as usize] = phi_gen;
                        }
                    }
                    for &p in &self.blocks[b].phis {
                        let Op::Phi(incoming) = &self.insts[p as usize].op else {
                            ok = false;
                            break;
                        };
                        let mut from_a = incoming
                            .iter()
                            .filter(|&&(_, from)| from == a)
                            .map(|&(v, _)| resolve_opt(&repl, v));
                        let Some(first) = from_a.next() else {
                            ok = false;
                            break;
                        };
                        if !from_a.all(|v| v == first) {
                            ok = false;
                            break;
                        }
                        if let V::Inst(id) = first {
                            if phi_marks[id as usize] == phi_gen {
                                ok = false;
                                break;
                            }
                            #[cfg(debug_assertions)]
                            debug_assert!(
                                !self.blocks[b].body.contains(&id),
                                "coalesced block {b} phi references instruction {id} in its own body"
                            );
                        }
                        phi_vals.push((p, first));
                    }
                    if !ok {
                        break;
                    }
                    if !phi_vals.is_empty() && repl.is_empty() {
                        repl.resize(self.insts.len(), None);
                    }
                    for (p, v) in phi_vals {
                        repl[p as usize] = Some(v);
                        any_phi_replaced = true;
                    }
                    let b_body = std::mem::take(&mut self.blocks[b].body);
                    let b_term = self.blocks[b].term.take();
                    self.blocks[b].phis.clear();
                    self.blocks[a].body.extend(b_body);
                    self.blocks[a].term = b_term;
                    reached[b] = false;
                    pred_count[b] = 0;

                    let succs = successors(b_term);
                    for (idx, &s) in succs.iter().enumerate() {
                        if succs[..idx].contains(&s) {
                            continue;
                        }
                        for &q in &self.blocks[s].phis {
                            if let Op::Phi(incoming) = &mut self.insts[q as usize].op {
                                for (_, from) in incoming.iter_mut() {
                                    if *from == b {
                                        *from = a;
                                    }
                                }
                            }
                        }
                    }
                    round = true;
                    any_changed = true;
                }
            }

            // 3. Thread jumps through empty phi-free trampolines (`e: Br(t)` with
            //    phi-free `t != 0`): `CondBr` threading preserves critical-edge
            //    splitters (dedicated exits and preheaders), while `Br` threading
            //    may point multiple predecessors at a phi-free target (repaired by
            //    `single_latches()` before `write()`):
            //    - Fold dead diamonds (`CondBr(_, a, b)` where both arms reach the
            //      same phi-free target `t`) -> `Br(t)`.
            //    - Thread `Br(dst)` -> `Br(t)`.
            //    - Thread a `CondBr` arm only when it holds the unique entry chain
            //      to a single-predecessor `t`.
            let mut thread_next = vec![None; n];
            for e in 1..n {
                if reached[e]
                    && self.blocks[e].phis.is_empty()
                    && self.blocks[e].body.is_empty()
                    && let Some(Term::Br(t)) = self.blocks[e].term
                    && t != 0
                    && t != e
                    && self.blocks[t].phis.is_empty()
                {
                    thread_next[e] = Some(t);
                }
            }
            let mut state = vec![0u8; n];
            state[0] = 2;
            let mut dest: Vec<usize> = (0..n).collect();
            let mut stack: Vec<usize> = Vec::new();
            for start in 1..n {
                if state[start] != 0 || thread_next[start].is_none() {
                    state[start] = 2;
                    continue;
                }
                stack.clear();
                let mut cur = start;
                let final_dest = loop {
                    if state[cur] == 2 {
                        break dest[cur];
                    }
                    if state[cur] == 1 {
                        let cyc_start =
                            stack.iter().position(|&b| b == cur).expect("cycle node on stack");
                        let rep = stack[cyc_start..]
                            .iter()
                            .copied()
                            .min_by_key(|&b| (pred_count[b] <= 1, b))
                            .expect("non-empty cycle");
                        if let Some(old_next) = thread_next[rep].take() {
                            self.blocks[rep].term = Some(Term::Br(rep));
                            pred_count[old_next] -= 1;
                            pred_count[rep] += 1;
                            round = true;
                            any_changed = true;
                        }
                        break rep;
                    }
                    if let Some(nxt) = thread_next[cur] {
                        state[cur] = 1;
                        stack.push(cur);
                        cur = nxt;
                    } else {
                        state[cur] = 2;
                        dest[cur] = cur;
                        break cur;
                    }
                };
                for b in stack.drain(..) {
                    state[b] = 2;
                    dest[b] = final_dest;
                }
            }

            let can_single_thread = |arm: usize, target: usize, pred_count: &[usize]| -> bool {
                if arm == target || !reached[target] || pred_count[target] != 1 {
                    return false;
                }
                let mut cur = arm;
                let mut steps = 0usize;
                while cur != target {
                    if pred_count[cur] != 1 || steps >= n {
                        return false;
                    }
                    let Some(nxt) = thread_next[cur] else {
                        return false;
                    };
                    cur = nxt;
                    steps += 1;
                }
                true
            };

            // Phase 3A: rewrite non-trampoline predecessors first so trampolines keep
            // stable terminators until Phase 3B reaps dead ones.
            for p in 0..n {
                if !reached[p] || thread_next[p].is_some() {
                    continue;
                }
                match self.blocks[p].term {
                    Some(Term::Br(dst)) => {
                        let ta = dest[dst];
                        if ta != dst {
                            self.blocks[p].term = Some(Term::Br(ta));
                            pred_count[dst] -= 1;
                            pred_count[ta] += 1;
                            round = true;
                            any_changed = true;
                        }
                    }
                    Some(Term::CondBr(c, a, b)) => {
                        let (ta, tb) = (dest[a], dest[b]);
                        if ta == tb && self.blocks[ta].phis.is_empty() {
                            self.blocks[p].term = Some(Term::Br(ta));
                            pred_count[a] -= 1;
                            pred_count[b] -= 1;
                            pred_count[ta] += 1;
                            round = true;
                            any_changed = true;
                        } else if ta != tb {
                            let mut na = a;
                            let mut nb = b;
                            let mut term_changed = false;
                            if a != ta && can_single_thread(a, ta, &pred_count) {
                                na = ta;
                                pred_count[a] -= 1;
                                pred_count[ta] += 1;
                                term_changed = true;
                            }
                            if b != tb && can_single_thread(b, tb, &pred_count) {
                                nb = tb;
                                pred_count[b] -= 1;
                                pred_count[tb] += 1;
                                term_changed = true;
                            }
                            if term_changed {
                                self.blocks[p].term = Some(Term::CondBr(c, na, nb));
                                round = true;
                                any_changed = true;
                            }
                        }
                    }
                    _ => {}
                }
            }

            let reap_dead_trampolines = |blocks: &mut [super::Block],
                                         reached: &mut [bool],
                                         pred_count: &mut [usize],
                                         thread_next: &[Option<usize>],
                                         round: &mut bool,
                                         any_changed: &mut bool| {
                let mut dead_q = Vec::new();
                for e in 1..n {
                    if reached[e] && pred_count[e] == 0 && thread_next[e].is_some() {
                        dead_q.push(e);
                    }
                }
                let mut qi = 0;
                while qi < dead_q.len() {
                    let e = dead_q[qi];
                    qi += 1;
                    if !reached[e] {
                        continue;
                    }
                    if let Some(Term::Br(nxt)) = blocks[e].term {
                        reached[e] = false;
                        blocks[e].term = None;
                        pred_count[nxt] -= 1;
                        if reached[nxt] && pred_count[nxt] == 0 && thread_next[nxt].is_some() {
                            dead_q.push(nxt);
                        }
                        *round = true;
                        *any_changed = true;
                    }
                }
            };

            // Phase 3B: reap dead trampolines using live terminators.
            reap_dead_trampolines(
                &mut self.blocks,
                &mut reached,
                &mut pred_count,
                &thread_next,
                &mut round,
                &mut any_changed,
            );

            // Phase 3C: shorten any surviving trampoline chains (critical-edge splitters).
            for e in 1..n {
                if !reached[e] || thread_next[e].is_none() {
                    continue;
                }
                if let Some(Term::Br(dst)) = self.blocks[e].term {
                    let ta = dest[dst];
                    if ta != dst {
                        self.blocks[e].term = Some(Term::Br(ta));
                        pred_count[dst] -= 1;
                        pred_count[ta] += 1;
                        round = true;
                        any_changed = true;
                    }
                }
            }

            // Phase 3D: reap interior trampolines orphaned by Phase 3C.
            reap_dead_trampolines(
                &mut self.blocks,
                &mut reached,
                &mut pred_count,
                &thread_next,
                &mut round,
                &mut any_changed,
            );

            if !round {
                break;
            }
        }

        if any_phi_replaced {
            for b in 0..n {
                if !reached[b] {
                    continue;
                }
                if let Some(Term::CondBr(c, t, f)) = self.blocks[b].term {
                    self.blocks[b].term = Some(Term::CondBr(resolve(&repl, c), t, f));
                }
            }
            let (blocks, insts) = (&self.blocks, &mut self.insts);
            for (b, blk) in blocks.iter().enumerate() {
                if !reached[b] {
                    continue;
                }
                for &i in blk.phis.iter().chain(&blk.body) {
                    map_operands(&mut insts[i as usize].op, |v| resolve(&repl, v));
                }
            }
        }

        any_changed
    }

    /// Whether instruction `i` must stay whatever reads it.
    fn has_effect(&self, effects: &[Effect], i: u32) -> bool {
        match &self.insts[i as usize].op {
            Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => true,
            Op::Call(f, _) => effects[*f as usize] == Effect::Writes,
            _ => false,
        }
    }

    /// Keeps the instructions with an effect, the branch conditions, and what
    /// they read, transitively; empties unreachable blocks and returns
    /// reachability (leaving function/table cleanup to [`Self::optimise`]).
    fn drop_dead_insts(&mut self, effects: &[Effect]) -> Vec<bool> {
        let reached = self.reached();
        let mut live = vec![false; self.insts.len()];
        let mut work: Vec<u32> = Vec::new();
        let mark = |live: &mut [bool], work: &mut Vec<u32>, v: V| {
            if let V::Inst(i) = v
                && !live[i as usize]
            {
                live[i as usize] = true;
                work.push(i);
            }
        };
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &i in &blk.body {
                if self.has_effect(effects, i) {
                    mark(&mut live, &mut work, V::Inst(i));
                }
            }
            if let Some(Term::CondBr(c, ..)) = blk.term {
                mark(&mut live, &mut work, c);
            }
        }
        while let Some(i) = work.pop() {
            for_each_operand(&self.insts[i as usize].op, |v| {
                mark(&mut live, &mut work, v)
            });
        }
        for (b, blk) in self.blocks.iter_mut().enumerate() {
            if reached[b] {
                blk.body.retain(|&i| live[i as usize]);
                blk.phis.retain(|&i| live[i as usize]);
            } else {
                blk.body.clear();
                blk.phis.clear();
            }
        }
        reached
    }

    /// Retypes `i32` PHI nodes whose only incoming edges and non-PHI uses are
    /// `bitcast f32 <-> i32` (or constant float bit patterns / peer candidates)
    /// directly to `f32`, eliminating loop-edge bitcasts.
    fn retype_float_phis(&mut self) -> bool {
        let Some(i32t) = self
            .types
            .iter()
            .position(|t| *t == TypeDef::Int(32))
            .map(|i| Ty(i as u32))
        else {
            return false;
        };
        let Some(f32t) = self
            .types
            .iter()
            .position(|t| *t == TypeDef::Float)
            .map(|i| Ty(i as u32))
        else {
            return false;
        };

        let n_insts = self.insts.len();
        let mut is_cand = vec![false; n_insts];
        let mut init_cands: Vec<u32> = Vec::new();
        for blk in &self.blocks {
            for &p in &blk.phis {
                if self.insts[p as usize].ty == i32t
                    && matches!(&self.insts[p as usize].op, Op::Phi(inc) if !inc.is_empty())
                {
                    is_cand[p as usize] = true;
                    init_cands.push(p);
                }
            }
        }
        if init_cands.is_empty() {
            return false;
        }

        let mut non_phi_users: FxHashMap<u32, Vec<u32>> = FxHashMap::default();
        let mut phi_consumers: FxHashMap<u32, Vec<u32>> = FxHashMap::default();
        let mut phi_inputs: FxHashMap<u32, Vec<u32>> = FxHashMap::default();
        for blk in &self.blocks {
            for &p in &blk.phis {
                if let Op::Phi(inc) = &self.insts[p as usize].op {
                    for &(v, _) in inc {
                        if let V::Inst(src) = v
                            && is_cand[src as usize]
                        {
                            phi_consumers.entry(src).or_default().push(p);
                            if is_cand[p as usize] {
                                phi_inputs.entry(p).or_default().push(src);
                            }
                        }
                    }
                }
            }
            for &id in &blk.body {
                for_each_operand(&self.insts[id as usize].op, |v| {
                    if let V::Inst(src) = v
                        && is_cand[src as usize]
                    {
                        non_phi_users.entry(src).or_default().push(id);
                    }
                });
            }
        }

        let is_bitcast_f32_to_i32 = |m: &Self, v: V| -> Option<V> {
            let V::Inst(src) = v else { return None };
            match m.insts[src as usize].op {
                Op::Cast(Cast::Bitcast, f_val) if m.type_of(f_val) == f32t => Some(f_val),
                _ => None,
            }
        };
        let is_bitcast_i32_to_f32 = |m: &Self, uid: u32, pid: u32| -> bool {
            matches!(
                m.insts[uid as usize].op,
                Op::Cast(Cast::Bitcast, V::Inst(src)) if src == pid && m.insts[uid as usize].ty == f32t
            )
        };

        for &p in &init_cands {
            let ok = non_phi_users
                .get(&p)
                .is_none_or(|us| us.iter().all(|&u| is_bitcast_i32_to_f32(self, u, p)));
            if !ok {
                is_cand[p as usize] = false;
            }
        }

        let prune = |m: &Self, is_cand: &mut [bool]| {
            let mut work = std::collections::VecDeque::new();
            let mut in_q = vec![false; n_insts];
            for &p in &init_cands {
                if is_cand[p as usize] {
                    work.push_back(p);
                    in_q[p as usize] = true;
                }
            }
            while let Some(p) = work.pop_front() {
                in_q[p as usize] = false;
                if !is_cand[p as usize] {
                    continue;
                }
                let consumers_ok = phi_consumers
                    .get(&p)
                    .is_none_or(|qs| qs.iter().all(|&q| is_cand[q as usize]));
                let inputs_ok = consumers_ok
                    && match &m.insts[p as usize].op {
                        Op::Phi(inc) => inc.iter().all(|&(v, _)| match v {
                            V::Inst(src) => is_cand[src as usize] || is_bitcast_f32_to_i32(m, v).is_some(),
                            V::Const(c) => match m.consts[c as usize].1 {
                                Const::Int(bits) => {
                                    let b32 = bits as u32;
                                    !((b32 & 0x7fc0_0000) == 0x7f80_0000 && (b32 & 0x003f_ffff) != 0)
                                }
                                Const::Undef => true,
                                _ => false,
                            },
                            _ => false,
                        }),
                        _ => false,
                    };
                if !inputs_ok {
                    is_cand[p as usize] = false;
                    for &q in phi_consumers.get(&p).into_iter().flatten() {
                        if is_cand[q as usize] && !in_q[q as usize] {
                            in_q[q as usize] = true;
                            work.push_back(q);
                        }
                    }
                    for &src in phi_inputs.get(&p).into_iter().flatten() {
                        if is_cand[src as usize] && !in_q[src as usize] {
                            in_q[src as usize] = true;
                            work.push_back(src);
                        }
                    }
                }
            }
        };
        prune(self, &mut is_cand);

        let mut reaches_bitcast = vec![false; n_insts];
        let mut rq = std::collections::VecDeque::new();
        for &p in &init_cands {
            if is_cand[p as usize] && !non_phi_users.get(&p).is_none_or(Vec::is_empty) {
                reaches_bitcast[p as usize] = true;
                rq.push_back(p);
            }
        }
        while let Some(q) = rq.pop_front() {
            for &src in phi_inputs.get(&q).into_iter().flatten() {
                if is_cand[src as usize] && !reaches_bitcast[src as usize] {
                    reaches_bitcast[src as usize] = true;
                    rq.push_back(src);
                }
            }
        }
        for &p in &init_cands {
            is_cand[p as usize] &= reaches_bitcast[p as usize];
        }
        prune(self, &mut is_cand);

        let mut cand_list: Vec<u32> = init_cands
            .iter()
            .copied()
            .filter(|&p| is_cand[p as usize])
            .collect();
        if cand_list.is_empty() {
            return false;
        }
        cand_list.sort_unstable();

        let mut repl: Vec<Option<V>> = vec![None; n_insts];
        for &p in &cand_list {
            if let Some(users) = non_phi_users.get(&p) {
                for &u in users {
                    repl[u as usize] = Some(V::Inst(p));
                }
            }
        }
        let mut new_phis: Vec<(u32, Vec<(V, usize)>)> = Vec::with_capacity(cand_list.len());
        for &p in &cand_list {
            let Op::Phi(inc) = self.insts[p as usize].op.clone() else {
                continue;
            };
            let mut next_inc = Vec::with_capacity(inc.len());
            for (v, pred_blk) in inc {
                let mapped = match v {
                    V::Inst(src) if is_cand[src as usize] => V::Inst(src),
                    V::Inst(src) => match self.insts[src as usize].op {
                        Op::Cast(Cast::Bitcast, f_val) => resolve(&repl, f_val),
                        _ => unreachable!(),
                    },
                    V::Const(c) => match self.consts[c as usize].1 {
                        Const::Int(bits) => self.f32(bits as u32),
                        Const::Undef => self.undef(f32t),
                        _ => unreachable!(),
                    },
                    _ => unreachable!(),
                };
                next_inc.push((mapped, pred_blk));
            }
            new_phis.push((p, next_inc));
        }
        for (p, next_inc) in new_phis {
            self.insts[p as usize].ty = f32t;
            self.insts[p as usize].op = Op::Phi(next_inc);
        }
        for blk in &mut self.blocks {
            blk.body.retain(|&id| repl[id as usize].is_none());
            if let Some(Term::CondBr(c, t, f)) = blk.term {
                blk.term = Some(Term::CondBr(resolve(&repl, c), t, f));
            }
        }
        let (blocks, insts) = (&self.blocks, &mut self.insts);
        for blk in blocks {
            for &i in blk.phis.iter().chain(&blk.body) {
                map_operands(&mut insts[i as usize].op, |v| resolve(&repl, v));
            }
        }
        true
    }

    /// See [`Usage`]: over the blocks reached from the entry.
    pub(crate) fn usage(&self) -> Usage {
        let mut u = Usage::default();
        let reached = self.reached();
        let wide = |ty: Ty| self.types[ty.0 as usize] == TypeDef::Int(64);
        let is_16bit = |ty: Ty| matches!(self.types[ty.0 as usize], TypeDef::Half | TypeDef::Int(16));
        let mut call_kind = Vec::with_capacity(self.funcs.len());
        let mut annotate_id = None;
        for (idx, f) in self.funcs.iter().enumerate() {
            let full = f.name.as_str();
            if full == "dx.op.annotateHandle" {
                annotate_id = Some(idx as u32);
            }
            let name = full.strip_prefix("dx.op.").unwrap_or(full);
            let kind = if name.starts_with("wave") || name.starts_with("quad") {
                UsageCall::Wave
            } else if name == "createHandleFromHeap" {
                UsageCall::Heap
            } else if name.starts_with("atomic") && name.ends_with(".i64") {
                UsageCall::Atomic64
            } else if name.starts_with("textureLoad") || name.starts_with("bufferLoad") {
                UsageCall::TypedLoad
            } else {
                UsageCall::Other
            };
            call_kind.push(kind);
        }
        // The first field of a handle's annotation: its kind, with the UAV
        // bit; the second: the component type and count.
        let annotation = |h: V| -> Option<(i64, i64)> {
            let target = annotate_id?;
            let V::Inst(a) = h else { return None };
            let Op::Call(f, args) = &self.insts[a as usize].op else {
                return None;
            };
            if *f != target {
                return None;
            }
            let V::Const(props) = *args.get(2)? else {
                return None;
            };
            let Const::Aggregate(fields) = &self.consts[props as usize].1 else {
                return None;
            };
            match (
                &self.consts[fields[0] as usize].1,
                &self.consts[fields[1] as usize].1,
            ) {
                (Const::Int(kind), Const::Int(components)) => Some((*kind, *components)),
                _ => None,
            }
        };
        for (_, blk) in self.blocks.iter().enumerate().filter(|(b, _)| reached[*b]) {
            for &i in blk.phis.iter().chain(&blk.body) {
                let inst = &self.insts[i as usize];
                u.int64 |= wide(inst.ty);
                u.native_16bit |= is_16bit(inst.ty);
                for_each_operand(&inst.op, |v| {
                    let t = self.type_of(v);
                    u.int64 |= wide(t);
                    u.native_16bit |= is_16bit(t);
                });
                let Op::Call(f, args) = &inst.op else {
                    continue;
                };
                match call_kind[*f as usize] {
                    UsageCall::Wave => u.wave_ops = true,
                    UsageCall::Heap => match args.get(2).and_then(|&s| self.int_k(s)) {
                        Some((_, 0)) => u.heap_views = true,
                        _ => u.heap_samplers = true,
                    },
                    UsageCall::Atomic64 => u.atomic64 = true,
                    UsageCall::TypedLoad => {
                        u.typed_uav_loads |= args.get(1).and_then(|&h| annotation(h)).is_none_or(
                            |(kind, components)| kind & 0x1000 != 0 && components >> 8 & 0xff > 1,
                        );
                    }
                    UsageCall::Other => {}
                }
            }
        }
        u
    }

    /// A constant table no remaining load reads leaves the module (the
    /// validator refuses an internal declaration nothing uses). Shared
    /// memory stays declared whether it is read or not.
    fn drop_unused_tables(&mut self) {
        let mut used: Vec<bool> = self.globals.iter().map(|g| g.init.is_none()).collect();
        if used.iter().all(|&u| u) {
            return;
        }
        for blk in &self.blocks {
            for &i in blk.phis.iter().chain(&blk.body) {
                for_each_operand(&self.insts[i as usize].op, |v| {
                    if let V::Global(g) = v {
                        used[g as usize] = true;
                    }
                });
            }
        }
        for md in &self.mds {
            if let MdDef::Value(_, V::Global(g)) = md {
                used[*g as usize] = true;
            }
        }
        if used.iter().all(|&u| u) {
            return;
        }
        let mut new = vec![u32::MAX; used.len()];
        for (next, (old, _)) in used.iter().enumerate().filter(|u| *u.1).enumerate() {
            new[old] = next as u32;
        }
        let mut old = 0;
        self.globals.retain(|_| {
            old += 1;
            used[old - 1]
        });
        let renumber = |v: V| match v {
            V::Global(g) if used[g as usize] => V::Global(new[g as usize]),
            v => v,
        };
        for inst in &mut self.insts {
            map_operands(&mut inst.op, renumber);
        }
        for md in &mut self.mds {
            if let MdDef::Value(_, v) = md {
                *v = renumber(*v);
            }
        }
    }

    /// Declarations no remaining call names leave the module (the validator
    /// refuses an external function nothing uses); the others keep their
    /// order, so `main` stays function 0.
    pub(in crate::emit) fn drop_unused_functions(&mut self) {
        let mut used: Vec<bool> = self.funcs.iter().map(|f| f.body).collect();
        for blk in &self.blocks {
            for &i in blk.phis.iter().chain(&blk.body) {
                if let Op::Call(f, _) = self.insts[i as usize].op {
                    used[f as usize] = true;
                }
            }
        }
        for md in &self.mds {
            if let MdDef::Value(_, V::Func(f)) = md {
                used[*f as usize] = true;
            }
        }
        if used.iter().all(|&u| u) {
            return;
        }
        let mut new = vec![u32::MAX; used.len()];
        for (next, (old, _)) in used.iter().enumerate().filter(|u| *u.1).enumerate() {
            new[old] = next as u32;
        }
        let mut old = 0;
        self.funcs.retain(|_| {
            old += 1;
            used[old - 1]
        });
        self.func_ids = self
            .funcs
            .iter()
            .enumerate()
            .map(|(i, f)| (f.name.clone(), i as u32))
            .collect();
        // Instructions that left their block keep a stale number: nothing
        // reads them again.
        for inst in &mut self.insts {
            if let Op::Call(f, _) = &mut inst.op
                && used[*f as usize]
            {
                *f = new[*f as usize];
            }
        }
        for md in &mut self.mds {
            if let MdDef::Value(_, V::Func(f)) = md {
                *f = new[*f as usize];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    #[derive(Debug, Clone, PartialEq, Eq, Hash)]
    enum RefKey {
        Bin(u8, V, V),
        Cast(u8, Ty, V),
        Cmp(u8, V, V),
        Select(V, V, V),
        Extract(V, u32),
        Call(u32, Vec<V>),
        Gep(Ty, V, Vec<V>),
        Load(V),
    }

    fn ref_key(insts: &[Inst], types: &[TypeDef], i: u32) -> Option<RefKey> {
        let inst = &insts[i as usize];
        Some(match &inst.op {
            Op::Bin(op, a, b) => {
                let commutes = matches!(op, Bin::Add | Bin::Mul | Bin::And | Bin::Or | Bin::Xor)
                    && matches!(types[inst.ty.0 as usize], TypeDef::Int(_));
                let (a, b) = if commutes && b < a { (*b, *a) } else { (*a, *b) };
                RefKey::Bin(*op as u8, a, b)
            }
            Op::Cast(op, v) => RefKey::Cast(*op as u8, inst.ty, *v),
            Op::Cmp(p, a, b) => RefKey::Cmp(*p, *a, *b),
            Op::Select(c, t, f) => RefKey::Select(*c, *t, *f),
            Op::Extract(a, n) => RefKey::Extract(*a, *n),
            Op::Call(f, args) => RefKey::Call(*f, args.clone()),
            Op::Gep(ty, p, idx) => RefKey::Gep(*ty, *p, idx.clone()),
            Op::Load(p) => RefKey::Load(*p),
            _ => return None,
        })
    }

    #[test]
    fn inst_set_backward_shift_matches_hashmap_across_stress_ops() {
        let types = vec![TypeDef::Int(32), TypeDef::Float, TypeDef::Int(1)];
        let (i32t, f32t, i1t) = (Ty(0), Ty(1), Ty(2));

        // Build a diverse pool of instructions covering all 8 keyable Op variants
        // (including commutative int vs non-commutative float Bin, duplicate Calls/Geps)
        // plus unkeyable Phi/Store.
        let mut insts = Vec::new();
        let vals = [V::Const(0), V::Const(1), V::Const(2), V::Const(3), V::Const(4), V::Const(5)];
        for round in 0..3 {
            for &a in &vals {
                for &b in &vals {
                    // Commutative int Add (reversed on round 1 -> must collide!)
                    let (x, y) = if round == 1 { (b, a) } else { (a, b) };
                    insts.push(Inst { ty: i32t, op: Op::Bin(Bin::Add, x, y) });
                    // Non-commutative float Add (reversed -> must NOT collide when a != b!)
                    insts.push(Inst { ty: f32t, op: Op::Bin(Bin::Add, x, y) });
                    // Non-commutative int Sub
                    insts.push(Inst { ty: i32t, op: Op::Bin(Bin::Sub, x, y) });
                }
            }
            for k in 0..16u32 {
                insts.push(Inst { ty: f32t, op: Op::Cast(Cast::Bitcast, vals[(k % 6) as usize]) });
                insts.push(Inst { ty: i1t, op: Op::Cmp(pred::EQ, vals[(k % 6) as usize], vals[((k + 1) % 6) as usize]) });
                insts.push(Inst { ty: i32t, op: Op::Select(vals[0], vals[(k % 6) as usize], vals[((k + 2) % 6) as usize]) });
                insts.push(Inst { ty: i32t, op: Op::Extract(vals[(k % 6) as usize], k % 4) });
                insts.push(Inst { ty: i32t, op: Op::Call(k % 3, vec![vals[0], vals[(k % 6) as usize], vals[((k + 3) % 6) as usize]]) });
                insts.push(Inst { ty: i32t, op: Op::Gep(i32t, V::Global(0), vec![vals[0], vals[(k % 6) as usize]]) });
                insts.push(Inst { ty: i32t, op: Op::Load(vals[(k % 6) as usize]) });
            }
            insts.push(Inst { ty: i32t, op: Op::Phi(vec![(vals[0], 0)]) });
            insts.push(Inst { ty: i32t, op: Op::Store(vals[0], vals[1]) });
        }

        let mut set = InstSet::default();
        let mut ref_map: HashMap<RefKey, V> = HashMap::new();
        let mut active: Vec<(u64, u32, RefKey)> = Vec::new();
        let mut rng = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };

        for step in 0..2_000 {
            let action = next() % 10;
            if action == 0 && !active.is_empty() && step % 37 == 0 {
                set.clear();
                ref_map.clear();
                active.clear();
                assert_eq!(set.len, 0);
            } else if action < 4 && !active.is_empty() {
                // Remove from arbitrary position to exercise backward-shift across wrap boundaries.
                let pos = (next() as usize) % active.len();
                let (hash, idx, key) = active.swap_remove(pos);
                set.remove(hash, idx);
                let removed = ref_map.remove(&key);
                assert_eq!(removed, Some(V::Inst(idx)));
                assert_eq!(set.len, ref_map.len());
            } else {
                let idx = (next() as usize % insts.len()) as u32;
                let rk = ref_key(&insts, &types, idx);
                let ctx = KeyCtx {
                    insts: &insts,
                    types: &types,
                    funcs: &[],
                    consts: &[],
                    fast_fp: false,
                };
                match (set.get_or_insert(&ctx, idx), rk) {
                    (Lookup::Unkeyable, None) => {}
                    (Lookup::Hit(got), Some(key)) => {
                        assert_eq!(ref_map.get(&key).copied(), Some(got));
                    }
                    (Lookup::Inserted(hash), Some(key)) => {
                        assert!(ref_map.insert(key.clone(), V::Inst(idx)).is_none());
                        active.push((hash, idx, key));
                    }
                    other => panic!("InstSet/HashMap divergence at step {step}: {other:?}"),
                }
                assert_eq!(set.len, ref_map.len());
            }
        }
        // Drain everything in reverse (LIFO dominator-tree pattern).
        while let Some((hash, idx, key)) = active.pop() {
            set.remove(hash, idx);
            assert_eq!(ref_map.remove(&key), Some(V::Inst(idx)));
        }
        assert_eq!(set.len, 0);
        assert!(ref_map.is_empty());
    }

    fn build_random_module(seed: u64) -> Module {
        let mut rng = seed ^ 0x517c_c1b7_2722_0a95;
        let mut next = || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };

        let mut m = Module::default();
        let void = m.void();
        let i1t = m.int(1);
        let i8t = m.int(8);
        let i32t = m.int(32);
        let f32t = m.float();
        let bind_ty = m.named_struct("dx.types.ResBind", vec![i32t, i32t, i32t, i8t]);
        let props_ty = m.named_struct("dx.types.ResourceProperties", vec![i32t, i32t]);
        let ptr_i8 = m.ptr(i8t);
        let handle_ty = m.named_struct("dx.types.Handle", vec![ptr_i8]);
        let res_ret = m.named_struct("dx.types.ResRet.i32", vec![i32t, i32t, i32t, i32t, i32t]);

        let main_ty = m.func_ty(void, vec![]);
        m.ptr(main_ty);
        let _main = m.function("main", main_ty, None, true);

        let f_bind_ty = m.func_ty(handle_ty, vec![i32t, bind_ty, i32t, i1t]);
        m.ptr(f_bind_ty);
        let f_bind = m.function("dx.op.createHandleFromBinding", f_bind_ty, Some(Attr::ReadNone), false);

        let f_ann_ty = m.func_ty(handle_ty, vec![i32t, handle_ty, props_ty]);
        m.ptr(f_ann_ty);
        let f_ann = m.function("dx.op.annotateHandle", f_ann_ty, Some(Attr::ReadNone), false);

        let f_load_ty = m.func_ty(res_ret, vec![i32t, handle_ty, i32t, i32t, i8t, i32t]);
        m.ptr(f_load_ty);
        let f_load = m.function("dx.op.rawBufferLoad.i32", f_load_ty, Some(Attr::ReadOnly), false);

        let f_store_ty = m.func_ty(void, vec![i32t, handle_ty, i32t, i32t, i32t, i32t, i32t, i32t, i8t, i32t]);
        m.ptr(f_store_ty);
        let f_store = m.function("dx.op.rawBufferStore.i32", f_store_ty, Some(Attr::NoUnwind), false);

        let f_bin_ty = m.func_ty(i32t, vec![i32t, i32t, i32t]);
        m.ptr(f_bin_ty);
        let f_bin = m.function("dx.op.binary.i32", f_bin_ty, Some(Attr::ReadNone), false);

        let f_wave_ty = m.func_ty(i32t, vec![i32t, i32t]);
        m.ptr(f_wave_ty);
        let f_wave = m.function("dx.op.waveReadLaneFirst.i32", f_wave_ty, Some(Attr::ReadOnly), false);

        // Unused function + unused constant table to exercise DEAD cleanup.
        let f_dead_ty = m.func_ty(i32t, vec![i32t]);
        m.ptr(f_dead_ty);
        let _f_dead = m.function("dx.op.unusedHelper", f_dead_ty, Some(Attr::ReadNone), false);
        let arr_ty = m.array(4, i32t);
        let c0 = m.i32(0);
        let c1 = m.i32(1);
        let c2 = m.i32(2);
        let c3 = m.i32(3);
        let tbl_init = m.aggregate(arr_ty, &[c0, c1, c2, c3]);
        let live_tbl = m.constant_global("live_tbl", tbl_init);
        let _dead_tbl = m.constant_global("dead_tbl", tbl_init);
        let lds = m.global("lds", arr_ty, 3);

        let b_entry = m.new_block();
        let b_then = m.new_block();
        let b_else = m.new_block();
        let b_join = m.new_block();
        let b_loop = m.new_block();
        let b_exit = m.new_block();

        let slot = m.i32(u32::from(SLOT_TABLES));
        let space = m.i32(ROOT_CBV_SPACE);
        let srv_cls = m.i8(0);
        let uav_cls = m.i8(1);
        let bind_srv = m.aggregate(bind_ty, &[slot, slot, space, srv_cls]);
        let bind_uav = m.aggregate(bind_ty, &[c1, c1, space, uav_cls]);
        let c11 = m.i32(11);
        let c16 = m.i32(16);
        let op_bind = m.i32(217);
        let op_ann = m.i32(216);
        let op_load = m.i32(139);
        let op_store = m.i32(140);
        let op_bin = m.i32(40);
        let op_wave = m.i32(118);
        let b_false = m.bool(false);
        let props = m.aggregate(props_ty, &[c11, c0]);
        let h_raw = m.call(b_entry, f_bind, vec![op_bind, bind_srv, slot, b_false]);
        let h_srv = m.call(b_entry, f_ann, vec![op_ann, h_raw, props]);
        let h_uav_raw = m.call(b_entry, f_bind, vec![op_bind, bind_uav, c1, b_false]);
        let h_uav = m.call(b_entry, f_ann, vec![op_ann, h_uav_raw, props]);

        let undef = m.undef(i32t);
        let mask15 = m.i8(15);
        let four = m.i32(4);
        let mut pool: Vec<V> = vec![c0, c1, c2, c3];

        // Entry: fixed loads, ALU, branch facts (And / Cmp).
        for k in 0..8 {
            let off = m.i32(((next() % 4) as u32) * 4);
            let r = m.call(b_entry, f_load, vec![op_load, h_srv, off, undef, mask15, four]);
            let v = m.extract(b_entry, r, (k % 4) as u32);
            pool.push(v);
        }
        let cmp_a = m.cmp(b_entry, pred::IULT, pool[4], pool[5]);
        let cmp_b = m.cmp(b_entry, pred::NE, pool[6], c0);
        let cond = m.bin(b_entry, Bin::And, cmp_a, cmp_b);
        m.terminate(b_entry, Term::CondBr(cond, b_then, b_else));

        // Both branches emit redundant ALU, opposite compares, selects, casts, GEPs, loads, waves.
        let mut branch_out = [c0; 2];
        for (bi, &blk) in [b_then, b_else].iter().enumerate() {
            let mut local = pool.clone();
            for _ in 0..24 {
                let a = local[next() as usize % local.len()];
                let b = local[next() as usize % local.len()];
                let v = match next() % 8 {
                    0 => m.bin(blk, Bin::Add, a, b),
                    1 => m.bin(blk, Bin::Xor, a, b),
                    2 => m.bin(blk, Bin::And, a, b),
                    3 => {
                        let f = m.cast(blk, Cast::Bitcast, a, f32t);
                        m.cast(blk, Cast::Bitcast, f, i32t)
                    }
                    4 => {
                        let c = m.cmp(blk, pred::IUGE, pool[4], pool[5]);
                        m.select(blk, c, a, b)
                    }
                    5 => {
                        let off = m.i32(((next() % 4) as u32) * 4);
                        let r = m.call(blk, f_load, vec![op_load, h_srv, off, undef, mask15, four]);
                        m.extract(blk, r, 0)
                    }
                    6 => m.call(blk, f_bin, vec![op_bin, a, b]),
                    _ => {
                        let p = m.element(blk, live_tbl, c1);
                        m.load(blk, p)
                    }
                };
                local.push(v);
            }
            let last_v = *local.last().unwrap();
            let w1 = m.call(blk, f_wave, vec![op_wave, last_v]);
            let w2 = m.call(blk, f_wave, vec![op_wave, last_v]);
            let sum = m.bin(blk, Bin::Add, w1, w2);
            if bi == 0 && seed.is_multiple_of(2) {
                let p = m.element(blk, lds, c0);
                m.store(blk, p, sum);
            }
            branch_out[bi] = sum;
            m.terminate(blk, Term::Br(b_join));
        }

        // Duplicate phis in join block -> REUSE deduplicates them.
        let p1 = m.phi(b_join, i32t);
        let p2 = m.phi(b_join, i32t);
        m.set_phi(p1, vec![(branch_out[0], b_then), (branch_out[1], b_else)]);
        m.set_phi(p2, vec![(branch_out[1], b_else), (branch_out[0], b_then)]);
        let joined = m.bin(b_join, Bin::Add, p1, p2);
        // Constant branch on some seeds to exercise prune().
        if seed.is_multiple_of(3) {
            let always = m.bool(true);
            m.terminate(b_join, Term::CondBr(always, b_loop, b_exit));
        } else {
            m.terminate(b_join, Term::Br(b_loop));
        }

        // Loop with induction phi + invariant table read.
        let l_phi = m.phi(b_loop, i32t);
        let inv_r = m.call(b_loop, f_load, vec![op_load, h_srv, c0, undef, mask15, four]);
        let inv_v = m.extract(b_loop, inv_r, 0);
        let l_next = m.bin(b_loop, Bin::Add, l_phi, inv_v);
        let l_cmp = m.cmp(b_loop, pred::IULT, l_next, c16);
        m.set_phi(l_phi, vec![(joined, b_join), (l_next, b_loop)]);
        m.terminate(b_loop, Term::CondBr(l_cmp, b_loop, b_exit));

        let exit_phi = m.phi(b_exit, i32t);
        if seed.is_multiple_of(3) {
            m.set_phi(exit_phi, vec![(joined, b_join), (l_next, b_loop)]);
        } else {
            m.set_phi(exit_phi, vec![(l_next, b_loop)]);
        }
        m.call(
            b_exit,
            f_store,
            vec![op_store, h_uav, c0, undef, exit_phi, exit_phi, exit_phi, exit_phi, mask15, four],
        );
        m.terminate(b_exit, Term::Ret);
        m
    }

    #[test]
    fn optimise_usage_and_write_are_deterministic_across_random_modules() {
        for seed in 0..50u64 {
            let mut m1 = build_random_module(seed);
            let mut m2 = build_random_module(seed);
            m1.optimise(ALL);
            m2.optimise(ALL);
            assert_eq!(m1.usage(), m2.usage());
            m1.single_latches();
            m2.single_latches();
            let b1 = m1.write();
            let b2 = m2.write();
            assert_eq!(b1, b2, "non-deterministic output on seed {seed}");
            assert!(b1.starts_with(b"BC\xC0\xDE"));
            // Unused helper function & unused constant table must be dropped.
            assert!(!m1.funcs.iter().any(|f| f.name == "dx.op.unusedHelper"));
            assert!(!m1.globals.iter().any(|g| g.name == "dead_tbl"));
        }
    }

    #[test]
    #[ignore = "release microbenchmark"]
    fn benchmark_bitcode_opt_and_write() {
        use std::hint::black_box;
        use std::time::Instant;

        // 1) Print combined digest of 50 seeded modules (for cross-branch bit-exact checks).
        let mut digest = blake3::Hasher::new();
        for seed in 0..50u64 {
            let mut m = build_random_module(seed);
            m.optimise(ALL);
            let u = m.usage();
            m.single_latches();
            let bytes = m.write();
            digest.update(&[
                u8::from(u.wave_ops),
                u8::from(u.int64),
                u8::from(u.typed_uav_loads),
                u8::from(u.heap_views),
                u8::from(u.heap_samplers),
                u8::from(u.atomic64),
            ]);
            digest.update(&(bytes.len() as u64).to_le_bytes());
            digest.update(&bytes);
        }
        println!("50-module blake3={}", digest.finalize().to_hex());

        // 2) Benchmark building + optimising + writing 2,000 complex modules.
        let t0 = Instant::now();
        let mut total_bytes = 0usize;
        for seed in 0..2_000u64 {
            let mut m = build_random_module(seed);
            m.optimise(ALL);
            let _ = black_box(m.usage());
            m.single_latches();
            total_bytes += black_box(m.write()).len();
        }
        let elapsed_mod = t0.elapsed();

        // 3) Benchmark large single-shader lowering + opt + write (200 shaders × 400 loop steps).
        let mut big_digest = blake3::Hasher::new();
        let t1 = Instant::now();
        let mut big_bytes = 0usize;
        for k in 0..200u32 {
            let mut s = crate::emit::shader::Shader::new(false);
            s.threads = Some([64, 1, 1]);
            let b = s.entry;
            let h_srv = s.root_srv_handle(0);
            let h_uav = s.root_uav_handle(1);
            let undef = s.m.undef(s.t.i32);
            let mask = s.m.i8(15);
            let four = s.m.i32(4);
            let mut acc = s.m.i32(k);
            for step in 0..400u32 {
                let off = s.m.i32((step % 32) * 4);
                let r = s.op(b, "rawBufferLoad.i32", Attr::ReadOnly, s.t.res_ret, 139, &[h_srv, off, undef, mask, four]);
                let v0 = s.m.extract(b, r, 0);
                let v1 = s.m.extract(b, r, 1);
                let m0 = s.op(b, "binary.i32", Attr::ReadNone, s.t.i32, 40, &[v0, v1]);
                let m1 = s.op(b, "binary.i32", Attr::ReadNone, s.t.i32, 40, &[v0, v1]);
                let sum = s.m.bin(b, Bin::Add, m0, m1);
                acc = s.m.bin(b, Bin::Xor, acc, sum);
            }
            let out_off = s.m.i32(0);
            s.op(b, "rawBufferStore.i32", Attr::NoUnwind, s.t.void, 140, &[h_uav, out_off, undef, acc, acc, acc, acc, mask, four]);
            s.m.terminate(b, Term::Ret);
            let dxil = black_box(s.finish());
            if k < 4 {
                big_digest.update(&dxil);
            }
            big_bytes += dxil.len();
        }
        let elapsed_big = t1.elapsed();
        println!("large-shader blake3={}", big_digest.finalize().to_hex());

        println!(
            "2000 complex modules (build+opt+usage+write): {:.2}ms ({total_bytes} bytes)",
            elapsed_mod.as_secs_f64() * 1e3
        );
        println!(
            "200 large shaders (Shader::op+opt+write+md5): {:.2}ms ({big_bytes} bytes)",
            elapsed_big.as_secs_f64() * 1e3
        );
    }

    pub(super) struct Kit {
        pub(super) m: Module,
        pub(super) b: usize,
        pub(super) reads: V,
        pub(super) writes: V,
    }

    pub(super) fn kit() -> Kit {
        let mut m = Module::default();
        let i32t = m.int(32);
        let void = m.void();
        let fty = m.func_ty(i32t, vec![i32t, i32t]);
        m.ptr(fty);
        let reads = m.function("dx.op.bufferLoad.i32", fty, Some(Attr::ReadOnly), false);
        let writes = m.function("dx.op.bufferStore.i32", fty, Some(Attr::NoUnwind), false);
        let main_ty = m.func_ty(void, vec![]);
        m.ptr(main_ty);
        m.function("main", main_ty, None, true);
        let b = m.new_block();
        Kit {
            m,
            b,
            reads,
            writes,
        }
    }

    #[test]
    fn coalesce_raw_stores_merges_contiguous_and_flushes_on_effects_or_mismatches() {
        let Kit { mut m, b, writes, .. } = kit();
        let (x, y) = (m.i32(7), m.i32(8));
        let i8t = m.int(8);
        let i32t = m.int(32);
        let voidt = m.void();
        let store_ty = m.func_ty(
            voidt,
            vec![i32t, i32t, i32t, i32t, i32t, i32t, i32t, i32t, i8t, i32t],
        );
        let store = m.function("dx.op.rawBufferStore.i32", store_ty, None, false);

        let op_store = m.i32(140);
        let h0 = x;
        let h1 = y;
        let undef = m.undef(i32t);
        let mask1 = m.i8(1);
        let align4 = m.i32(4);
        let align8 = m.i32(8);
        let v0 = m.i32(10);
        let v1 = m.i32(20);
        let v2 = m.i32(30);
        let v3 = m.i32(40);

        // Group 1: 3 contiguous scalar stores (0, 4, 8) -> single mask=7 store with lane 3 = undef.
        let o0 = m.i32(0);
        let o4 = m.i32(4);
        let o8 = m.i32(8);
        m.call(b, store, vec![op_store, h0, o0, undef, v0, undef, undef, undef, mask1, align4]);
        m.call(b, store, vec![op_store, h0, o4, undef, v1, undef, undef, undef, mask1, align4]);
        m.call(b, store, vec![op_store, h0, o8, undef, v2, undef, undef, undef, mask1, align4]);

        // Intervening non-pure effect must flush before the next contiguous offset (12).
        m.call(b, writes, vec![v0]);
        let o12 = m.i32(12);
        let o16 = m.i32(16);
        m.call(b, store, vec![op_store, h0, o12, undef, v3, undef, undef, undef, mask1, align4]);

        // Alignment mismatch (align8 vs align4) must not merge with o12.
        m.call(b, store, vec![op_store, h0, o16, undef, v0, undef, undef, undef, mask1, align8]);

        // Handle mismatch (h1 vs h0) must not merge.
        let o20 = m.i32(20);
        m.call(b, store, vec![op_store, h1, o20, undef, v1, undef, undef, undef, mask1, align8]);

        // Wrapping offset (0xffff_fffc + 4 overflows u32) must not merge.
        let o_wrap = m.i32(0xffff_fffc);
        m.call(b, store, vec![op_store, h1, o_wrap, undef, v2, undef, undef, undef, mask1, align4]);
        m.call(b, store, vec![op_store, h1, o0, undef, v3, undef, undef, undef, mask1, align4]);

        m.coalesce_raw_stores();

        let stores: Vec<&[V]> = m.blocks[b]
            .body
            .iter()
            .filter_map(|&i| match &m.insts[i as usize].op {
                Op::Call(f, args) if m.funcs[*f as usize].name == "dx.op.rawBufferStore.i32" => Some(args.as_slice()),
                _ => None,
            })
            .collect();
        // 3 merged into 1 + o12 + o16 + o20 + o_wrap + o0 = 6 stores total.
        assert_eq!(stores.len(), 6);
        assert_eq!(stores[0][2], o0);
        assert_eq!(stores[0][4], v0);
        assert_eq!(stores[0][5], v1);
        assert_eq!(stores[0][6], v2);
        assert!(m.is_undef(stores[0][7]));
        assert_eq!(m.int_k(stores[0][8]), Some((8, 7)));
        for s in &stores[1..] {
            assert_eq!(m.int_k(s[8]), Some((8, 1)));
        }
    }


    #[test]
    fn literal_raw_stores_stop_at_four_and_reject_invalid_or_structured_accesses() {
        for ty in ["i32", "f32"] {
            for (offsets, mask, indexed, expected) in [
                (&[8, 12][..], 1, false, &[3][..]),
                (&[0, 4, 8, 12, 16], 1, false, &[15, 1]),
                (&[0, 8], 1, false, &[1, 1]),
                (&[1, 5], 1, false, &[1, 1]),
                (&[0, 4], 1, true, &[1, 1]),
                (&[0, 4], 5, false, &[5, 5]),
                (&[0, 0], 1, false, &[1, 1]),
            ] {
                let Kit { mut m, b, .. } = kit();
                let i = m.int(32);
                let lane = if ty == "i32" { i } else { m.float() };
                let byte = m.int(8);
                let void = m.void();
                let signature = m.func_ty(void, vec![i, i, i, i, lane, lane, lane, lane, byte, i]);
                let f = m.function(&format!("dx.op.rawBufferStore.{ty}"), signature, None, false);
                let element = if indexed { m.i32(0) } else { m.undef(i) };
                let (op, handle, unused, mask, align) = (m.i32(140), m.i32(1), m.undef(lane), m.i8(mask), m.i32(4));
                for &offset in offsets {
                    let at = m.i32(offset);
                    let value = if ty == "i32" { m.i32(offset) } else { m.f32((offset as f32).to_bits()) };
                    m.call(b, f, vec![op, handle, at, element, value, unused, unused, unused, mask, align]);
                }
                assert_eq!(m.coalesce_raw_stores(), expected.len() < offsets.len());
                let masks: Vec<_> = stores(&m, b).iter().map(|v| m.int_value(v[8]).unwrap()).collect();
                assert_eq!(masks, expected);
                assert!(!m.coalesce_raw_stores());
            }
        }
    }

    fn stores(m: &Module, b: usize) -> Vec<Vec<V>> {
        m.blocks[b]
            .body
            .iter()
            .filter_map(|&i| match &m.insts[i as usize].op {
                Op::Call(g, args) if m.funcs[*g as usize].name.contains("Store") => {
                    Some(args.clone())
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn shifted_masks_only_clear_bits_already_zero() {
        for (op, count, mask, redundant) in [
            (Bin::LShr, Some(24), 0xff, true),
            (Bin::LShr, Some(24), 0x1ff, true),
            (Bin::LShr, Some(24), 0xfd, false),
            (Bin::LShr, Some(16), 0xffff, false),
            (Bin::LShr, Some(4), 0xfff, false),
            (Bin::Shl, Some(8), 0xffff_ff00, false),
            (Bin::AShr, Some(24), 0xff, false),
            (Bin::LShr, Some(32), 1, false),
            (Bin::LShr, None, 0xff, false),
        ] {
            for reversed in [true, false] {
                let mut k = kit();
                let zero = k.m.i32(0);
                let word = k.m.call(k.b, k.reads, vec![zero, zero]);
                let by = count.map_or(word, |n| k.m.i32(n));
                let shifted = k.m.bin(k.b, op, word, by);
                let bits = k.m.i32(mask);
                let (a, b) = if reversed { (bits, shifted) } else { (shifted, bits) };
                let field = k.m.bin(k.b, Bin::And, a, b);
                k.m.call(k.b, k.writes, vec![zero, field]);
                k.m.terminate(k.b, Term::Ret);
                k.m.optimise(FOLD);
                let expected = if redundant { shifted } else { field };
                assert_eq!(stores(&k.m, k.b), [vec![zero, expected]], "{op:?} {count:?} {mask:#x}");
            }
        }
    }

    #[test]
    fn cse_local_bools_keeps_block_reuse_and_cross_block_words() {
        for op in [Bin::And, Bin::Or, Bin::Xor] {
            for mode in [0, 1, 2, 3] {
                let mut k = kit();
                let entry = k.b;
                let child = k.m.new_block();
                let zero = k.m.i32(0);
                let one = k.m.i32(1);
                let x = k.m.call(entry, k.reads, vec![zero, zero]);
                let y = k.m.call(entry, k.reads, vec![zero, one]);
                let a = k.m.cmp(entry, pred::NE, x, zero);
                let b = k.m.cmp(entry, pred::NE, y, zero);
                let parent = k.m.bin(entry, op, a, b);
                let word = k.m.bin(entry, op, x, y);
                k.m.terminate(entry, Term::Br(child));
                let first = k.m.bin(child, op, a, b);
                let w = k.m.bin(child, op, x, y);
                let v = k.m.select(child, first, w, zero);
                k.m.call(child, k.writes, vec![v, one]);
                let again = k.m.bin(child, op, a, b);
                let exit = k.m.new_block();
                k.m.terminate(child, Term::CondBr(again, child, exit));
                k.m.terminate(exit, Term::Ret);
                let effects = k.m.effects();
                assert!(k.m.merge(REUSE, &effects, mode));
                let expected = if mode & 2 == 0 { parent } else { first };
                let V::Inst(i) = v else { unreachable!() };
                assert!(matches!(k.m.insts[i as usize].op,
                    Op::Select(c, x, _) if c == expected && x == word));
                assert!(matches!(k.m.blocks[child].term,
                    Some(Term::CondBr(c, _, _)) if c == expected));
            }
        }
    }

    #[test]
    fn known_u32_max_and_f32_finiteness_bounds() {
        let mut k = kit();
        let (i1t, i8t, i32t, f32t) = (k.m.int(1), k.m.int(8), k.m.int(32), k.m.float());
        let (k0, k1, k2, k4, k5) = (k.m.i32(0), k.m.i32(1), k.m.i32(2), k.m.i32(4), k.m.i32(5));
        let x = k.m.call(k.b, k.reads, vec![k0, k0]);
        let y = k.m.call(k.b, k.reads, vec![k0, k1]);
        let cond = k.m.cmp(k.b, pred::NE, x, k0);

        // DXIL intrinsic helpers for known_u32_max.
        let bin_i32_ty = k.m.func_ty(i32t, vec![i32t, i32t, i32t]);
        k.m.ptr(bin_i32_ty);
        let bin_i32 = k.m.function("dx.op.binary.i32", bin_i32_ty, Some(Attr::ReadNone), false);
        let unary_bits_ty = k.m.func_ty(i32t, vec![i32t, i32t]);
        k.m.ptr(unary_bits_ty);
        let unary_bits =
            k.m.function("dx.op.unaryBits.i32", unary_bits_ty, Some(Attr::ReadNone), false);
        let id0_ty = k.m.func_ty(i32t, vec![i32t]);
        k.m.ptr(id0_ty);
        let flat_tid = k.m.function(
            "dx.op.flattenedThreadIdInGroup.i32",
            id0_ty,
            Some(Attr::ReadNone),
            false,
        );
        let lane_fn = k.m.function("dx.op.waveGetLaneIndex", id0_ty, Some(Attr::ReadOnly), false);
        let tid_ty = k.m.func_ty(i32t, vec![i32t, i32t]);
        k.m.ptr(tid_ty);
        let tid_fn = k.m.function("dx.op.threadIdInGroup.i32", tid_ty, Some(Attr::ReadNone), false);

        let op96 = k.m.i32(96);
        let op95 = k.m.i32(95);
        let op111 = k.m.i32(111);
        let op31 = k.m.i32(31);
        let op32 = k.m.i32(32);
        let op39 = k.m.i32(39);
        let op40 = k.m.i32(40);
        let bt = k.m.bool(true);

        let v_flat = k.m.call(k.b, flat_tid, vec![op96]);
        let v_tid = k.m.call(k.b, tid_fn, vec![op95, k0]);
        let v_lane = k.m.call(k.b, lane_fn, vec![op111]);
        let v_cnt = k.m.call(k.b, unary_bits, vec![op31, x]);
        let v_fblo = k.m.call(k.b, unary_bits, vec![op32, x]);
        let v_umax = k.m.call(k.b, bin_i32, vec![op39, v_lane, v_cnt]);
        let v_umin = k.m.call(k.b, bin_i32, vec![op40, x, k4]);
        let v_or44 = k.m.bin(k.b, Bin::Or, v_umin, v_umin);
        let v_lshr_dyn = k.m.bin(k.b, Bin::LShr, v_lane, x);
        let v_mul_ok = k.m.bin(k.b, Bin::Mul, v_flat, k4);
        let v_mul_ovf = k.m.bin(k.b, Bin::Mul, x, k4);
        let v_zext_i1 = k.m.cast(k.b, Cast::ZExt, cond, i32t);
        let v_i8_k = k.m.i8(255);
        let v_zext_i8 = k.m.cast(k.b, Cast::ZExt, v_i8_k, i32t);
        let v_urem = k.m.bin(k.b, Bin::URem, x, k5);
        let v_udiv = k.m.bin(k.b, Bin::UDiv, v_flat, k2);
        let v_add_ok = k.m.bin(k.b, Bin::Add, v_lane, v_cnt);

        assert_eq!(k.m.known_u32_max(bt, 8), 1);
        assert_eq!(k.m.known_u32_max(v_i8_k, 8), 255);
        assert_eq!(k.m.known_u32_max(v_zext_i1, 8), 1);
        assert_eq!(k.m.known_u32_max(v_zext_i8, 8), 255);
        assert_eq!(k.m.known_u32_max(v_flat, 8), 1023);
        assert_eq!(k.m.known_u32_max(v_tid, 8), 1023);
        assert_eq!(k.m.known_u32_max(v_lane, 8), 127);
        assert_eq!(k.m.known_u32_max(v_cnt, 8), 32);
        assert_eq!(k.m.known_u32_max(v_fblo, 8), u32::MAX);
        assert_eq!(k.m.known_u32_max(v_umax, 8), 127);
        assert_eq!(k.m.known_u32_max(v_umin, 8), 4);
        // Critical soundness check: max(a)=4, max(b)=4 -> a|b can be 3|4 = 7, NOT 4!
        assert_eq!(k.m.known_u32_max(v_or44, 8), 7);
        assert_eq!(k.m.known_u32_max(v_lshr_dyn, 8), 127);
        assert_eq!(k.m.known_u32_max(v_mul_ok, 8), 1023 * 4);
        assert_eq!(k.m.known_u32_max(v_mul_ovf, 8), u32::MAX);
        assert_eq!(k.m.known_u32_max(v_urem, 8), 4);
        assert_eq!(k.m.known_u32_max(v_udiv, 8), 1023 / 2);
        assert_eq!(k.m.known_u32_max(v_add_ok, 8), 159);
        assert_eq!(k.m.known_u32_max(v_flat, 0), u32::MAX);

        // S5: f32 nonzero-finite & max_abs_f32 / is_provably_finite_f32 checks.
        let unary_f32_ty = k.m.func_ty(f32t, vec![i32t, f32t]);
        k.m.ptr(unary_f32_ty);
        let unary_f32 = k.m.function("dx.op.unary.f32", unary_f32_ty, Some(Attr::ReadNone), false);
        let bin_f32_ty = k.m.func_ty(f32t, vec![i32t, f32t, f32t]);
        k.m.ptr(bin_f32_ty);
        let bin_f32 = k.m.function("dx.op.binary.f32", bin_f32_ty, Some(Attr::ReadNone), false);
        let ter_f32_ty = k.m.func_ty(f32t, vec![i32t, f32t, f32t, f32t]);
        k.m.ptr(ter_f32_ty);
        let ter_f32 = k.m.function("dx.op.tertiary.f32", ter_f32_ty, Some(Attr::ReadNone), false);

        let f0 = k.m.f32(0.0f32.to_bits());
        let f1 = k.m.f32(1.0f32.to_bits());
        let f1_5 = k.m.f32(1.5f32.to_bits());
        let fn2 = k.m.f32((-2.0f32).to_bits());
        let f_sub = k.m.f32(1);
        let f_huge = k.m.f32(1.0e20f32.to_bits());
        let f_unk = k.m.cast(k.b, Cast::Bitcast, y, f32t);
        let op6 = k.m.i32(6);
        let op7 = k.m.i32(7);
        let op13 = k.m.i32(13);
        let op35 = k.m.i32(35);
        let op36 = k.m.i32(36);
        let op46 = k.m.i32(46);

        let nz_sel_ok = k.m.select(k.b, cond, f1_5, fn2);
        let nz_sel_bad = k.m.select(k.b, cond, f1_5, f0);
        let nz_neg = k.m.bin(k.b, Bin::Sub, f0, f1_5);
        let nz_fabs = k.m.call(k.b, unary_f32, vec![op6, fn2]);
        let nz_fabs_zero = k.m.call(k.b, unary_f32, vec![op6, f0]);

        assert!(k.m.is_provably_nonzero_finite_f32(f1_5));
        assert!(!k.m.is_provably_nonzero_finite_f32(f0));
        assert!(!k.m.is_provably_nonzero_finite_f32(f_sub));
        assert!(k.m.is_provably_nonzero_finite_f32(nz_sel_ok));
        assert!(!k.m.is_provably_nonzero_finite_f32(nz_sel_bad));
        assert!(k.m.is_provably_nonzero_finite_f32(nz_neg));
        assert!(k.m.is_provably_nonzero_finite_f32(nz_fabs));
        assert!(!k.m.is_provably_nonzero_finite_f32(nz_fabs_zero));

        let f_ui = k.m.cast(k.b, Cast::UiToFp, x, f32t);
        let f_sat = k.m.call(k.b, unary_f32, vec![op7, f_unk]);
        let f_sin_ok = k.m.call(k.b, unary_f32, vec![op13, f_sat]);
        let f_sin_bad = k.m.call(k.b, unary_f32, vec![op13, f_unk]);
        let f_add = k.m.bin(k.b, Bin::Add, f_sat, f1_5);
        let f_mul_ok = k.m.bin(k.b, Bin::Mul, f_sat, fn2);
        let f_mul_ovf = k.m.bin(k.b, Bin::Mul, f_huge, f_huge);
        let f_mad_ok = k.m.call(k.b, ter_f32, vec![op46, f_sat, fn2, f1_5]);
        let f_clamp = {
            let lo = k.m.call(k.b, bin_f32, vec![op35, f_unk, f0]);
            k.m.call(k.b, bin_f32, vec![op36, lo, f1])
        };

        // Acyclic diamond PHI vs cyclic loop PHI.
        let b_l = k.m.new_block();
        let b_r = k.m.new_block();
        let b_j = k.m.new_block();
        let b_loop = k.m.new_block();
        k.m.terminate(k.b, Term::CondBr(cond, b_l, b_r));
        k.m.terminate(b_l, Term::Br(b_j));
        k.m.terminate(b_r, Term::Br(b_j));
        let phi_acyc = k.m.phi(b_j, f32t);
        k.m.set_phi(phi_acyc, vec![(f_sat, b_l), (f1_5, b_r)]);
        k.m.terminate(b_j, Term::Br(b_loop));
        let phi_cyc = k.m.phi(b_loop, f32t);
        let cyc_next = k.m.bin(b_loop, Bin::Add, phi_cyc, f1);
        k.m.set_phi(phi_cyc, vec![(f0, b_j), (cyc_next, b_loop)]);
        k.m.terminate(b_loop, Term::Ret);

        let _ = (i1t, i8t);
        assert!(k.m.is_provably_finite_f32(f_ui, 6));
        assert!(k.m.is_provably_finite_f32(f_sat, 6));
        assert!(k.m.is_provably_finite_f32(f_sin_ok, 6));
        assert!(!k.m.is_provably_finite_f32(f_sin_bad, 6));
        assert!(k.m.is_provably_finite_f32(f_add, 6));
        assert!(k.m.is_provably_finite_f32(f_mul_ok, 6));
        assert!(!k.m.is_provably_finite_f32(f_mul_ovf, 6), "1e20 * 1e20 exceeds finite bound");
        assert!(k.m.is_provably_finite_f32(f_mad_ok, 6));
        assert!(k.m.is_provably_finite_f32(f_clamp, 6));
        assert!(k.m.is_provably_finite_f32(phi_acyc, 6), "acyclic finite PHI must be finite");
        assert!(!k.m.is_provably_finite_f32(phi_cyc, 6), "cyclic loop PHI must be rejected");
    }

    #[test]
    fn simplify_cfg_coalesces_chains_dead_diamonds_and_unlocks_cross_block_loads() {
        // 1. Chain `entry -> b1 -> b2` with chained single-pred phis and duplicate
        //    shared loads after an LDS store: coalescing into `entry` unlocks
        //    within-block `LOADS` reuse across the former block boundary.
        let mut k = kit();
        let i32t = k.m.int(32);
        let arr = k.m.array(4, i32t);
        let lds = k.m.global("lds", arr, 3);
        let (k0, k1) = (k.m.i32(0), k.m.i32(1));
        let (b1, b2) = (k.m.new_block(), k.m.new_block());

        let ptr0 = k.m.element(k.b, lds, k0);
        let ld0 = k.m.load(k.b, ptr0);
        k.m.store(k.b, ptr0, ld0);
        k.m.terminate(k.b, Term::Br(b1));

        let p1 = k.m.phi(b1, i32t);
        k.m.set_phi(p1, vec![(ld0, k.b)]);
        let ld1 = k.m.load(b1, ptr0);
        k.m.terminate(b1, Term::Br(b2));

        let p2 = k.m.phi(b2, i32t);
        k.m.set_phi(p2, vec![(p1, b1)]);
        let ld2 = k.m.load(b2, ptr0);
        let sum = k.m.bin(b2, Bin::Add, p2, ld1);
        let sum2 = k.m.bin(b2, Bin::Add, sum, ld2);
        k.m.call(b2, k.writes, vec![sum2, k1]);
        k.m.terminate(b2, Term::Ret);

        k.m.optimise(FOLD | REUSE | LOADS | DEAD);
        let reached = k.m.reached();
        assert_eq!(reached.iter().filter(|&&r| r).count(), 1);
        assert!(matches!(k.m.blocks[k.b].term, Some(Term::Ret)));
        let load_count = k.m.blocks[k.b]
            .body
            .iter()
            .filter(|&&id| matches!(k.m.insts[id as usize].op, Op::Load(_)))
            .count();
        assert_eq!(load_count, 2, "cross-block duplicate LDS load after store must reuse");
        k.m.write();

        // 2. Empty dead diamond collapses completely into a single straight-line block.
        let mut m = Module::default();
        let i32t = m.int(32);
        let void = m.void();
        let fty = m.func_ty(i32t, vec![i32t, i32t]);
        m.ptr(fty);
        let reads = m.function("dx.op.bufferLoad.i32", fty, Some(Attr::ReadOnly), false);
        let writes = m.function("dx.op.bufferStore.i32", fty, Some(Attr::NoUnwind), false);
        let main_ty = m.func_ty(void, vec![]);
        m.ptr(main_ty);
        m.function("main", main_ty, None, true);
        let b = m.new_block();
        let (one, two) = (m.i32(1), m.i32(2));
        let x = m.call(b, reads, vec![one, one]);
        let y = m.call(b, reads, vec![two, two]);
        let c = m.cmp(b, pred::IULT, x, y);
        let (then, other, join) = (m.new_block(), m.new_block(), m.new_block());
        m.terminate(b, Term::CondBr(c, then, other));
        let _dead_then = m.bin(then, Bin::Add, x, y);
        let _dead_other = m.bin(other, Bin::Xor, x, y);
        m.terminate(then, Term::Br(join));
        m.terminate(other, Term::Br(join));
        let p = m.phi(join, i32t);
        m.set_phi(p, vec![(x, then), (x, other)]);
        m.call(join, writes, vec![p, y]);
        m.terminate(join, Term::Ret);
        m.optimise(ALL);
        assert_eq!(m.reached().iter().filter(|&&r| r).count(), 1);
        assert!(matches!(m.blocks[b].term, Some(Term::Ret)));
        assert_eq!(stores(&m, b), [[x, y]]);
        m.write();

        // 3. Negative controls: live loop header and degenerate dead phi cycle.
        let mut k = kit();
        let i32t = k.m.int(32);
        let (k0, k1, k4) = (k.m.i32(0), k.m.i32(1), k.m.i32(4));
        let (head, pre, dead_cyc, exit) =
            (k.m.new_block(), k.m.new_block(), k.m.new_block(), k.m.new_block());
        k.m.terminate(k.b, Term::Br(head));
        let iv = k.m.phi(head, i32t);
        let next = k.m.bin(head, Bin::Add, iv, k1);
        let more = k.m.cmp(head, pred::IULT, next, k4);
        k.m.terminate(head, Term::CondBr(more, head, pre));
        k.m.set_phi(iv, vec![(k0, k.b), (next, head)]);
        k.m.call(pre, k.writes, vec![next, k0]);
        k.m.terminate(pre, Term::Br(dead_cyc));
        let ca = k.m.phi(dead_cyc, i32t);
        let cb = k.m.phi(dead_cyc, i32t);
        k.m.set_phi(ca, vec![(cb, pre)]);
        k.m.set_phi(cb, vec![(ca, pre)]);
        k.m.call(dead_cyc, k.writes, vec![next, k1]);
        k.m.terminate(dead_cyc, Term::Br(exit));
        k.m.terminate(exit, Term::Ret);
        // Without DEAD first, dead phi cycle prevents merging `dead_cyc` into `pre`.
        k.m.optimise(FOLD);
        assert!(matches!(k.m.blocks[pre].term, Some(Term::Br(t)) if t == dead_cyc));
        assert!(!k.m.blocks[dead_cyc].phis.is_empty());
        k.m.write();
        // With FULL passes, `drop_dead_insts` clears the dead cycle and coalesces cleanly.
        k.m.optimise(ALL);
        assert!(matches!(k.m.blocks[pre].term, Some(Term::Ret)));
        assert_eq!(stores(&k.m, pre), [[next, k0], [next, k1]]);
        k.m.write();
    }

    #[test]
    fn simplify_cfg_resolves_descending_block_phi_chain() {
        let mut k = kit();
        let i32t = k.m.int(32);
        let (one, two) = (k.m.i32(1), k.m.i32(2));
        let x_val = k.m.call(k.b, k.reads, vec![one, one]);
        let y_val = k.m.call(k.b, k.reads, vec![two, two]);
        let cond = k.m.cmp(k.b, pred::IULT, x_val, y_val);
        // Blocks in non-topological index order: chain `x(3) -> a(1) -> b(2)`.
        let a = k.m.new_block(); // 1
        let b = k.m.new_block(); // 2
        let x = k.m.new_block(); // 3
        let alt = k.m.new_block(); // 4
        k.m.terminate(k.b, Term::CondBr(cond, x, alt));
        k.m.call(alt, k.writes, vec![y_val, one]);
        k.m.terminate(alt, Term::Ret);

        // Allocate `p_b` before `p_a` so `p_b < p_a` in `insts`.
        let p_b = k.m.phi(b, i32t);
        let p_a = k.m.phi(a, i32t);
        k.m.set_phi(p_a, vec![(x_val, x)]);
        k.m.set_phi(p_b, vec![(p_a, a)]);

        k.m.terminate(x, Term::Br(a));
        k.m.terminate(a, Term::Br(b));
        k.m.call(b, k.writes, vec![p_b, two]);
        k.m.terminate(b, Term::Ret);

        k.m.optimise(FOLD | DEAD);
        let reached = k.m.reached();
        assert!(!reached[a] && !reached[b], "a and b must coalesce into x");
        assert!(reached[x]);
        assert!(matches!(k.m.blocks[x].term, Some(Term::Ret)));
        assert_eq!(stores(&k.m, x), [[x_val, two]]);
        k.m.write();
    }

    #[test]
    fn simplify_cfg_prune_then_coalesce_resolves_phi_via_repl() {
        // Exercises `prune()` -> `simplify_cfg` coalesce `repl` rewriting in one round.
        let mut k = kit();
        let i32t = k.m.int(32);
        let (k0, k1, k2) = (k.m.i32(0), k.m.i32(1), k.m.i32(2));
        let v1 = k.m.call(k.b, k.reads, vec![k0, k0]);
        let v2 = k.m.call(k.b, k.reads, vec![k1, k1]);
        let true_k = k.m.bool(true);
        // Descending block indices: exit(3) -> alt(2) -> join `j`(1), dead `o`(4).
        let j = k.m.new_block(); // 1
        let alt = k.m.new_block(); // 2
        let exit = k.m.new_block(); // 3
        let o = k.m.new_block(); // 4
        k.m.terminate(k.b, Term::CondBr(true_k, j, o));
        k.m.terminate(o, Term::Br(j));

        let phi = k.m.phi(j, i32t);
        k.m.set_phi(phi, vec![(v1, k.b), (v2, o)]);
        let cond_in = k.m.call(k.b, k.reads, vec![k2, k2]);
        let c = k.m.cmp(j, pred::IULT, phi, cond_in);
        k.m.terminate(j, Term::CondBr(c, exit, alt));

        k.m.call(alt, k.writes, vec![phi, k2]);
        k.m.terminate(alt, Term::Br(exit));
        let succ_phi = k.m.phi(exit, i32t);
        k.m.set_phi(succ_phi, vec![(phi, j), (k0, alt)]);
        k.m.call(exit, k.writes, vec![succ_phi, k1]);
        k.m.terminate(exit, Term::Ret);

        // Run `prune` + `simplify_cfg` directly (no `merge` beforehand) so `repl` fires.
        assert!(k.m.prune());
        assert!(k.m.simplify_cfg(None));
        let reached = k.m.reached();
        assert!(!reached[j] && !reached[o], "j must coalesce into entry after prune");
        let Some(Term::CondBr(term_c, _, _)) = k.m.blocks[k.b].term else {
            panic!("expected CondBr in entry");
        };
        let &Op::Cmp(_, ca, _) = &k.m.insts[match term_c {
            V::Inst(id) => id as usize,
            _ => panic!("expected cmp inst as condition"),
        }]
        .op
        else {
            panic!("expected cmp op");
        };
        assert_eq!(ca, v1, "cmp operand must resolve through repl to v1");
        assert_eq!(stores(&k.m, alt), [[v1, k2]], "store operand must resolve to v1");
        let Op::Phi(inc) = &k.m.insts[match succ_phi {
            V::Inst(id) => id as usize,
            _ => panic!("expected phi inst"),
        }]
        .op
        else {
            panic!("expected phi");
        };
        assert_eq!(inc, &[(v1, k.b), (k0, alt)], "successor phi must rewrite operand and block");
        k.m.write();
    }

    #[test]
    fn simplify_cfg_condbr_same_target_agreeing_phis_folds() {
        let mut k = kit();
        let i32t = k.m.int(32);
        let (k0, k1, k2) = (k.m.i32(0), k.m.i32(1), k.m.i32(2));
        let x = k.m.call(k.b, k.reads, vec![k0, k0]);
        let y = k.m.call(k.b, k.reads, vec![k1, k1]);
        let cond = k.m.cmp(k.b, pred::IULT, x, y);
        let b = k.m.new_block();
        let z = k.m.new_block();
        let t = k.m.new_block();
        let br_c = k.m.cmp(b, pred::IULT, y, k2);
        k.m.terminate(k.b, Term::CondBr(cond, b, z));
        k.m.terminate(b, Term::CondBr(br_c, t, t));
        k.m.terminate(z, Term::Br(t));
        let p = k.m.phi(t, i32t);
        k.m.set_phi(p, vec![(x, b), (x, b), (y, z)]);
        k.m.call(t, k.writes, vec![p, k0]);
        k.m.terminate(t, Term::Ret);

        assert!(k.m.simplify_cfg(None));
        assert!(matches!(k.m.blocks[b].term, Some(Term::Br(dst)) if dst == t));
        let Op::Phi(inc) = &k.m.insts[match p {
            V::Inst(id) => id as usize,
            _ => panic!("expected phi"),
        }]
        .op
        else {
            panic!("expected phi op");
        };
        assert_eq!(inc, &[(x, b), (y, z)]);
        k.m.write();
    }

    #[test]
    fn simplify_cfg_condbr_same_target_disagreeing_phis_kept() {
        let mut k = kit();
        let i32t = k.m.int(32);
        let (k0, k1) = (k.m.i32(0), k.m.i32(1));
        let x = k.m.call(k.b, k.reads, vec![k0, k0]);
        let y = k.m.call(k.b, k.reads, vec![k1, k1]);
        let cond = k.m.cmp(k.b, pred::IULT, x, y);
        let b = k.m.new_block();
        let t = k.m.new_block();
        k.m.terminate(k.b, Term::Br(b));
        k.m.terminate(b, Term::CondBr(cond, t, t));
        let p = k.m.phi(t, i32t);
        k.m.set_phi(p, vec![(x, b), (y, b)]);
        k.m.call(t, k.writes, vec![p, k0]);
        k.m.terminate(t, Term::Ret);

        k.m.optimise(ALL);
        assert!(matches!(k.m.blocks[k.b].term, Some(Term::CondBr(_, a, c)) if a == t && c == t));
        let Op::Phi(inc) = &k.m.insts[match p {
            V::Inst(id) => id as usize,
            _ => panic!("expected phi"),
        }]
        .op
        else {
            panic!("expected phi op");
        };
        assert_eq!(inc.len(), 2);
        k.m.write();
    }

    #[test]
    fn simplify_cfg_condbr_self_loop_same_target() {
        let mut k = kit();
        let (k0, k1) = (k.m.i32(0), k.m.i32(1));
        let x = k.m.call(k.b, k.reads, vec![k0, k0]);
        let cond = k.m.cmp(k.b, pred::IULT, x, k1);
        let b = k.m.new_block();
        k.m.terminate(k.b, Term::Br(b));
        k.m.call(b, k.writes, vec![x, k0]);
        k.m.terminate(b, Term::CondBr(cond, b, b));

        k.m.optimise(ALL);
        let reached = k.m.reached();
        assert!(reached[k.b] && reached[b], "loop entry k.b and self-loop b remain distinct");
        assert!(matches!(k.m.blocks[b].term, Some(Term::Br(dst)) if dst == b));
        k.m.write();
    }

    #[test]
    fn simplify_cfg_thread_into_existing_pred_target_phi_free() {
        let mut k = kit();
        let (k0, k1) = (k.m.i32(0), k.m.i32(1));
        let x = k.m.call(k.b, k.reads, vec![k0, k0]);
        let y = k.m.call(k.b, k.reads, vec![k1, k1]);
        let cond = k.m.cmp(k.b, pred::IULT, x, y);
        let e = k.m.new_block();
        let t = k.m.new_block();
        k.m.terminate(k.b, Term::CondBr(cond, e, t));
        k.m.terminate(e, Term::Br(t));
        k.m.call(t, k.writes, vec![x, k1]);
        k.m.terminate(t, Term::Ret);

        k.m.optimise(ALL);
        let reached = k.m.reached();
        assert!(!reached[e] && !reached[t]);
        assert!(matches!(k.m.blocks[k.b].term, Some(Term::Ret)));
        assert_eq!(stores(&k.m, k.b), [[x, k1]]);
        k.m.write();
    }

    #[test]
    fn simplify_cfg_no_thread_into_phi_target() {
        let mut k = kit();
        let i32t = k.m.int(32);
        let (k0, k1) = (k.m.i32(0), k.m.i32(1));
        let v1 = k.m.call(k.b, k.reads, vec![k0, k0]);
        let v2 = k.m.call(k.b, k.reads, vec![k1, k1]);
        let cond = k.m.cmp(k.b, pred::IULT, v1, v2);
        let e = k.m.new_block();
        let t = k.m.new_block();
        k.m.terminate(k.b, Term::CondBr(cond, e, t));
        k.m.terminate(e, Term::Br(t));
        let p = k.m.phi(t, i32t);
        k.m.set_phi(p, vec![(v1, e), (v2, k.b)]);
        k.m.call(t, k.writes, vec![p, k0]);
        k.m.terminate(t, Term::Ret);

        k.m.optimise(ALL);
        let reached = k.m.reached();
        assert!(reached[e] && reached[t], "empty edge block e must stay for t's phi");
        assert!(matches!(k.m.blocks[k.b].term, Some(Term::CondBr(_, a, b)) if a == e && b == t));
        let Op::Phi(inc) = &k.m.insts[match p {
            V::Inst(id) => id as usize,
            _ => panic!("expected phi"),
        }]
        .op
        else {
            panic!("expected phi op");
        };
        assert_eq!(inc, &[(v1, e), (v2, k.b)]);
        k.m.write();
    }

    #[test]
    fn simplify_cfg_trampoline_cycle_terminates() {
        let mut k = kit();
        let (k0, k1) = (k.m.i32(0), k.m.i32(1));
        let x = k.m.call(k.b, k.reads, vec![k0, k0]);
        let cond = k.m.cmp(k.b, pred::IULT, x, k1);
        let e1 = k.m.new_block();
        let e2 = k.m.new_block();
        let exit = k.m.new_block();
        k.m.terminate(k.b, Term::CondBr(cond, e1, exit));
        k.m.terminate(e1, Term::Br(e2));
        k.m.terminate(e2, Term::Br(e1));
        k.m.call(exit, k.writes, vec![x, k0]);
        k.m.terminate(exit, Term::Ret);

        k.m.optimise(ALL);
        let reached = k.m.reached();
        let live_empty: Vec<usize> = [e1, e2].into_iter().filter(|&b| reached[b]).collect();
        assert_eq!(live_empty.len(), 1, "cycle collapses to a single self-loop block");
        let rep = live_empty[0];
        assert!(matches!(k.m.blocks[rep].term, Some(Term::Br(dst)) if dst == rep));
        k.m.write();
    }

    #[test]
    fn simplify_cfg_trampoline_chain_descending_indices() {
        let mut k = kit();
        let (k0, k1, k2, k3, k4, k5) = (
            k.m.i32(0),
            k.m.i32(1),
            k.m.i32(2),
            k.m.i32(3),
            k.m.i32(4),
            k.m.i32(5),
        );
        let x = k.m.call(k.b, k.reads, vec![k0, k0]);
        let c0 = k.m.cmp(k.b, pred::IULT, x, k1);
        let c1 = k.m.cmp(k.b, pred::IULT, x, k2);
        let c2 = k.m.cmp(k.b, pred::IULT, x, k3);
        let c3 = k.m.cmp(k.b, pred::IULT, x, k4);
        let c4 = k.m.cmp(k.b, pred::IULT, x, k5);
        let e1 = k.m.new_block();
        let e2 = k.m.new_block();
        let e3 = k.m.new_block();
        let t = k.m.new_block();
        let p0 = k.m.new_block();
        let p1 = k.m.new_block();
        let p2 = k.m.new_block();
        let p3 = k.m.new_block();
        let p4 = k.m.new_block();
        // Every node in `e3 -> e2 -> e1 -> t` has `pred_count >= 2` (e3: 3, e2: 2, e1: 2, t: 2),
        // blocking Step 2 coalescing so Step 3 threads `p4`, folds `p0`/`p2`, and reaps `e3 -> e2 -> e1`.
        k.m.terminate(k.b, Term::CondBr(c0, p0, p1));
        k.m.call(p0, k.writes, vec![x, k0]);
        k.m.terminate(p0, Term::CondBr(c1, e3, e2));
        k.m.call(p1, k.writes, vec![x, k1]);
        k.m.terminate(p1, Term::CondBr(c2, p2, p3));
        k.m.call(p2, k.writes, vec![x, k2]);
        k.m.terminate(p2, Term::CondBr(c3, e3, e1));
        k.m.call(p3, k.writes, vec![x, k3]);
        k.m.terminate(p3, Term::CondBr(c4, p4, t));
        k.m.call(p4, k.writes, vec![x, k4]);
        k.m.terminate(p4, Term::Br(e3));
        k.m.terminate(e3, Term::Br(e2));
        k.m.terminate(e2, Term::Br(e1));
        k.m.terminate(e1, Term::Br(t));
        k.m.call(t, k.writes, vec![x, k0]);
        k.m.terminate(t, Term::Ret);

        assert!(k.m.simplify_cfg(None));
        let reached = k.m.reached();
        assert!(!reached[e3] && !reached[e2] && !reached[e1] && reached[t]);
        assert!(matches!(k.m.blocks[p0].term, Some(Term::Br(dst)) if dst == t));
        assert!(matches!(k.m.blocks[p2].term, Some(Term::Br(dst)) if dst == t));
        assert!(matches!(k.m.blocks[p4].term, Some(Term::Br(dst)) if dst == t));
        k.m.write();
    }

    #[test]
    fn simplify_cfg_coalesces_latch_into_header_self_loop() {
        let mut k = kit();
        let i32t = k.m.int(32);
        let (k0, k1, k4) = (k.m.i32(0), k.m.i32(1), k.m.i32(4));
        let h = k.m.new_block();
        let l = k.m.new_block();
        let exit = k.m.new_block();
        k.m.terminate(k.b, Term::Br(h));
        let iv = k.m.phi(h, i32t);
        k.m.terminate(h, Term::Br(l));
        let next = k.m.bin(l, Bin::Add, iv, k1);
        let c = k.m.cmp(l, pred::IULT, next, k4);
        k.m.terminate(l, Term::CondBr(c, h, exit));
        k.m.set_phi(iv, vec![(k0, k.b), (next, l)]);
        k.m.call(exit, k.writes, vec![next, k0]);
        k.m.terminate(exit, Term::Ret);

        k.m.optimise(ALL);
        let reached = k.m.reached();
        assert!(reached[h] && !reached[l], "latch l must coalesce into h");
        let Op::Phi(inc) = &k.m.insts[match iv {
            V::Inst(id) => id as usize,
            _ => panic!("expected phi"),
        }]
        .op
        else {
            panic!("expected phi op");
        };
        assert_eq!(inc, &[(k0, k.b), (next, h)]);
        k.m.single_latches();
        k.m.write();
    }

    #[test]
    fn simplify_cfg_ignores_unreachable_preds_fold_only_and_dead() {
        for passes in [FOLD, ALL] {
            let mut k = kit();
            let i32t = k.m.int(32);
            let (k0, k1) = (k.m.i32(0), k.m.i32(1));
            let x = k.m.call(k.b, k.reads, vec![k0, k0]);
            let c = k.m.cmp(k.b, pred::IULT, x, k1);
            let b = k.m.new_block();
            let u1 = k.m.new_block();
            let u2 = k.m.new_block();
            k.m.terminate(k.b, Term::Br(b));
            let p = k.m.phi(b, i32t);
            k.m.set_phi(p, vec![(x, k.b)]);
            k.m.call(b, k.writes, vec![p, k0]);
            k.m.terminate(b, Term::Ret);
            // Unreachable cycle referencing `p` and branching into `b`.
            let bt = k.m.bool(true);
            let uc = k.m.bin(u1, Bin::Xor, c, bt);
            let _ = k.m.bin(u1, Bin::Add, p, k1);
            k.m.terminate(u1, Term::CondBr(uc, u2, b));
            k.m.terminate(u2, Term::Br(u1));

            k.m.optimise(passes);
            k.m.write();
        }
    }

    #[test]
    fn simplify_cfg_preserves_dedicated_loop_exit() {
        let mut k = kit();
        let i32t = k.m.int(32);
        let (k0, k1, k4) = (k.m.i32(0), k.m.i32(1), k.m.i32(4));
        let init_v = k.m.call(k.b, k.reads, vec![k0, k0]);
        let init_c = k.m.cmp(k.b, pred::IULT, init_v, k4);
        let h = k.m.new_block();
        let exit_edge = k.m.new_block();
        let other_arm = k.m.new_block();
        let multi_exit = k.m.new_block();
        k.m.terminate(k.b, Term::CondBr(init_c, h, other_arm));
        let iv = k.m.phi(h, i32t);
        let next = k.m.bin(h, Bin::Add, iv, k1);
        let cont = k.m.cmp(h, pred::IULT, next, k4);
        k.m.terminate(h, Term::CondBr(cont, h, exit_edge));
        k.m.set_phi(iv, vec![(k0, k.b), (next, h)]);
        k.m.terminate(exit_edge, Term::Br(multi_exit));
        k.m.call(other_arm, k.writes, vec![init_v, k1]);
        k.m.terminate(other_arm, Term::Br(multi_exit));
        k.m.call(multi_exit, k.writes, vec![init_v, k0]);
        k.m.terminate(multi_exit, Term::Ret);

        k.m.optimise(ALL);
        let reached = k.m.reached();
        assert!(reached[exit_edge], "dedicated loop exit edge must be preserved");
        assert!(matches!(k.m.blocks[h].term, Some(Term::CondBr(_, back, ex)) if back == h && ex == exit_edge));
        k.m.write();
    }

    #[test]
    fn simplify_cfg_no_shared_latch_created() {
        let mut k = kit();
        let i32t = k.m.int(32);
        let (k0, k1, k4) = (k.m.i32(0), k.m.i32(1), k.m.i32(4));
        let h_out = k.m.new_block();
        let h_in = k.m.new_block();
        let l_out = k.m.new_block();
        let exit = k.m.new_block();
        k.m.terminate(k.b, Term::Br(h_out));

        let iv_out = k.m.phi(h_out, i32t);
        let next_out = k.m.bin(h_out, Bin::Add, iv_out, k1);
        let cond_out = k.m.cmp(h_out, pred::IULT, next_out, k4);
        k.m.terminate(h_out, Term::CondBr(cond_out, h_in, exit));
        k.m.set_phi(iv_out, vec![(k0, k.b), (next_out, l_out)]);

        let iv_in = k.m.phi(h_in, i32t);
        let next_in = k.m.bin(h_in, Bin::Add, iv_in, k1);
        let cond_in = k.m.cmp(h_in, pred::IULT, next_in, k4);
        k.m.call(h_in, k.writes, vec![iv_in, iv_out]);
        k.m.terminate(h_in, Term::CondBr(cond_in, h_in, l_out));
        k.m.set_phi(iv_in, vec![(k0, h_out), (next_in, h_in)]);

        k.m.terminate(l_out, Term::Br(h_out));
        k.m.call(exit, k.writes, vec![next_out, k0]);
        k.m.terminate(exit, Term::Ret);

        k.m.optimise(ALL);
        k.m.single_latches();
        let reached = k.m.reached();
        // Ensure no single block branches back to both h_out and h_in.
        for (b, blk) in k.m.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            if let Some(Term::CondBr(_, t, f)) = blk.term {
                assert!(
                    !((t == h_in && f == h_out) || (t == h_out && f == h_in)),
                    "block {b} must not share a latch for both loops"
                );
            }
        }
        k.m.write();
    }

    #[test]
    fn optimise_final_dce_runs_after_last_cfg_change() {
        let mut k = kit();
        let (k0, k1) = (k.m.i32(0), k.m.i32(1));
        let dead_arg = k.m.call(k.b, k.reads, vec![k0, k0]);
        let cmp = k.m.cmp(k.b, pred::IULT, dead_arg, k1);
        let e1 = k.m.new_block();
        let e2 = k.m.new_block();
        let exit = k.m.new_block();
        k.m.terminate(k.b, Term::CondBr(cmp, e1, e2));
        k.m.terminate(e1, Term::Br(exit));
        k.m.terminate(e2, Term::Br(exit));
        k.m.call(exit, k.writes, vec![k0, k1]);
        k.m.terminate(exit, Term::Ret);

        k.m.optimise(ALL);
        assert!(matches!(k.m.blocks[k.b].term, Some(Term::Ret)));
        assert_eq!(stores(&k.m, k.b), [[k0, k1]]);
        assert!(
            !k.m.funcs.iter().any(|f| f.name == "dx.op.bufferLoad.i32"),
            "now-unused ReadOnly declaration must be dropped after final DCE"
        );
        k.m.write();
    }

    #[test]
    fn optimise_single_pass_flags_do_not_panic() {
        for flag in [DEAD, FOLD, FIRST, 0] {
            let mut m = build_random_module(7);
            m.optimise(flag);
            m.write();
        }
    }

    #[test]
    fn optimise_is_idempotent_with_cfg_simplification() {
        for seed in 0..30u64 {
            let mut m = build_random_module(seed);
            m.optimise(ALL);
            let b1 = m.write();
            m.optimise(ALL);
            let b2 = m.write();
            assert_eq!(b1, b2, "optimise(ALL) not idempotent on seed {seed}");
        }
    }

    #[test]
    fn loads_lanes_reuse_after_coalesce_but_not_across_join() {
        let build_wave_kit = || {
            let mut k = kit();
            let i1 = k.m.int(1);
            let i32t = k.m.int(32);
            let wty = k.m.func_ty(i1, vec![i32t, i1]);
            k.m.ptr(wty);
            let wave = k.m.function("waveAnyTrue.i1", wty, Some(Attr::ReadOnly), false);
            (k, wave)
        };
        let wave_calls = |m: &Module| -> usize {
            let reached = m.reached();
            m.blocks
                .iter()
                .enumerate()
                .filter(|&(b, _)| reached[b])
                .flat_map(|(_, blk)| blk.body.iter())
                .filter(|&&i| matches!(&m.insts[i as usize].op, Op::Call(f, _) if m.funcs[*f as usize].name == "waveAnyTrue.i1"))
                .count()
        };

        // 1. Coalesced `b -> b1` allows identical wave ops to merge within the combined block.
        let (mut k, wave) = build_wave_kit();
        let (k0, k1, op101) = (k.m.i32(0), k.m.i32(1), k.m.i32(101));
        let cond_src = k.m.call(k.b, k.reads, vec![k0, k0]);
        let bcond = k.m.cmp(k.b, pred::IULT, cond_src, k1);
        let w1 = k.m.call(k.b, wave, vec![op101, bcond]);
        let b1 = k.m.new_block();
        k.m.terminate(k.b, Term::Br(b1));
        let w2 = k.m.call(b1, wave, vec![op101, bcond]);
        let s1 = k.m.select(b1, w1, k1, k0);
        let s2 = k.m.select(b1, w2, k1, k0);
        let sum = k.m.bin(b1, Bin::Add, s1, s2);
        k.m.call(b1, k.writes, vec![sum, k0]);
        k.m.terminate(b1, Term::Ret);
        k.m.optimise(ALL);
        assert_eq!(wave_calls(&k.m), 1, "wave ops must reuse once b -> b1 coalesces");
        k.m.write();

        // 2. Across a non-empty diamond join, `join` cannot reuse `b`'s wave op.
        let (mut k, wave) = build_wave_kit();
        let (k0, k1, k2, op101) = (k.m.i32(0), k.m.i32(1), k.m.i32(2), k.m.i32(101));
        let cond_src = k.m.call(k.b, k.reads, vec![k0, k0]);
        let bcond = k.m.cmp(k.b, pred::IULT, cond_src, k1);
        let w_pre = k.m.call(k.b, wave, vec![op101, bcond]);
        let (bt, bf, join) = (k.m.new_block(), k.m.new_block(), k.m.new_block());
        k.m.terminate(k.b, Term::CondBr(bcond, bt, bf));
        k.m.call(bt, k.writes, vec![k1, k0]);
        k.m.terminate(bt, Term::Br(join));
        k.m.call(bf, k.writes, vec![k2, k0]);
        k.m.terminate(bf, Term::Br(join));
        let w_join = k.m.call(join, wave, vec![op101, bcond]);
        let s_pre = k.m.select(join, w_pre, k1, k0);
        let s_join = k.m.select(join, w_join, k1, k0);
        let sum = k.m.bin(join, Bin::Add, s_pre, s_join);
        k.m.call(join, k.writes, vec![sum, k1]);
        k.m.terminate(join, Term::Ret);
        k.m.optimise(ALL);
        assert_eq!(wave_calls(&k.m), 2, "wave op in join must not reuse pre-branch wave op");
        k.m.write();
    }

    #[test]
    fn retype_float_phis_eliminates_loop_bitcasts_preserves_bits_and_validates() {
        // 1. Unit IR: i32 PHI carrying Bitcast(f32 -> i32), -0.0, denormal, and qNaN retypes to f32.
        let mut k = kit();
        let (i32t, f32t) = (k.m.int(32), k.m.float());
        let (k0, k1, k_nzero, k_denorm, k_nan) = (
            k.m.i32(0),
            k.m.i32(1),
            k.m.i32(0x8000_0000),
            k.m.i32(0x0000_0001),
            k.m.i32(0x7fc0_0001),
        );
        let init_bits = k.m.call(k.b, k.reads, vec![k0, k0]);
        let pick_nan = k.m.cmp(k.b, pred::EQ, init_bits, k0);
        let pick_denorm = k.m.cmp(k.b, pred::EQ, init_bits, k1);
        let br_nan = k.m.new_block();
        let br_other = k.m.new_block();
        let br_denorm = k.m.new_block();
        let br_nzero = k.m.new_block();
        let head = k.m.new_block();
        let exit = k.m.new_block();
        k.m.terminate(k.b, Term::CondBr(pick_nan, br_nan, br_other));
        k.m.terminate(br_other, Term::CondBr(pick_denorm, br_denorm, br_nzero));
        k.m.terminate(br_nan, Term::Br(head));
        k.m.terminate(br_denorm, Term::Br(head));
        k.m.terminate(br_nzero, Term::Br(head));

        let idx = k.m.phi(head, i32t);
        let f_phi = k.m.phi(head, i32t);
        let f_val = k.m.cast(head, Cast::Bitcast, f_phi, f32t);
        let one_f = k.m.f32(1.0f32.to_bits());
        let f_next = k.m.bin(head, Bin::Add, f_val, one_f);
        let f_next_i = k.m.cast(head, Cast::Bitcast, f_next, i32t);
        let next_idx = k.m.bin(head, Bin::Add, idx, k1);
        let more = k.m.cmp(head, pred::IULT, next_idx, k1);
        k.m.terminate(head, Term::CondBr(more, head, exit));
        k.m.set_phi(
            idx,
            vec![(k0, br_nan), (k0, br_denorm), (k0, br_nzero), (next_idx, head)],
        );
        k.m.set_phi(
            f_phi,
            vec![
                (k_nan, br_nan),
                (k_denorm, br_denorm),
                (k_nzero, br_nzero),
                (f_next_i, head),
            ],
        );

        let f_exit = k.m.cast(exit, Cast::Bitcast, f_phi, f32t);
        let f_exit_scaled = k.m.bin(exit, Bin::Add, f_exit, one_f);
        let f_exit_int = k.m.cast(exit, Cast::FpToSi, f_exit_scaled, i32t);
        let out_mix = k.m.bin(exit, Bin::Add, f_exit_int, idx);
        k.m.call(exit, k.writes, vec![k0, out_mix]);
        k.m.terminate(exit, Term::Ret);

        k.m.optimise(FOLD | DEAD);
        let V::Inst(idx_id) = idx else { unreachable!() };
        let V::Inst(f_phi_id) = f_phi else { unreachable!() };
        assert_eq!(k.m.insts[idx_id as usize].ty, i32t, "integer induction phi stays i32");
        assert_eq!(k.m.insts[f_phi_id as usize].ty, f32t, "float loop phi must retype to f32");
        let Op::Phi(inc) = &k.m.insts[f_phi_id as usize].op else {
            panic!()
        };
        let has_bits = |bits: u32| {
            inc.iter().any(|&(v, _)| match v {
                V::Const(c) => matches!(k.m.consts[c as usize].1, Const::Float(b) if b == bits),
                _ => false,
            })
        };
        assert!(has_bits(0x7fc0_0001), "qNaN payload bit pattern must be preserved");
        assert!(has_bits(0x0000_0001), "denormal bit pattern must be preserved");
        assert!(has_bits(0x8000_0000), "-0.0 bit pattern must be preserved");
        assert!(inc.iter().any(|&(v, _)| v == f_next), "backedge must take f_next directly");

        // 2. Real Shader container validated by dxil.dll.
        let mut s = crate::emit::shader::Shader::new(false);
        s.threads = Some([1, 1, 1]);
        s.user_data = 1;
        let ud = s.user_data_handle();
        let (e, si32, sf32) = (s.entry, s.t.i32, s.t.f32);
        let cbuf_ret = s.m.named_struct("dx.types.CBufRet.f32", vec![sf32; 4]);
        let (sk0, sk1, sk4) = (s.m.i32(0), s.m.i32(1), s.m.i32(4));
        let seed_cb = s.op(e, "cbufferLoadLegacy.f32", Attr::ReadOnly, cbuf_ret, 59, &[ud, sk0]);
        let seed_f = s.m.extract(e, seed_cb, 0);
        let seed_f_i = s.m.cast(e, Cast::Bitcast, seed_f, si32);
        let head_b = s.m.new_block();
        let exit_b = s.m.new_block();
        s.m.terminate(e, Term::Br(head_b));
        let i_phi = s.m.phi(head_b, si32);
        let acc_i_phi = s.m.phi(head_b, si32);
        let acc_f = s.m.cast(head_b, Cast::Bitcast, acc_i_phi, sf32);
        let half_f = s.m.f32(0.5f32.to_bits());
        let acc_next_f = s.m.bin(head_b, Bin::Add, acc_f, half_f);
        let acc_next_i = s.m.cast(head_b, Cast::Bitcast, acc_next_f, si32);
        let i_next = s.m.bin(head_b, Bin::Add, i_phi, sk1);
        let cont = s.m.cmp(head_b, pred::IULT, i_next, sk4);
        s.m.terminate(head_b, Term::CondBr(cont, head_b, exit_b));
        s.m.set_phi(i_phi, vec![(sk0, e), (i_next, head_b)]);
        s.m.set_phi(acc_i_phi, vec![(seed_f_i, e), (acc_next_i, head_b)]);
        let final_f = s.m.cast(exit_b, Cast::Bitcast, acc_i_phi, sf32);
        let uav = s.heap_handle(exit_b, sk0, false, false, (11 | 0x1000, 0));
        let undef_f = s.m.undef(sf32);
        let undef = s.m.undef(si32);
        let mask1 = k_mask(&mut s.m);
        s.op(
            exit_b,
            "rawBufferStore.f32",
            Attr::NoUnwind,
            s.t.void,
            140,
            &[uav, sk0, undef, final_f, undef_f, undef_f, undef_f, mask1, sk4],
        );
        s.m.terminate(exit_b, Term::Ret);

        let V::Inst(acc_phi_id) = acc_i_phi else { unreachable!() };
        s.m.optimise(ALL);
        assert_eq!(s.m.insts[acc_phi_id as usize].ty, sf32);
        let mut dxil = s.finish();
        #[cfg(windows)]
        if let Some(path) = crate::emit::validator::Validator::default_path() {
            let mut v = crate::emit::validator::Validator::load(Some(&path))
                .expect("Windows SDK dxil.dll validator should load");
            v.validate(&mut dxil).unwrap();
        }
    }

    fn k_mask(m: &mut Module) -> V {
        m.i8(1)
    }

    #[test]
    fn retype_float_phis_rejects_signaling_nan_bits() {
        let mut k = kit();
        let (i32t, f32t) = (k.m.int(32), k.m.float());
        let (k0, k1, k_snan, k_inf) = (
            k.m.i32(0),
            k.m.i32(1),
            k.m.i32(0x7f80_0001),
            k.m.i32(0x7f80_0000),
        );
        let sel_in = k.m.call(k.b, k.reads, vec![k0, k0]);
        let cond = k.m.cmp(k.b, pred::EQ, sel_in, k0);
        let (br_a, br_b, head, exit) = (
            k.m.new_block(),
            k.m.new_block(),
            k.m.new_block(),
            k.m.new_block(),
        );
        k.m.terminate(k.b, Term::CondBr(cond, br_a, br_b));
        k.m.terminate(br_a, Term::Br(head));
        k.m.terminate(br_b, Term::Br(head));

        let idx = k.m.phi(head, i32t);
        let snan_phi = k.m.phi(head, i32t);
        let inf_phi = k.m.phi(head, i32t);
        let one_f = k.m.f32(1.0f32.to_bits());
        let snan_f = k.m.cast(head, Cast::Bitcast, snan_phi, f32t);
        let snan_next = k.m.bin(head, Bin::Add, snan_f, one_f);
        let snan_next_i = k.m.cast(head, Cast::Bitcast, snan_next, i32t);
        let inf_f = k.m.cast(head, Cast::Bitcast, inf_phi, f32t);
        let inf_next = k.m.bin(head, Bin::Add, inf_f, one_f);
        let inf_next_i = k.m.cast(head, Cast::Bitcast, inf_next, i32t);
        let next_idx = k.m.bin(head, Bin::Add, idx, k1);
        let more = k.m.cmp(head, pred::IULT, next_idx, k1);
        k.m.terminate(head, Term::CondBr(more, head, exit));
        k.m.set_phi(idx, vec![(k0, br_a), (k0, br_b), (next_idx, head)]);
        k.m.set_phi(
            snan_phi,
            vec![(k_snan, br_a), (k_inf, br_b), (snan_next_i, head)],
        );
        k.m.set_phi(
            inf_phi,
            vec![(k_inf, br_a), (k_inf, br_b), (inf_next_i, head)],
        );

        let snan_out = k.m.cast(exit, Cast::Bitcast, snan_phi, f32t);
        let inf_out = k.m.cast(exit, Cast::Bitcast, inf_phi, f32t);
        let sum_f = k.m.bin(exit, Bin::Add, snan_out, inf_out);
        let sum_i = k.m.cast(exit, Cast::FpToUi, sum_f, i32t);
        k.m.call(exit, k.writes, vec![k0, sum_i]);
        k.m.terminate(exit, Term::Ret);

        k.m.optimise(FOLD | DEAD);
        let V::Inst(snan_id) = snan_phi else { unreachable!() };
        let V::Inst(inf_id) = inf_phi else { unreachable!() };
        assert_eq!(k.m.insts[snan_id as usize].ty, i32t, "sNaN incoming phi must remain i32");
        assert_eq!(k.m.insts[inf_id as usize].ty, f32t, "Inf incoming phi may retype to f32");
        k.m.write();
    }

    #[test]
    fn retype_float_phis_prunes_candidates_feeding_unretyped_cyclic_i32_phi() {
        let mut k = kit();
        let (i32t, f32t) = (k.m.int(32), k.m.float());
        let (k0, k1) = (k.m.i32(0), k.m.i32(1));
        let init_bits = k.m.call(k.b, k.reads, vec![k0, k0]);
        let init_f = k.m.cast(k.b, Cast::Bitcast, init_bits, f32t);
        let init_i = k.m.cast(k.b, Cast::Bitcast, init_f, i32t);

        let loop1 = k.m.new_block();
        let loop2 = k.m.new_block();
        let exit = k.m.new_block();
        k.m.terminate(k.b, Term::Br(loop1));

        let idx = k.m.phi(loop1, i32t);
        let p = k.m.phi(loop1, i32t);
        let s = k.m.phi(loop1, i32t);
        let p_f = k.m.cast(loop1, Cast::Bitcast, p, f32t);
        let one_f = k.m.f32(1.0f32.to_bits());
        let p_next_f = k.m.bin(loop1, Bin::Add, p_f, one_f);
        let p_next_i = k.m.cast(loop1, Cast::Bitcast, p_next_f, i32t);
        let next_idx = k.m.bin(loop1, Bin::Add, idx, k1);
        let more1 = k.m.cmp(loop1, pred::IULT, next_idx, k1);
        k.m.terminate(loop1, Term::CondBr(more1, loop1, loop2));
        k.m.set_phi(idx, vec![(k0, k.b), (next_idx, loop1)]);
        k.m.set_phi(p, vec![(init_i, k.b), (p_next_i, loop1)]);
        k.m.set_phi(s, vec![(init_i, k.b), (p, loop1)]);

        // Cyclic `i32` consumer PHI `q` never reaches a bitcast user, so it stays `i32`.
        // `p` feeds `q`, and `s` consumes `p`; both must be pruned so no dangling `f32`
        // edge enters `q` and no unresolved `s` input remains.
        let q = k.m.phi(loop2, i32t);
        let more2 = k.m.cmp(loop2, pred::IULT, init_bits, k1);
        k.m.set_phi(q, vec![(p, loop1), (q, loop2)]);
        k.m.terminate(loop2, Term::CondBr(more2, loop2, exit));

        let p_out = k.m.cast(exit, Cast::Bitcast, p, f32t);
        let s_out = k.m.cast(exit, Cast::Bitcast, s, f32t);
        let sum_f = k.m.bin(exit, Bin::Add, p_out, s_out);
        let sum_i = k.m.cast(exit, Cast::FpToSi, sum_f, i32t);
        k.m.call(exit, k.writes, vec![k0, sum_i]);
        k.m.terminate(exit, Term::Ret);

        assert!(!k.m.retype_float_phis());
        for phi_v in [p, s, q] {
            let V::Inst(id) = phi_v else { unreachable!() };
            let phi_ty = k.m.insts[id as usize].ty;
            assert_eq!(phi_ty, i32t, "PHI {id} must stay i32");
            let Op::Phi(inc) = &k.m.insts[id as usize].op else {
                panic!()
            };
            for &(v, _) in inc {
                assert_eq!(
                    k.m.type_of(v),
                    phi_ty,
                    "PHI {id} incoming {v:?} must match PHI type"
                );
            }
        }
        k.m.write();
    }

    #[test]
    fn retype_float_phis_rejects_negative_and_max_payload_snan() {
        let mut k = kit();
        let (i32t, f32t) = (k.m.int(32), k.m.float());
        let (k0, k1, one_f) = (k.m.i32(0), k.m.i32(1), k.m.f32(1.0f32.to_bits()));
        let (k_nsnan, k_msnan, k_qnan, k_ninf, k_ndenorm) = (
            k.m.i32(0xff80_0001),
            k.m.i32(0x7fbf_ffff),
            k.m.i32(0xffc0_0001),
            k.m.i32(0xff80_0000),
            k.m.i32(0x8000_0001),
        );
        let sel = k.m.call(k.b, k.reads, vec![k0, k0]);
        let c1 = k.m.cmp(k.b, pred::EQ, sel, k0);
        let b1 = k.m.new_block();
        let b2 = k.m.new_block();
        let head = k.m.new_block();
        let exit = k.m.new_block();
        k.m.terminate(k.b, Term::CondBr(c1, b1, b2));
        k.m.terminate(b1, Term::Br(head));
        k.m.terminate(b2, Term::Br(head));

        let idx = k.m.phi(head, i32t);
        let next_idx = k.m.bin(head, Bin::Add, idx, k1);
        let more = k.m.cmp(head, pred::IULT, next_idx, k1);
        k.m.set_phi(idx, vec![(k0, b1), (k0, b2), (next_idx, head)]);

        let make_loop_phi = |m: &mut Module, init_a: V, init_b: V| {
            let p = m.phi(head, i32t);
            let pf = m.cast(head, Cast::Bitcast, p, f32t);
            let next_f = m.bin(head, Bin::Add, pf, one_f);
            let next_i = m.cast(head, Cast::Bitcast, next_f, i32t);
            m.set_phi(p, vec![(init_a, b1), (init_b, b2), (next_i, head)]);
            (p, m.cast(exit, Cast::Bitcast, p, f32t))
        };

        let (p_nsnan, u_nsnan) = make_loop_phi(&mut k.m, k_nsnan, k_ninf);
        let (p_msnan, u_msnan) = make_loop_phi(&mut k.m, k_msnan, k_ninf);
        let (p_ok, u_ok) = make_loop_phi(&mut k.m, k_qnan, k_ninf);
        let (p_nd, u_nd) = make_loop_phi(&mut k.m, k_ndenorm, k_qnan);
        k.m.terminate(head, Term::CondBr(more, head, exit));

        let s1 = k.m.bin(exit, Bin::Add, u_nsnan, u_msnan);
        let s2 = k.m.bin(exit, Bin::Add, u_ok, u_nd);
        let sum = k.m.bin(exit, Bin::Add, s1, s2);
        let out_i = k.m.cast(exit, Cast::Bitcast, sum, i32t);
        k.m.call(exit, k.writes, vec![k0, out_i]);
        k.m.terminate(exit, Term::Ret);

        assert!(k.m.retype_float_phis());
        let ty_of = |v: V| -> Ty { k.m.type_of(v) };
        assert_eq!(ty_of(p_nsnan), i32t, "negative sNaN 0xff80_0001 must stay i32");
        assert_eq!(ty_of(p_msnan), i32t, "max-payload sNaN 0x7fbf_ffff must stay i32");
        assert_eq!(ty_of(p_ok), f32t, "0xffc0_0001 / 0xff80_0000 must retype to f32");
        assert_eq!(ty_of(p_nd), f32t, "0x8000_0001 / 0xffc0_0001 must retype to f32");

        let float_bits_in_phi = |phi: V| -> Vec<u32> {
            let V::Inst(id) = phi else { unreachable!() };
            let Op::Phi(inc) = &k.m.insts[id as usize].op else {
                panic!()
            };
            inc.iter()
                .filter_map(|&(v, _)| match v {
                    V::Const(c) => match k.m.consts[c as usize].1 {
                        Const::Float(b) => Some(b),
                        _ => None,
                    },
                    _ => None,
                })
                .collect()
        };
        assert_eq!(float_bits_in_phi(p_ok), vec![0xffc0_0001, 0xff80_0000]);
        assert_eq!(float_bits_in_phi(p_nd), vec![0x8000_0001, 0xffc0_0001]);
        k.m.write();
    }

    #[test]
    fn retype_float_phis_swapped_header_phis() {
        let mut results: Vec<[bool; 2]> = Vec::new();
        for p_first in [true, false] {
            let mut k = kit();
            let (i32t, f32t) = (k.m.int(32), k.m.float());
            let (k0, k1) = (k.m.i32(0), k.m.i32(1));
            let ra = k.m.call(k.b, k.reads, vec![k0, k0]);
            let rb = k.m.call(k.b, k.reads, vec![k0, k1]);
            let fa = k.m.cast(k.b, Cast::SiToFp, ra, f32t);
            let fb = k.m.cast(k.b, Cast::SiToFp, rb, f32t);
            let ba = k.m.cast(k.b, Cast::Bitcast, fa, i32t);
            let bb = k.m.cast(k.b, Cast::Bitcast, fb, i32t);
            let l = k.m.new_block();
            let exit = k.m.new_block();
            k.m.terminate(k.b, Term::Br(l));

            let (p, q) = if p_first {
                (k.m.phi(l, i32t), k.m.phi(l, i32t))
            } else {
                let q = k.m.phi(l, i32t);
                let p = k.m.phi(l, i32t);
                (p, q)
            };
            k.m.set_phi(p, vec![(ba, k.b), (q, l)]);
            k.m.set_phi(q, vec![(bb, k.b), (p, l)]);
            let pf = k.m.cast(l, Cast::Bitcast, p, f32t);
            let qf = k.m.cast(l, Cast::Bitcast, q, f32t);
            let cnt = k.m.call(l, k.reads, vec![k1, k0]);
            let cont = k.m.cmp(l, pred::NE, cnt, k0);
            k.m.terminate(l, Term::CondBr(cont, l, exit));
            let sum = k.m.bin(exit, Bin::Add, pf, qf);
            let sum_i = k.m.cast(exit, Cast::Bitcast, sum, i32t);
            k.m.call(exit, k.writes, vec![k0, sum_i]);
            k.m.terminate(exit, Term::Ret);

            assert!(k.m.retype_float_phis());
            for phi in [p, q] {
                let V::Inst(id) = phi else { unreachable!() };
                assert_eq!(k.m.insts[id as usize].ty, f32t);
                let Op::Phi(inc) = &k.m.insts[id as usize].op else {
                    panic!()
                };
                for &(v, _) in inc {
                    assert_eq!(k.m.type_of(v), f32t);
                }
            }
            k.m.write();
            results.push([k.m.type_of(p) == f32t, k.m.type_of(q) == f32t]);
        }
        assert_eq!(results[0], [true, true]);
        assert_eq!(results[0], results[1]);
    }

    #[test]
    fn retype_float_phis_duplicate_pred_entries_stay_identical() {
        let mut k = kit();
        let (i32t, f32t) = (k.m.int(32), k.m.float());
        let (k0, k_const, k_undef) = (k.m.i32(0), k.m.i32(0x3f80_0000), k.m.undef(i32t));
        let r = k.m.call(k.b, k.reads, vec![k0, k0]);
        let cond = k.m.cmp(k.b, pred::NE, r, k0);
        let h = k.m.new_block();
        k.m.terminate(k.b, Term::CondBr(cond, h, h));

        let p_const = k.m.phi(h, i32t);
        let p_undef = k.m.phi(h, i32t);
        k.m.set_phi(p_const, vec![(k_const, k.b), (k_const, k.b)]);
        k.m.set_phi(p_undef, vec![(k_undef, k.b), (k_undef, k.b)]);
        let f1 = k.m.cast(h, Cast::Bitcast, p_const, f32t);
        let f2 = k.m.cast(h, Cast::Bitcast, p_undef, f32t);
        let sum = k.m.bin(h, Bin::Add, f1, f2);
        let sum_i = k.m.cast(h, Cast::Bitcast, sum, i32t);
        k.m.call(h, k.writes, vec![k0, sum_i]);
        k.m.terminate(h, Term::Ret);

        assert!(k.m.retype_float_phis());
        for phi in [p_const, p_undef] {
            let V::Inst(id) = phi else { unreachable!() };
            assert_eq!(k.m.insts[id as usize].ty, f32t);
            let Op::Phi(inc) = &k.m.insts[id as usize].op else {
                panic!()
            };
            assert_eq!(inc.len(), 2);
            assert_eq!(inc[0], inc[1], "duplicate pred entries must stay identical V");
        }
        k.m.write();
    }

    #[test]
    fn retype_float_phis_idempotent_and_no_f32_type() {
        // 1. i32-only module (no float type registered) returns false cleanly.
        let mut k = kit();
        let i32t = k.m.int(32);
        let k0 = k.m.i32(0);
        let r = k.m.call(k.b, k.reads, vec![k0, k0]);
        let h = k.m.new_block();
        k.m.terminate(k.b, Term::Br(h));
        let p = k.m.phi(h, i32t);
        k.m.set_phi(p, vec![(r, k.b)]);
        k.m.call(h, k.writes, vec![k0, p]);
        k.m.terminate(h, Term::Ret);
        assert!(!k.m.retype_float_phis());
        k.m.write();

        // 2. Second call after retype returns false.
        let mut k2 = kit();
        let (i32t, f32t) = (k2.m.int(32), k2.m.float());
        let (k0, kf) = (k2.m.i32(0), k2.m.f32(1.0f32.to_bits()));
        let r = k2.m.call(k2.b, k2.reads, vec![k0, k0]);
        let rf = k2.m.cast(k2.b, Cast::SiToFp, r, f32t);
        let rbi = k2.m.cast(k2.b, Cast::Bitcast, rf, i32t);
        let br_f = k2.m.cmp(k2.b, pred::NE, r, k0);
        let (b1, b2, j) = (k2.m.new_block(), k2.m.new_block(), k2.m.new_block());
        k2.m.terminate(k2.b, Term::CondBr(br_f, b1, b2));
        k2.m.terminate(b1, Term::Br(j));
        k2.m.terminate(b2, Term::Br(j));
        let phi = k2.m.phi(j, i32t);
        let one_bits = k2.m.i32(0x3f80_0000);
        k2.m.set_phi(phi, vec![(rbi, b1), (one_bits, b2)]);
        let used = k2.m.cast(j, Cast::Bitcast, phi, f32t);
        let sum = k2.m.bin(j, Bin::Add, used, kf);
        let sum_i = k2.m.cast(j, Cast::Bitcast, sum, i32t);
        k2.m.call(j, k2.writes, vec![k0, sum_i]);
        k2.m.terminate(j, Term::Ret);
        assert!(k2.m.retype_float_phis());
        assert!(!k2.m.retype_float_phis(), "second retype call must return false");
        k2.m.write();
    }

    #[test]
    fn bitcast_select_fold() {
        // 1. Fold `bitcast(select(c, bc(fa), undef_i)) -> select(c, fa, undef_f)`.
        let mut k = kit();
        let (i32t, f32t) = (k.m.int(32), k.m.float());
        let k0 = k.m.i32(0);
        let r = k.m.call(k.b, k.reads, vec![k0, k0]);
        let cond = k.m.cmp(k.b, pred::NE, r, k0);
        let fa = k.m.cast(k.b, Cast::SiToFp, r, f32t);
        let bc_fa = k.m.cast(k.b, Cast::Bitcast, fa, i32t);
        let undef_i = k.m.undef(i32t);
        let sel = k.m.select(k.b, cond, bc_fa, undef_i);
        let bc_sel = k.m.cast(k.b, Cast::Bitcast, sel, f32t);
        let out_i = k.m.cast(k.b, Cast::FpToSi, bc_sel, i32t);
        k.m.call(k.b, k.writes, vec![k0, out_i]);
        k.m.terminate(k.b, Term::Ret);

        let V::Inst(sel_id) = bc_sel else { unreachable!() };
        k.m.optimise(FOLD | DEAD);
        assert!(matches!(
            k.m.insts[sel_id as usize].op,
            Op::Select(c, a, b) if c == cond && a == fa && matches!(b, V::Const(ci) if k.m.consts[ci as usize] == (f32t, Const::Undef))
        ));
        k.m.write();

        // 2. sNaN on second arm must refuse the fold WITHOUT leaking constants into `m.consts` from the first arm.
        let mut k2 = kit();
        let (i32t, f32t) = (k2.m.int(32), k2.m.float());
        let (k0, k_one_bits, k_snan) = (k2.m.i32(0), k2.m.i32(0x3f80_0000), k2.m.i32(0x7f80_0001));
        let r = k2.m.call(k2.b, k2.reads, vec![k0, k0]);
        let cond = k2.m.cmp(k2.b, pred::NE, r, k0);
        let sel = k2.m.select(k2.b, cond, k_one_bits, k_snan);
        let bc_sel = k2.m.cast(k2.b, Cast::Bitcast, sel, f32t);
        let out_i = k2.m.cast(k2.b, Cast::FpToSi, bc_sel, i32t);
        k2.m.call(k2.b, k2.writes, vec![k0, out_i]);
        k2.m.terminate(k2.b, Term::Ret);

        let consts_before = k2.m.consts.len();
        let mut changed = false;
        let V::Inst(bc_id) = bc_sel else { unreachable!() };
        assert_eq!(k2.m.simplify(bc_id, None, &mut changed), None);
        assert!(!changed, "sNaN second arm must not fold");
        assert_eq!(
            k2.m.consts.len(),
            consts_before,
            "failed select-bitcast fold must not leak first-arm f32 constant"
        );
    }

    /// Two equal indices, one for a handle marked non-uniform and one for a handle that is
    /// not (when `second_non_uniform` is false): the index arguments of the two handles after
    /// [`REUSE`].
    fn handle_indices(second_non_uniform: bool) -> (V, V) {
        let mut m = Module::default();
        let (i32t, void) = (m.int(32), m.void());
        let main_ty = m.func_ty(void, vec![]);
        m.ptr(main_ty);
        m.function("main", main_ty, None, true);
        let tid_ty = m.func_ty(i32t, vec![i32t, i32t]);
        m.ptr(tid_ty);
        let tid = m.function("dx.op.threadIdInGroup.i32", tid_ty, Some(Attr::ReadNone), false);
        let bool_t = m.int(1);
        let heap_ty = m.func_ty(i32t, vec![i32t, i32t, bool_t, bool_t]);
        m.ptr(heap_ty);
        let heap = m.function("dx.op.createHandleFromHeap", heap_ty, Some(Attr::ReadNone), false);
        let sink_ty = m.func_ty(void, vec![i32t, i32t, i32t]);
        m.ptr(sink_ty);
        let sink = m.function("dx.op.sink", sink_ty, Some(Attr::NoUnwind), false);
        let b = m.new_block();
        let (k95, k0, k1, k218) = (m.i32(95), m.i32(0), m.i32(1), m.i32(218));
        let (no, yes) = (m.bool(false), m.bool(true));
        let lane = m.call(b, tid, vec![k95, k0]);
        let a = m.bin(b, Bin::Add, lane, k1);
        let first = m.call(b, heap, vec![k218, a, no, yes]);
        let again = m.bin(b, Bin::Add, lane, k1);
        let flag = m.bool(second_non_uniform);
        let second = m.call(b, heap, vec![k218, again, no, flag]);
        m.call(b, sink, vec![k0, first, second]);
        m.terminate(b, Term::Ret);
        m.optimise(REUSE);
        let index = |m: &Module, h: V| {
            let V::Inst(i) = h else { panic!() };
            let Op::Call(_, args) = &m.insts[i as usize].op else { panic!() };
            args[1]
        };
        (index(&m, first), index(&m, second))
    }

    /// The index of each of three heap handles made from one value computed three times, the
    /// handles' non-uniform marks `flags`, after [`REUSE`].
    fn three_handle_indices(flags: [bool; 3]) -> [V; 3] {
        let mut m = Module::default();
        let (i32t, void) = (m.int(32), m.void());
        let main_ty = m.func_ty(void, vec![]);
        m.ptr(main_ty);
        m.function("main", main_ty, None, true);
        let tid_ty = m.func_ty(i32t, vec![i32t, i32t]);
        m.ptr(tid_ty);
        let tid = m.function("dx.op.threadIdInGroup.i32", tid_ty, Some(Attr::ReadNone), false);
        let bool_t = m.int(1);
        let heap_ty = m.func_ty(i32t, vec![i32t, i32t, bool_t, bool_t]);
        m.ptr(heap_ty);
        let heap = m.function("dx.op.createHandleFromHeap", heap_ty, Some(Attr::ReadNone), false);
        let sink_ty = m.func_ty(void, vec![i32t, i32t, i32t, i32t]);
        m.ptr(sink_ty);
        let sink = m.function("dx.op.sink", sink_ty, Some(Attr::NoUnwind), false);
        let b = m.new_block();
        let (k95, k0, k1, k218) = (m.i32(95), m.i32(0), m.i32(1), m.i32(218));
        let no = m.bool(false);
        let lane = m.call(b, tid, vec![k95, k0]);
        let mut handles = Vec::new();
        for flag in flags {
            let index = m.bin(b, Bin::Add, lane, k1);
            let flag = m.bool(flag);
            handles.push(m.call(b, heap, vec![k218, index, no, flag]));
        }
        m.call(b, sink, vec![k0, handles[0], handles[1], handles[2]]);
        m.terminate(b, Term::Ret);
        m.optimise(REUSE);
        let index = |m: &Module, h: V| {
            let V::Inst(i) = h else { panic!() };
            let Op::Call(_, args) = &m.insts[i as usize].op else { panic!() };
            args[1]
        };
        [index(&m, handles[0]), index(&m, handles[1]), index(&m, handles[2])]
    }

    #[test]
    fn indices_of_one_kind_still_merge_after_one_of_the_other_kind() {
        // Uniform, then two non-uniform: the two non-uniform indices are one value, apart from
        // the uniform one (not one value each).
        let [u, n1, n2] = three_handle_indices([false, true, true]);
        assert_ne!(u, n1);
        assert_eq!(n1, n2);
        // The other way round.
        let [n, u1, u2] = three_handle_indices([true, false, false]);
        assert_ne!(n, u1);
        assert_eq!(u1, u2);
        // All of one kind: one value.
        let [a, b, c] = three_handle_indices([true, true, true]);
        assert!(a == b && b == c);
    }

    #[test]
    fn the_index_of_a_non_uniform_heap_handle_is_kept_apart_from_an_equal_uniform_one() {
        // A size query's handle and the loads' handle of one buffer (amdxc64 crash).
        let (a, b) = handle_indices(false);
        assert_ne!(a, b);
        // Of one kind: merged as before.
        let (a, b) = handle_indices(true);
        assert_eq!(a, b);
    }

    fn negated_branch(true_first: bool) -> (Kit, V, V, usize, usize) {
        let mut k = kit();
        let (k0, k1) = (k.m.i32(0), k.m.i32(1));
        let x = k.m.call(k.b, k.reads, vec![k0, k0]);
        let y = k.m.call(k.b, k.reads, vec![k1, k1]);
        let c = k.m.cmp(k.b, pred::IULT, x, y);
        let yes = k.m.bool(true);
        let not = if true_first {
            k.m.bin(k.b, Bin::Xor, yes, c)
        } else {
            k.m.bin(k.b, Bin::Xor, c, yes)
        };
        let [t, f] = std::array::from_fn(|_| k.m.new_block());
        k.m.terminate(k.b, Term::CondBr(not, t, f));
        k.m.call(t, k.writes, vec![x, k0]);
        k.m.terminate(t, Term::Ret);
        k.m.call(f, k.writes, vec![y, k1]);
        k.m.terminate(f, Term::Ret);
        (k, c, not, t, f)
    }

    fn cond_br(m: &Module, b: usize) -> Option<(V, usize, usize)> {
        match m.blocks[b].term {
            Some(Term::CondBr(c, t, f)) => Some((c, t, f)),
            _ => None,
        }
    }

    fn optimise_on(m: &mut Module, amd: bool, plain: bool) {
        let was_amd = crate::emit::lower::TEST_HOST_AMD.replace(Some(amd));
        let was_plain = crate::emit::lower::TEST_AMD_PLAIN_BRANCHES.replace(Some(plain));
        m.optimise(ALL);
        crate::emit::lower::TEST_HOST_AMD.set(was_amd);
        crate::emit::lower::TEST_AMD_PLAIN_BRANCHES.set(was_plain);
    }

    #[test]
    fn a_branch_on_a_negation_goes_on_the_condition_with_its_targets_exchanged() {
        for true_first in [false, true] {
            let (mut k, c, _, t, f) = negated_branch(true_first);
            assert!(k.m.branch_on_plain_conditions());
            assert_eq!(cond_br(&k.m, k.b), Some((c, f, t)));
            assert!(!k.m.branch_on_plain_conditions(), "nothing left to change");
            k.m.write();
        }
    }

    #[test]
    fn a_double_negation_keeps_the_targets_and_the_phis() {
        let mut k = kit();
        let (k0, k1) = (k.m.i32(0), k.m.i32(1));
        let x = k.m.call(k.b, k.reads, vec![k0, k0]);
        let y = k.m.call(k.b, k.reads, vec![k1, k1]);
        let c = k.m.cmp(k.b, pred::IULT, x, y);
        let yes = k.m.bool(true);
        let once = k.m.bin(k.b, Bin::Xor, c, yes);
        let twice = k.m.bin(k.b, Bin::Xor, yes, once);
        let [t, f, join] = std::array::from_fn(|_| k.m.new_block());
        k.m.terminate(k.b, Term::CondBr(twice, t, f));
        k.m.terminate(t, Term::Br(join));
        k.m.terminate(f, Term::Br(join));
        let i32t = k.m.int(32);
        let p = k.m.phi(join, i32t);
        k.m.set_phi(p, vec![(x, t), (y, f)]);
        k.m.call(join, k.writes, vec![p, k0]);
        k.m.terminate(join, Term::Ret);
        assert!(k.m.branch_on_plain_conditions());
        assert_eq!(cond_br(&k.m, k.b), Some((c, t, f)));
        let V::Inst(p) = p else { unreachable!() };
        assert!(matches!(&k.m.insts[p as usize].op, Op::Phi(inc) if inc.as_slice() == [(x, t), (y, f)]));
        k.m.write();
    }

    #[test]
    fn final_plain_branch_rewrite_drops_the_last_dead_xor() {
        let (mut k, c, mut condition, t, f) = negated_branch(false);
        let yes = k.m.bool(true);
        // Each of the four main rounds peels at most 64 negations. Leave
        // exactly one for the final pass, after the last in-loop DCE.
        for _ in 0..(4 * 64) {
            condition = k.m.bin(k.b, Bin::Xor, condition, yes);
        }
        k.m.blocks[k.b].term = Some(Term::CondBr(condition, t, f));
        optimise_on(&mut k.m, true, true);
        assert_eq!(cond_br(&k.m, k.b), Some((c, f, t)));
        assert!(!k.m.blocks[k.b].body.iter().any(|&i| {
            matches!(k.m.insts[i as usize].op, Op::Bin(Bin::Xor, _, _))
        }));
    }

    #[test]
    fn optimise_branches_on_plain_conditions_only_on_amd_with_the_switch_on() {
        for (amd, plain) in [(true, true), (true, false), (false, true), (false, false)] {
            let (mut k, c, not, t, f) = negated_branch(false);
            optimise_on(&mut k.m, amd, plain);
            let want = if amd && plain { (c, f, t) } else { (not, t, f) };
            assert_eq!(cond_br(&k.m, k.b), Some(want), "amd {amd}, switch {plain}");
            k.m.write();
        }
    }

    #[test]
    fn fast_fp_safe_vs_full_folding_and_strict_output_guards() {
        // Safe AMD mode (strict_amd = true): folds nsz/pow2/FMad-1/0 identities,
        // keeps `x - x`, `x * 0.0`, and `FMad(x, 0.0, c)` so NaN/Inf is never
        // swallowed, and protects `strict_outputs` from non-pow2 div rewrite.
        let mut m = Module::default();
        m.set_fast_fp(true, true);
        m.set_strict_outputs(vec![0]);
        let b = m.new_block();
        let f32t = m.float();
        let i32t = m.int(32);
        let i8t = m.int(8);
        let voidt = m.void();
        let load_ty = m.func_ty(f32t, vec![i32t]);
        let load_fn = m.function("dx.op.loadInput.f32", load_ty, Some(Attr::ReadNone), false);
        let op4 = m.i32(4);
        let x = m.call(b, load_fn, vec![op4]);
        let zero = m.f32(0.0f32.to_bits());
        let one = m.f32(1.0f32.to_bits());
        let two = m.f32(2.0f32.to_bits());
        let three = m.f32(3.0f32.to_bits());
        let four = m.f32(4.0f32.to_bits());

        let add0 = m.bin(b, Bin::Add, x, zero);
        let mul1 = m.bin(b, Bin::Mul, add0, one);
        let div4 = m.bin(b, Bin::SDiv, mul1, four);
        let div3_loose = m.bin(b, Bin::SDiv, x, three);
        let div3_strict = m.bin(b, Bin::SDiv, x, three);
        let sub_self = m.bin(b, Bin::Sub, x, x);
        let mul0 = m.bin(b, Bin::Mul, x, zero);
        let kfold = m.bin(b, Bin::Mul, two, four);

        let fmad_ty = m.func_ty(f32t, vec![i32t, f32t, f32t, f32t]);
        let fmad_fn = m.function("dx.op.tertiary.f32", fmad_ty, Some(Attr::ReadNone), false);
        let op46 = m.i32(46);
        let fmad_one = m.call(b, fmad_fn, vec![op46, div4, one, kfold]);

        // Store div3_strict into strict output 0 (SV_Position) and s3 into non-strict output 1 (SV_Target0).
        let so_ty = m.func_ty(voidt, vec![i32t, i32t, i32t, i8t, f32t]);
        let so_fn = m.function("dx.op.storeOutput.f32", so_ty, Some(Attr::NoUnwind), false);
        let op5 = m.i32(5);
        let sig0 = m.i32(0);
        let sig1 = m.i32(1);
        let col0 = m.i8(0);
        m.call(b, so_fn, vec![op5, sig0, sig0, col0, div3_strict]);

        let s1 = m.bin(b, Bin::Add, fmad_one, div3_loose);
        let s2 = m.bin(b, Bin::Add, sub_self, mul0);
        let s3 = m.bin(b, Bin::Add, s1, s2);
        m.call(b, so_fn, vec![op5, sig1, sig0, col0, s3]);
        m.terminate(b, Term::Ret);

        // Even with DEAD = 0, folding away the last FMad drops its unused decl.
        m.optimise(FOLD | REUSE);

        fn inst_op(m: &Module, v: V) -> &Op {
            let V::Inst(idx) = v else { unreachable!() };
            &m.insts[idx as usize].op
        }
        assert!(matches!(
            inst_op(&m, div4),
            Op::Bin(Bin::Mul, a, c) if *a == x && m.f32_value(*c) == Some(0.25)
        ));
        assert!(matches!(
            inst_op(&m, div3_loose),
            Op::Bin(Bin::Mul, a, c) if *a == x && m.f32_value(*c) == Some(1.0f32 / 3.0f32)
        ));
        assert!(
            matches!(inst_op(&m, div3_strict), Op::Bin(Bin::SDiv, ..)),
            "strict output cone must keep non-pow2 fdiv exact"
        );
        assert!(
            matches!(inst_op(&m, sub_self), Op::Bin(Bin::Sub, ..)),
            "safe 0x19 mode must not fold x - x -> 0.0"
        );
        assert!(
            matches!(inst_op(&m, mul0), Op::Bin(Bin::Mul, ..)),
            "safe 0x19 mode must not fold x * 0.0 -> 0.0"
        );
        assert!(matches!(
            inst_op(&m, fmad_one),
            Op::Bin(Bin::Add, a, c) if *a == div4 && m.f32_value(*c) == Some(8.0)
        ));
        assert!(m.funcs.iter().all(|f| f.name != "dx.op.tertiary.f32"));

        // Strict-FP analysis marks div3_strict and rejects non-finite producers.
        let strict = m.strict_fp_insts();
        let V::Inst(strict_idx) = div3_strict else { unreachable!() };
        assert!(strict[strict_idx as usize]);
        let V::Inst(s3_idx) = s3 else { unreachable!() };
        assert!(!strict[s3_idx as usize]);
    }

    #[test]
    fn const_bitcast_rejects_f16_snan_and_keeps_qnan_inf_and_finite() {
        let mut m = Module::default();
        let void = m.void();
        let i16t = m.int(16);
        let f16t = m.half();
        let main_ty = m.func_ty(void, vec![]);
        m.function("main", main_ty, None, true);
        let sink_ty = m.func_ty(void, vec![f16t, f16t, f16t, f16t, f16t, f16t]);
        let sink = m.function("test.sink", sink_ty, None, false);

        for snan in [0x7c01u16, 0xfdff] {
            let v = m.i16(snan);
            assert!(!m.can_const_bitcast(v, i16t, f16t), "sNaN {snan:#06x} must be rejected");
            assert_eq!(m.const_bitcast(v, i16t, f16t), None, "sNaN {snan:#06x} must not fold");
        }
        for valid in [0x7e00u16, 0x7c00, 0xfc00, 0x3c00] {
            let v = m.i16(valid);
            assert!(m.can_const_bitcast(v, i16t, f16t), "valid {valid:#06x} must fold");
            assert_eq!(m.const_bitcast(v, i16t, f16t), Some(m.f16(valid)));
        }

        let b = m.new_block();
        let (i_snan_pos, i_snan_neg, i_qnan, i_pinf, i_ninf, i_one) = (
            m.i16(0x7c01),
            m.i16(0xfdff),
            m.i16(0x7e00),
            m.i16(0x7c00),
            m.i16(0xfc00),
            m.i16(0x3c00),
        );
        let c_snan_pos = m.cast(b, Cast::Bitcast, i_snan_pos, f16t);
        let c_snan_neg = m.cast(b, Cast::Bitcast, i_snan_neg, f16t);
        let c_qnan = m.cast(b, Cast::Bitcast, i_qnan, f16t);
        let c_pinf = m.cast(b, Cast::Bitcast, i_pinf, f16t);
        let c_ninf = m.cast(b, Cast::Bitcast, i_ninf, f16t);
        let c_one = m.cast(b, Cast::Bitcast, i_one, f16t);
        m.call(b, sink, vec![c_snan_pos, c_snan_neg, c_qnan, c_pinf, c_ninf, c_one]);
        m.terminate(b, Term::Ret);

        m.optimise(FOLD);
        let sink_call = m.blocks[b]
            .body
            .iter()
            .copied()
            .find(|&i| matches!(&m.insts[i as usize].op, Op::Call(_, args) if args.len() == 6))
            .expect("sink call");
        let Op::Call(_, args) = &m.insts[sink_call as usize].op else {
            unreachable!();
        };
        let args = args.clone();
        assert_eq!(args[0], c_snan_pos);
        assert_eq!(args[1], c_snan_neg);
        assert_eq!(args[2], m.f16(0x7e00));
        assert_eq!(args[3], m.f16(0x7c00));
        assert_eq!(args[4], m.f16(0xfc00));
        assert_eq!(args[5], m.f16(0x3c00));
    }

    /// Once a lane mask is known to be all lanes, the packing of a `half` between its
    /// operation and its reader is gone, and what holds no `half` is read as before.
    #[test]
    fn halves_are_unpacked_once_a_lane_mask_is_known() {
        let mut m = Module::default();
        let (void, i1, i16t, i32t) = (m.void(), m.int(1), m.int(16), m.int(32));
        let (f16t, f32t) = (m.half(), m.float());
        let main_ty = m.func_ty(void, vec![]);
        m.function("main", main_ty, None, true);
        let source = |m: &mut Module, name, ty| {
            let t = m.func_ty(ty, vec![]);
            m.function(name, t, None, false)
        };
        let (half, dword, mask) =
            (source(&mut m, "test.half", f16t), source(&mut m, "test.dword", i32t), source(&mut m, "test.mask", i1));
        let widen_ty = m.func_ty(f32t, vec![i32t, i32t]);
        let widen = m.function("dx.op.legacyF16ToF32", widen_ty, Some(Attr::ReadNone), false);
        let sink_ty = m.func_ty(void, vec![f16t, f32t, f16t, i16t, i16t]);
        let sink = m.function("test.sink", sink_ty, None, false);

        let b = m.new_block();
        let (h, g) = (m.call(b, half, vec![]), m.call(b, half, vec![]));
        let (old, lane) = (m.call(b, dword, vec![]), m.call(b, mask, vec![]));
        let dwords = [h, g].map(|h| {
            let bits = m.cast(b, Cast::Bitcast, h, i16t);
            m.cast(b, Cast::ZExt, bits, i32t)
        });
        let all = m.int_const(i1, 1);
        let (k16, high) = (m.i32(16), m.i32(0xFFFF_0000));
        // `h` in the low half of the register and `g` in the high one, under a known mask.
        let kept = m.bin(b, Bin::And, old, high);
        let low = m.bin(b, Bin::Or, kept, dwords[0]);
        let low = m.select(b, all, low, old);
        let shifted = m.bin(b, Bin::Shl, dwords[1], k16);
        let both = m.bin(b, Bin::Or, shifted, dwords[0]);
        let both = m.select(b, all, both, old);
        let upper = m.bin(b, Bin::LShr, both, k16);
        // Under a mask that stays unknown, with no `half` on its other side.
        let masked = m.select(b, lane, dwords[0], old);
        let read = |m: &mut Module, x| {
            let bits = m.cast(b, Cast::Trunc, x, i16t);
            (bits, m.cast(b, Cast::Bitcast, bits, f16t))
        };
        let (from_low, from_upper) = (read(&mut m, low).1, read(&mut m, upper).1);
        let (from_masked, from_old) = (read(&mut m, masked).0, read(&mut m, old).0);
        let op = m.i32(131);
        let wide = m.call(b, widen, vec![op, low]);
        m.call(b, sink, vec![from_low, wide, from_upper, from_masked, from_old]);
        m.terminate(b, Term::Ret);

        m.optimise(FOLD | DEAD);
        let args = m.blocks[b]
            .body
            .iter()
            .find_map(|&i| match &m.insts[i as usize].op {
                Op::Call(_, args) if args.len() == 5 => Some(args.clone()),
                _ => None,
            })
            .expect("the sink");
        let cast = |v| match v {
            V::Inst(i) => match m.insts[i as usize].op {
                Op::Cast(op, x) => Some((op, x)),
                _ => None,
            },
            _ => None,
        };
        assert_eq!((args[0], args[2]), (h, g));
        assert_eq!(cast(args[1]), Some((Cast::FpExt, h)));
        assert_eq!(cast(args[3]), Some((Cast::Trunc, masked)));
        assert_eq!(cast(args[4]), Some((Cast::Trunc, old)));
        m.write();
    }

    #[test]
    fn native_16bit_usage_and_datalayout() {
        let mut m = Module::default();
        let b = m.new_block();
        let f32t = m.float();
        let i16t = m.int(16);
        let half = m.half();
        let p = m.global("x", f32t, 3);
        let x = m.load(b, p);
        let h = m.cast(b, Cast::FpTrunc, x, half);
        let bits = m.cast(b, Cast::Bitcast, h, i16t);
        let back = m.cast(b, Cast::Bitcast, bits, half);
        let ext = m.cast(b, Cast::FpExt, back, f32t);
        m.store(b, p, ext);
        m.terminate(b, Term::Ret);

        assert!(m.has_16bit_types());
        assert!(m.usage().native_16bit);
        assert!(
            m.layout().windows(b"f16:16".len()).any(|w| w == b"f16:16"),
            "native 16-bit module must select f16:16 datalayout"
        );
        m.set_native_16bit(false);
        assert!(
            m.layout().windows(b"f16:32".len()).any(|w| w == b"f16:32"),
            "clearing native_16bit must fall back to f16:32 datalayout"
        );
        let _ = m.write();
    }
}

#[cfg(test)]
mod legacy_mul_fold_tests {
    use super::*;
    use crate::emit::shader::Shader;

    fn emit_legacy_mul(s: &mut Shader, b: usize, a: V, b_val: V) -> V {
        let zero = s.m.f32(0);
        let m = s.m.bin(b, Bin::Mul, a, b_val);
        let az = s.m.cmp(b, pred::OEQ, a, zero);
        let bz = s.m.cmp(b, pred::OEQ, b_val, zero);
        let z = s.m.bin(b, Bin::Or, az, bz);
        s.m.select(b, z, zero, m)
    }

    fn emit_legacy_mul_fmin(s: &mut Shader, b: usize, a: V, b_val: V) -> V {
        let f32t = s.t.f32;
        let zero = s.m.f32(0);
        let m = s.m.bin(b, Bin::Mul, a, b_val);
        let fa = s.op(b, "unary.f32", Attr::ReadNone, f32t, 6, &[a]);
        let fb = s.op(b, "unary.f32", Attr::ReadNone, f32t, 6, &[b_val]);
        let mn = s.op(b, "binary.f32", Attr::ReadNone, f32t, 36, &[fa, fb]);
        let z = s.m.cmp(b, pred::OEQ, mn, zero);
        s.m.select(b, z, zero, m)
    }

    fn count_selects(m: &Module) -> usize {
        m.blocks
            .iter()
            .flat_map(|b| &b.body)
            .filter(|&&i| matches!(m.insts[i as usize].op, Op::Select(..)))
            .count()
    }

    fn sink_f32(s: &mut Shader, b: usize, val: V) {
        let i32t = s.t.i32;
        let zero = s.m.i32(0);
        let h = s.root_uav_handle(1);
        let bits = s.m.cast(b, Cast::Bitcast, val, i32t);
        let undef = s.m.undef(i32t);
        let mask = s.m.i8(1);
        let four = s.m.i32(4);
        s.op(
            b,
            "rawBufferStore.i32",
            Attr::NoUnwind,
            s.t.void,
            140,
            &[h, zero, undef, bits, undef, undef, undef, mask, four],
        );
    }

    fn load_two_u32s(s: &mut Shader, b: usize) -> (V, V) {
        let i32t = s.t.i32;
        let zero = s.m.i32(0);
        let four = s.m.i32(4);
        let h = s.root_srv_handle(0);
        let undef = s.m.undef(i32t);
        let mask = s.m.i8(3);
        let res_i32 = s.m.named_struct("dx.types.ResRet.i32", vec![i32t; 5]);
        let r = s.op(
            b,
            "rawBufferLoad.i32",
            Attr::ReadOnly,
            res_i32,
            139,
            &[h, zero, undef, mask, four],
        );
        (s.m.extract(b, r, 0), s.m.extract(b, r, 1))
    }

    #[test]
    fn bit_exact_oracle_under_ftz0_and_ftz1() {
        let flush = |bits: u32, ftz: bool| -> u32 {
            if ftz && (bits & 0x7f80_0000) == 0 && (bits & 0x007f_ffff) != 0 {
                bits & 0x8000_0000
            } else {
                bits
            }
        };
        let eval_mul = |a_bits: u32, b_bits: u32, ftz: bool| -> u32 {
            let a = f32::from_bits(flush(a_bits, ftz));
            let b = f32::from_bits(flush(b_bits, ftz));
            flush((a * b).to_bits(), ftz)
        };
        let eval_mleg = |a_bits: u32, b_bits: u32, single: bool, ftz: bool| -> u32 {
            let a = f32::from_bits(flush(a_bits, ftz));
            let b = f32::from_bits(flush(b_bits, ftz));
            let zero = if single { a == 0.0 } else { a == 0.0 || b == 0.0 };
            if zero { 0u32 } else { eval_mul(a_bits, b_bits, ftz) }
        };
        let sample_bits: &[u32] = &[
            0x0000_0000, // +0.0
            0x8000_0000, // -0.0
            0x0000_0001, // +min subnormal
            0x8000_0001, // -min subnormal
            0x007f_ffff, // +max subnormal
            0x807f_ffff, // -max subnormal
            0x0080_0000, // +MIN_POSITIVE
            0x8080_0000, // -MIN_POSITIVE
            0x3f00_0000, // +0.5
            0xbf00_0000, // -0.5
            0x3f80_0000, // +1.0
            0xbf80_0000, // -1.0
            0x4000_0000, // +2.0
            0x7f7f_ffff, // +MAX
            0xff7f_ffff, // -MAX
            0x7f80_0000, // +Inf
            0xff80_0000, // -Inf
            0x7fc0_0000, // qNaN
            0x7f80_0001, // sNaN
        ];
        let is_nonneg_finite = |bits: u32| (bits >> 31) == 0 && (bits & 0x7f80_0000) < 0x7f80_0000;
        let is_pos_normal = |bits: u32| (0x0080_0000..0x7f80_0000).contains(&bits);
        let is_nonneg_or_nan = |bits: u32| {
            let f = f32::from_bits(bits);
            f.is_nan() || (bits >> 31) == 0
        };

        for ftz in [false, true] {
            for &a in sample_bits {
                // Rule 0: squaring (`a == b`), both single and two-factor guard.
                for single in [false, true] {
                    assert_eq!(
                        eval_mleg(a, a, single, ftz),
                        eval_mul(a, a, ftz),
                        "square a={a:#010x} single={single} ftz={ftz}"
                    );
                }
                for &b in sample_bits {
                    // Rule 1: both finite and nonneg_zero.
                    if is_nonneg_finite(a) && is_nonneg_finite(b) {
                        assert_eq!(
                            eval_mleg(a, b, false, ftz),
                            eval_mul(a, b, ftz),
                            "both_nonneg_finite a={a:#010x} b={b:#010x} ftz={ftz}"
                        );
                    }
                    // Rule 2: one strictly positive normal constant, other nonneg_zero (may be +Inf/NaN).
                    if is_pos_normal(a) && is_nonneg_or_nan(b) {
                        assert_eq!(
                            eval_mleg(a, b, false, ftz),
                            eval_mul(a, b, ftz),
                            "pos_const_nonneg a={a:#010x} b={b:#010x} ftz={ftz}"
                        );
                    }
                    // Rule 3: single-factor guard on `a` (nonneg_zero, may be +Inf/NaN) and `b` finite nonneg_zero.
                    if is_nonneg_or_nan(a) && is_nonneg_finite(b) {
                        assert_eq!(
                            eval_mleg(a, b, true, ftz),
                            eval_mul(a, b, ftz),
                            "single_guard a={a:#010x} b={b:#010x} ftz={ftz}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn undef_uses_do_not_prove_a_square() {
        let mut s = Shader::new(false);
        let b = s.entry;
        let undef = s.m.undef(s.t.f32);
        let product = s.m.bin(b, Bin::Mul, undef, undef);
        let half = s.m.f32(0.5f32.to_bits());
        assert!(!s.m.legacy_product_is_exact(undef, undef, None));
        assert!(!s.m.legacy_product_is_exact(product, half, Some(product)));

        let (xi, _) = load_two_u32s(&mut s, b);
        let x = s.m.cast(b, Cast::Bitcast, xi, s.t.f32);
        assert!(s.m.legacy_product_is_exact(x, x, None));
    }

    #[test]
    fn undef_select_keeps_the_legacy_square_guard() {
        let mut s = Shader::new(false);
        let b = s.entry;
        let cond = s.m.undef(s.t.i1);
        let pos = s.m.f32(0);
        let neg = s.m.f32(0x8000_0000);
        let x = s.m.select(b, cond, pos, neg);
        let square = s.m.bin(b, Bin::Mul, x, x);
        let half = s.m.f32(0.5f32.to_bits());
        assert!(!s.m.legacy_product_is_exact(square, half, Some(square)));
        let sat = s.op(b, "unary.f32", Attr::ReadNone, s.t.f32, 7, &[x]);
        assert!(!s.m.legacy_product_is_exact(sat, sat, None));
        let out = emit_legacy_mul(&mut s, b, x, x);
        sink_f32(&mut s, b, out);
        s.m.terminate(b, Term::Ret);

        // Independent choices of +0 and -0 multiply to -0, but both compare equal to zero.
        s.m.optimise(FOLD | DEAD);
        assert_eq!(count_selects(&s.m), 2, "both the sign choice and zero guard must survive");
    }

    #[test]
    fn only_defined_raw_load_lanes_prove_a_square() {
        let mut s = Shader::new(false);
        let b = s.entry;
        let h = s.root_srv_handle(0);
        let zero = s.m.i32(0);
        let undef = s.m.undef(s.t.i32);
        for (addr, lane, expected) in [(zero, 0, true), (zero, 1, false), (undef, 0, false)] {
            let mask = s.m.i8(1);
            let align = s.m.i32(4);
            let result = s.m.named_struct("dx.types.ResRet.i32", vec![s.t.i32; 5]);
            let load = s.op(
                b,
                "rawBufferLoad.i32",
                Attr::ReadOnly,
                result,
                139,
                &[h, addr, undef, mask, align],
            );
            let word = s.m.extract(b, load, lane);
            let x = s.m.cast(b, Cast::Bitcast, word, s.t.f32);
            assert_eq!(s.m.legacy_product_is_exact(x, x, None), expected, "{addr:?} lane {lane}");
        }
    }

    #[test]
    fn float_loads_and_arithmetic_require_defined_inputs_to_prove_a_square() {
        let mut s = Shader::new(false);
        let b = s.entry;
        let h = s.root_srv_handle(0);
        let zero = s.m.i32(0);
        let undef = s.m.undef(s.t.i32);
        let mask = s.m.i8(1);
        let align = s.m.i32(4);
        let load = s.op(
            b,
            "rawBufferLoad.f32",
            Attr::ReadOnly,
            s.t.res_ret,
            139,
            &[h, zero, undef, mask, align],
        );
        let denominator = s.m.f32(2f32.to_bits());
        let signed = s.m.cast(b, Cast::SiToFp, zero, s.t.f32);
        for lane in [0, 1] {
            let value = s.m.extract(b, load, lane);
            let diff = s.m.bin(b, Bin::Sub, signed, value);
            let product = s.m.bin(b, Bin::Mul, diff, value);
            let div = s.m.bin(b, Bin::SDiv, product, denominator);
            assert_eq!(s.m.is_legacy_square(div, div), lane == 0);
        }
        let int_div = s.m.bin(b, Bin::SDiv, align, zero);
        assert!(!s.m.is_legacy_square(int_div, int_div));
    }

    #[test]
    fn shared_inputs_consume_one_proof_slot_per_instruction() {
        let mut s = Shader::new(false);
        let b = s.entry;
        let (xi, _) = load_two_u32s(&mut s, b);
        let mut x = s.m.cast(s.entry, Cast::UiToFp, xi, s.t.f32);
        for _ in 0..5 {
            x = s.m.bin(s.entry, Bin::Add, x, x);
        }
        assert!(s.m.float_nonneg_info(x).nonneg_zero);
        let wider = s.m.bin(s.entry, Bin::Add, x, x);
        assert!(s.m.float_nonneg_info(wider).nonneg_zero);
        assert!(s.m.is_legacy_square(wider, wider));
        let mut memo = ProofMemo::new();
        assert!(s.m.float_nonneg_rec(wider, 8, &mut memo).nonneg_zero);
        assert_eq!(memo.len, 7, "one conversion and six additions");
        let mut deep = wider;
        for _ in 0..32 {
            deep = s.m.bin(b, Bin::Add, deep, deep);
        }
        assert!(!s.m.float_nonneg_info(deep).nonneg_zero);
        assert!(!s.m.is_legacy_square(deep, deep));
    }

    #[test]
    fn phi_and_select_require_every_arm_and_cycles_do_not_prove_a_square() {
        let mut s = Shader::new(false);
        let b = s.entry;
        let ty = s.t.f32;
        let one = s.m.f32(1f32.to_bits());
        let minus_zero = s.m.f32((-0f32).to_bits());
        let (x, y) = load_two_u32s(&mut s, b);
        let cond = s.m.cmp(b, pred::EQ, x, y);
        let positive = s.m.cast(b, Cast::UiToFp, x, ty);
        let select = s.m.select(b, cond, one, positive);
        assert!(s.m.float_nonneg_info(select).nonneg_zero);
        assert!(s.m.is_legacy_square(select, select));
        let signed = s.m.select(b, cond, one, minus_zero);
        assert!(!s.m.float_nonneg_info(signed).nonneg_zero);
        let phi = s.m.phi(b, ty);
        s.m.set_phi(phi, vec![(one, 0), (positive, 1)]);
        assert!(s.m.float_nonneg_info(phi).nonneg_zero);
        assert!(s.m.is_legacy_square(phi, phi));
        let undef = s.m.undef(ty);
        let tainted = s.m.phi(b, ty);
        s.m.set_phi(tainted, vec![(one, 0), (undef, 1)]);
        assert!(!s.m.is_legacy_square(tainted, tainted));
        let cycle = s.m.phi(b, ty);
        s.m.set_phi(cycle, vec![(one, 0), (cycle, 1)]);
        assert!(!s.m.float_nonneg_info(cycle).nonneg_zero);
        assert!(!s.m.is_legacy_square(cycle, cycle));
        for n in [8, 9] {
            let many = s.m.phi(b, ty);
            s.m.set_phi(many, (0..n).map(|i| (one, i)).collect());
            assert_eq!(s.m.float_nonneg_info(many).nonneg_zero, n == 8);
            assert_eq!(s.m.is_legacy_square(many, many), n == 8);
        }
    }

    #[test]
    fn clamp_needs_a_strictly_positive_lower_limit_to_exclude_negative_zero() {
        let mut s = Shader::new(false);
        let b = s.entry;
        let ty = s.t.f32;
        let (bits, _) = load_two_u32s(&mut s, b);
        let x = s.m.cast(b, Cast::Bitcast, bits, ty);
        let one = s.m.f32(1f32.to_bits());
        for lo in [0.0f32, 0.25] {
            let lower = s.m.f32(lo.to_bits());
            let high = s.op(b, "binary.f32", Attr::ReadNone, ty, 36, &[x, one]);
            let low = s.op(b, "binary.f32", Attr::ReadNone, ty, 35, &[x, lower]);
            for clamp in [
                s.op(b, "binary.f32", Attr::ReadNone, ty, 35, &[lower, high]),
                s.op(b, "binary.f32", Attr::ReadNone, ty, 36, &[low, one]),
            ] {
                let proof = s.m.float_nonneg_info(clamp);
                assert_eq!(proof.bound, Some(0.0));
                assert_eq!(proof.nonneg_zero, lo > 0.0);
                assert_eq!(proof.unit_interval, lo > 0.0);
            }
        }
    }

    #[test]
    fn trig_mad_and_bitcasts_keep_sign_and_range_proofs_separate() {
        let mut s = Shader::new(false);
        let b = s.entry;
        let ty = s.t.f32;
        let (bits, _) = load_two_u32s(&mut s, b);
        let f = s.m.cast(b, Cast::UiToFp, bits, ty);
        let word = s.m.cast(b, Cast::Bitcast, f, s.t.i32);
        let round_trip = s.m.cast(b, Cast::Bitcast, word, ty);
        assert!(s.m.float_nonneg_info(round_trip).nonneg_zero);
        let unknown = s.m.cast(b, Cast::Bitcast, bits, ty);
        assert!(!s.m.float_nonneg_info(unknown).nonneg_zero);
        let neg = s.m.f32((-1f32).to_bits());
        for op in [12, 13] {
            let trig = s.op(b, "unary.f32", Attr::ReadNone, ty, op, &[f]);
            let proof = s.m.float_nonneg_info(trig);
            assert_eq!(proof.bound, Some(0.0));
            assert!(!proof.nonneg_zero);
            let unbounded = s.op(b, "unary.f32", Attr::ReadNone, ty, op, &[unknown]);
            assert!(s.m.float_nonneg_info(unbounded).bound.is_none());
            for addend in [f, neg] {
                let mad = s.op(b, "tertiary.f32", Attr::ReadNone, ty, 46, &[trig, trig, addend]);
                let result = s.m.float_nonneg_info(mad);
                assert!(result.bound.is_some());
                assert_eq!(result.nonneg_zero, addend == f);
            }
        }
    }

    #[test]
    fn shifts_need_an_in_range_constant_count_for_a_stable_square() {
        let mut s = Shader::new(false);
        let b = s.entry;
        let (bits, _) = load_two_u32s(&mut s, b);
        for n in [0, 31, 32, 33] {
            let count = s.m.i32(n);
            for op in [Bin::Shl, Bin::LShr] {
                let shifted = s.m.bin(b, op, bits, count);
                let value = s.m.cast(b, Cast::Bitcast, shifted, s.t.f32);
                assert_eq!(s.m.is_legacy_square(value, value), n < 32);
            }
        }
    }

    #[test]
    fn saturate_literal_zero_keeps_its_sign_through_a_single_guard() {
        for (bits, expected_guards) in [(0x8000_0000, 1), (0, 0)] {
            let mut s = Shader::new(false);
            let b = s.entry;
            let x = s.m.f32(bits);
            let sat = s.op(b, "unary.f32", Attr::ReadNone, s.t.f32, 7, &[x]);
            let zero = s.m.f32(0);
            let half = s.m.f32(0.5f32.to_bits());
            let product = s.m.bin(b, Bin::Mul, half, sat);
            let cond = s.m.cmp(b, pred::OEQ, zero, sat);
            let out = s.m.select(b, cond, zero, product);
            sink_f32(&mut s, b, out);
            s.m.terminate(b, Term::Ret);
            s.m.optimise(FOLD | DEAD);
            assert_eq!(count_selects(&s.m), expected_guards, "Saturate({bits:#010x})");
        }
    }

    #[test]
    fn saturate_keeps_signed_zero_guards() {
        // DXC's min(x, 1) then max(result, 0) may keep the first operand
        // on a tie. The guard compares equal but the product has bit 31 set.
        let x = f32::from_bits(0x8000_0000);
        let product = x * 0.5;
        assert_eq!(product.to_bits(), 0x8000_0000);
        assert_eq!((if x == 0.0 { 0.0 } else { product }).to_bits(), 0);

        for case in ["half", "both", "inverse", "exp", "abs", "square"] {
            let mut s = Shader::new(false);
            let b = s.entry;
            let ty = s.t.f32;
            let (xi, yi) = load_two_u32s(&mut s, b);
            let x = s.m.cast(b, Cast::Bitcast, xi, ty);
            let y = s.m.cast(b, Cast::Bitcast, yi, ty);
            let sx = s.op(b, "unary.f32", Attr::ReadNone, ty, 7, &[x]);
            let sy = s.op(b, "unary.f32", Attr::ReadNone, ty, 7, &[y]);
            let half = s.m.f32(0.5f32.to_bits());
            let one = s.m.f32(1.0f32.to_bits());
            let (a, other, guards) = match case {
                "half" => (sx, half, 1),
                "both" => (sx, sy, 1),
                "inverse" => (s.m.bin(b, Bin::Sub, one, sx), sy, 1),
                "exp" => (s.op(b, "unary.f32", Attr::ReadNone, ty, 21, &[sx]), sy, 1),
                "abs" => (s.op(b, "unary.f32", Attr::ReadNone, ty, 6, &[sx]), half, 0),
                _ => (sx, sx, 0),
            };
            let out = emit_legacy_mul(&mut s, b, a, other);
            sink_f32(&mut s, b, out);
            s.m.terminate(b, Term::Ret);
            s.m.optimise(FOLD | DEAD);
            assert_eq!(count_selects(&s.m), guards, "{case}");
        }
    }

    #[test]
    fn saturate_proves_range_separately_from_zero_sign() {
        let mut s = Shader::new(false);
        let b = s.entry;
        let ty = s.t.f32;
        for (bits, clear_sign) in [
            (0x8000_0000, false), // -0
            (0x8000_0001, false), // can flush to -0
            (0x0000_0000, true),
            (0x3f00_0000, true),
            (0x7f80_0000, true), // +Inf clamps to 1
            (0xff80_0000, false), // no sign proof required
            (0x7fc0_0000, false), // no sign proof required
        ] {
            let x = s.m.f32(bits);
            let sat = s.op(b, "unary.f32", Attr::ReadNone, ty, 7, &[x]);
            let p = s.m.float_nonneg_info(sat);
            assert_eq!(p.bound, Some(0.0), "{bits:#x}");
            assert!(p.unit_interval, "{bits:#x}");
            assert_eq!(p.nonneg_zero, clear_sign, "{bits:#x}");
        }
    }

    #[test]
    fn folds_all_bit_exact_positive_cases() {
        let run_case = |kind: u8| -> usize {
            let mut s = Shader::new(false);
            let b = s.entry;
            let f32t = s.t.f32;
            let (xi, yi) = load_two_u32s(&mut s, b);
            let xf = s.m.cast(b, Cast::Bitcast, xi, f32t);
            let yf = s.m.cast(b, Cast::Bitcast, yi, f32t);
            let sat_x = s.op(b, "unary.f32", Attr::ReadNone, f32t, 7, &[xf]);
            let abs_y = s.op(b, "unary.f32", Attr::ReadNone, f32t, 6, &[yf]);
            let sat_y = s.op(b, "unary.f32", Attr::ReadNone, f32t, 7, &[abs_y]);
            let abs_x = s.op(b, "unary.f32", Attr::ReadNone, f32t, 6, &[xf]);
            let half = s.m.f32(0.5f32.to_bits());
            let one = s.m.f32(1.0f32.to_bits());
            let two = s.m.f32(2.0f32.to_bits());

            let out = match kind {
                // 0: Both saturates have an independent sign proof.
                0 => {
                    let sx = s.op(b, "unary.f32", Attr::ReadNone, f32t, 7, &[abs_x]);
                    emit_legacy_mul(&mut s, b, sx, sat_y)
                }
                // 1: (1.0 - saturate(x)) * saturate(abs(y))
                1 => {
                    let inv = s.m.bin(b, Bin::Sub, one, sat_x);
                    emit_legacy_mul(&mut s, b, inv, sat_y)
                }
                // 2: FAbs(x) * 0.5 (single-factor guard after const-fold of 0.5 == 0.0)
                2 => emit_legacy_mul(&mut s, b, abs_x, half),
                // 3: UiToFp(u32) * 2.0
                3 => {
                    let u = s.m.cast(b, Cast::UiToFp, xi, f32t);
                    emit_legacy_mul(&mut s, b, u, two)
                }
                // 4: Sqrt(FAbs(x)) * 0.5
                4 => {
                    let sq = s.op(b, "unary.f32", Attr::ReadNone, f32t, 24, &[abs_x]);
                    emit_legacy_mul(&mut s, b, sq, half)
                }
                // 5: Exp(saturate(x)) * saturate(abs(y))
                5 => {
                    let ex = s.op(b, "unary.f32", Attr::ReadNone, f32t, 21, &[sat_x]);
                    emit_legacy_mul(&mut s, b, ex, sat_y)
                }
                // 6: FMax(x, 0.001) * 0.5
                6 => {
                    let eps = s.m.f32(0.001f32.to_bits());
                    let mx = s.op(b, "binary.f32", Attr::ReadNone, f32t, 35, &[xf, eps]);
                    emit_legacy_mul(&mut s, b, mx, half)
                }
                // 7: (x * x) * 2.0
                7 => {
                    let sq = s.m.bin(b, Bin::Mul, xf, xf);
                    emit_legacy_mul(&mut s, b, sq, two)
                }
                // 8: divide two converted unsigned inputs' first factor by 255.
                8 => {
                    let numerator = s.m.cast(b, Cast::UiToFp, xi, f32t);
                    let factor = s.m.cast(b, Cast::UiToFp, yi, f32t);
                    let k255 = s.m.f32(255.0f32.to_bits());
                    let q = s.m.bin(b, Bin::SDiv, numerator, k255);
                    emit_legacy_mul(&mut s, b, q, factor)
                }
                // 9: squaring `mleg(xf, xf)` (e.g. equal factors after CSE)
                9 => emit_legacy_mul(&mut s, b, xf, xf),
                // 10: Rsqrt(FAbs(x)) * 0.5 (unbounded nonneg_zero with positive normal const)
                _ => {
                    let rsq = s.op(b, "unary.f32", Attr::ReadNone, f32t, 25, &[abs_x]);
                    emit_legacy_mul(&mut s, b, rsq, half)
                }
            };
            sink_f32(&mut s, b, out);
            s.m.terminate(b, Term::Ret);
            s.m.optimise(FOLD | DEAD);
            count_selects(&s.m)
        };

        for kind in 0..=10u8 {
            assert_eq!(run_case(kind), 0, "positive case {kind} must fold away select");
        }
    }

    #[test]
    fn refuses_all_unsafe_neg_zero_subnormal_inf_nan_traps() {
        let run_trap = |trap: u8| -> usize {
            let mut s = Shader::new(false);
            let b = s.entry;
            let f32t = s.t.f32;
            let (xi, yi) = load_two_u32s(&mut s, b);
            let xf = s.m.cast(b, Cast::Bitcast, xi, f32t);
            let yf = s.m.cast(b, Cast::Bitcast, yi, f32t);
            let abs_x = s.op(b, "unary.f32", Attr::ReadNone, f32t, 6, &[xf]);
            // Do not let a missing sign proof mask the trap under test.
            let sat_x = s.op(b, "unary.f32", Attr::ReadNone, f32t, 7, &[abs_x]);
            let abs_y = s.op(b, "unary.f32", Attr::ReadNone, f32t, 6, &[yf]);
            let sat_y = s.op(b, "unary.f32", Attr::ReadNone, f32t, 7, &[abs_y]);
            let half = s.m.f32(0.5f32.to_bits());
            let neg_half = s.m.f32((-0.5f32).to_bits());
            let zero = s.m.f32(0);

            let out = match trap {
                // 0: FMax(x, +0.0) can preserve -0.0 under IEEE-754-2008 maxNum
                0 => {
                    let mx = s.op(b, "binary.f32", Attr::ReadNone, f32t, 35, &[xf, zero]);
                    emit_legacy_mul(&mut s, b, mx, half)
                }
                // 1: SiToFp can be negative -> (-1.0) * (+0.0) = -0.0
                1 => {
                    let si = s.m.cast(b, Cast::SiToFp, xi, f32t);
                    emit_legacy_mul(&mut s, b, si, sat_y)
                }
                // 2: negative constant factor (-0.5) * (+0.0) = -0.0
                2 => emit_legacy_mul(&mut s, b, sat_x, neg_half),
                // 3: dynamic value capped by a positive subnormal can be +0.0/subnormal -> (+0.0) * (+Inf) = NaN
                3 => {
                    let sub = s.m.f32(0x0000_0001);
                    let small = s.op(b, "binary.f32", Attr::ReadNone, f32t, 36, &[sat_y, sub]);
                    emit_legacy_mul(&mut s, b, abs_x, small)
                }
                // 4: Sqrt(unknown) can return -0.0 for x = -0.0
                4 => {
                    let sq = s.op(b, "unary.f32", Attr::ReadNone, f32t, 24, &[xf]);
                    emit_legacy_mul(&mut s, b, sq, half)
                }
                // 5: Rsqrt(unknown) can return -Inf for x = -0.0
                5 => {
                    let rsq = s.op(b, "unary.f32", Attr::ReadNone, f32t, 25, &[xf]);
                    emit_legacy_mul(&mut s, b, rsq, half)
                }
                // 6: Exp(unknown) can be +Inf -> (+Inf) * (+0.0) = NaN
                6 => {
                    let ex = s.op(b, "unary.f32", Attr::ReadNone, f32t, 21, &[xf]);
                    emit_legacy_mul(&mut s, b, ex, sat_y)
                }
                // 7: FDiv by tiny normal constant (1e-35) can overflow UiToFp to +Inf
                7 => {
                    let ui = s.m.cast(b, Cast::UiToFp, xi, f32t);
                    let tiny = s.m.f32(1e-35f32.to_bits());
                    let q = s.m.bin(b, Bin::SDiv, ui, tiny);
                    emit_legacy_mul(&mut s, b, q, sat_y)
                }
                // 8: FDiv sat_x / f32::MIN_POSITIVE hits bound 0 - (-126) = 126 (must stay unbounded)
                8 => {
                    let min_pos = s.m.f32(f32::MIN_POSITIVE.to_bits());
                    let q = s.m.bin(b, Bin::SDiv, sat_x, min_pos);
                    emit_legacy_mul(&mut s, b, q, sat_y)
                }
                // 9: FAbs(x) * saturate(abs(y)): FAbs(x) can be +Inf, and +Inf * +0.0 = NaN
                9 => emit_legacy_mul(&mut s, b, abs_x, sat_y),
                // 10: arbitrary unknown floats
                10 => emit_legacy_mul(&mut s, b, xf, yf),
                // 11: Round(unknown) can return -0.0 for x = -0.1
                11 => {
                    let rn = s.op(b, "unary.f32", Attr::ReadNone, f32t, 26, &[xf]);
                    emit_legacy_mul(&mut s, b, rn, half)
                }
                // 12: Frc(unknown) can be NaN for x = ±Inf
                _ => {
                    let fr = s.op(b, "unary.f32", Attr::ReadNone, f32t, 22, &[xf]);
                    emit_legacy_mul(&mut s, b, fr, sat_y)
                }
            };
            sink_f32(&mut s, b, out);
            s.m.terminate(b, Term::Ret);
            s.m.optimise(FOLD | DEAD);
            count_selects(&s.m)
        };

        for trap in 0..=12u8 {
            assert_eq!(run_trap(trap), 1, "unsafe trap {trap} MUST NOT fold");
        }

        // Direct two-factor check: positive subnormal constant is NOT treated as
        // `is_pos_normal_f32_const`, so `mleg(FAbs(x), +min_subnormal)` must not fold.
        let mut s = Shader::new(false);
        let b = s.entry;
        let f32t = s.t.f32;
        let (xi, _) = load_two_u32s(&mut s, b);
        let xf = s.m.cast(b, Cast::Bitcast, xi, f32t);
        let abs_x = s.op(b, "unary.f32", Attr::ReadNone, f32t, 6, &[xf]);
        let sub = s.m.f32(0x0000_0001);
        assert!(!s.m.legacy_product_is_exact(abs_x, sub, None));

        // `FMin(FAbs(a), FAbs(b)) == 0.0` guard must NOT fold even for non-negative
        // finite factors (DXIL allows FMin to flush subnormals such as 0x0000_0001
        // while fmul(0x0000_0001, f32::MAX) may stay non-zero).
        let mut s_fmin = Shader::new(false);
        let bf = s_fmin.entry;
        let f32t = s_fmin.t.f32;
        let (xi, yi) = load_two_u32s(&mut s_fmin, bf);
        let xf = s_fmin.m.cast(bf, Cast::Bitcast, xi, f32t);
        let yf = s_fmin.m.cast(bf, Cast::Bitcast, yi, f32t);
        let abs_x = s_fmin.op(bf, "unary.f32", Attr::ReadNone, f32t, 6, &[xf]);
        let abs_y = s_fmin.op(bf, "unary.f32", Attr::ReadNone, f32t, 6, &[yf]);
        let sat_x = s_fmin.op(bf, "unary.f32", Attr::ReadNone, f32t, 7, &[abs_x]);
        let sat_y = s_fmin.op(bf, "unary.f32", Attr::ReadNone, f32t, 7, &[abs_y]);
        let out_fmin = emit_legacy_mul_fmin(&mut s_fmin, bf, sat_x, sat_y);
        sink_f32(&mut s_fmin, bf, out_fmin);
        let min_sub = s_fmin.m.f32(0x0000_0001);
        let fmax = s_fmin.m.f32(f32::MAX.to_bits());
        let out_sub = emit_legacy_mul_fmin(&mut s_fmin, bf, min_sub, fmax);
        sink_f32(&mut s_fmin, bf, out_sub);
        s_fmin.m.terminate(bf, Term::Ret);
        s_fmin.m.optimise(FOLD | DEAD);
        assert_eq!(
            count_selects(&s_fmin.m),
            2,
            "FMin(FAbs(a), FAbs(b)) == 0 guard must keep select (including 0x0000_0001 * f32::MAX)"
        );
    }

    #[test]
    fn legacy_fdiv_bounds_straddle_powers_of_two() {
        let mut s = Shader::new(false);
        let one = s.m.f32(1.0_f32.to_bits());
        for exp in [-20, -1, 0, 1, 4, 23, 60] {
            let power = 2.0_f32.powi(exp).to_bits();
            for (bits, top, inverse) in [
                (power - 1, exp, 1 - exp),
                (power, exp, -exp),
                (power + 1, exp + 1, -exp),
            ] {
                let k = s.m.f32(bits);
                let quotient = s.m.bin(s.entry, Bin::SDiv, one, k);
                assert_eq!(s.m.float_nonneg_info(k).bound, Some(top as f32), "{bits:#x}");
                assert_eq!(s.m.float_nonneg_info(quotient).bound, Some(inverse as f32), "1 / {bits:#x}");
            }
        }
    }

    #[test]
    fn legacy_fdiv_keeps_signed_overflow_and_underflow_guards() {
        for d in [-255.0_f32, 0.0, -0.0, f32::MIN_POSITIVE, f32::MAX, f32::INFINITY, f32::NAN] {
            let mut s = Shader::new(false);
            let b = s.entry;
            let (x, y) = load_two_u32s(&mut s, b);
            let x = s.m.cast(b, Cast::UiToFp, x, s.t.f32);
            let y = s.m.cast(b, Cast::UiToFp, y, s.t.f32);
            let k = s.m.f32(d.to_bits());
            let q = s.m.bin(b, Bin::SDiv, x, k);
            let out = emit_legacy_mul(&mut s, b, q, y);
            sink_f32(&mut s, b, out);
            s.m.terminate(b, Term::Ret);
            s.m.optimise(FOLD | DEAD);
            assert_eq!(count_selects(&s.m), 1, "guard lost for divisor {d:?}");
        }
    }
}

/// CINDER_CSE_LOCAL (vodka #4113): bit 0 binding handles, bit 1 i1 logic.
/// Cache the parsed mode once, then filter the optional program list per translation.
/// Cinder exposes AMD but no RDNA 2 tuning fact, so leave this opt-in.
fn cse_local_mode() -> u8 {
    static MODE: std::sync::OnceLock<(u8, Vec<u64>)> = std::sync::OnceLock::new();
    let (mode, only) = MODE.get_or_init(|| {
        let value = std::env::var("CINDER_CSE_LOCAL").ok();
        cse_local_choice(value.as_deref(), false)
    });
    if only.is_empty() || only.contains(&crate::emit::by_hash::current_hash()) {
        *mode
    } else {
        0
    }
}

fn cse_local_choice(value: Option<&str>, rdna2_tuning: bool) -> (u8, Vec<u64>) {
    if value.is_none_or(|v| v.trim().is_empty()) {
        return (u8::from(rdna2_tuning) * 2, Vec::new());
    }
    let v = value.unwrap_or_default().trim();
    let (kind, hashes) = v.split_once('@').unwrap_or((v, ""));
    let mode = match kind {
        "handles" => 1,
        "bools" => 2,
        "both" => 3,
        _ => 0,
    };
    let only: Vec<u64> = hashes
        .split(',')
        .filter_map(|h| u64::from_str_radix(h.trim().trim_start_matches("0x"), 16).ok())
        .collect();
    // A malformed restriction must never widen the workaround to every shader.
    if v.contains('@') && only.is_empty() {
        return (0, only);
    }
    (mode, only)
}

#[cfg(test)]
mod cse_local_tests {
    use super::cse_local_choice;

    #[test]
    fn cse_local_defaults_to_bools_on_rdna2_and_keeps_explicit_overrides() {
        assert_eq!(cse_local_choice(None, true), (2, vec![]));
        assert_eq!(cse_local_choice(None, false), (0, vec![]));
        assert_eq!(cse_local_choice(Some(""), true), (2, vec![]));
        assert_eq!(cse_local_choice(Some("0"), true), (0, vec![]));
        for off in ["off", "none", "false", "no"] {
            assert_eq!(cse_local_choice(Some(off), true), (0, vec![]));
        }
        assert_eq!(cse_local_choice(Some("handles"), true), (1, vec![]));
        assert_eq!(cse_local_choice(Some("bools"), false), (2, vec![]));
        assert_eq!(cse_local_choice(Some("both"), true), (3, vec![]));
        assert_eq!(cse_local_choice(Some("typo"), true), (0, vec![]));
        for bad in ["bools@", "bools@oops", "bools@10000000000000000"] {
            assert_eq!(cse_local_choice(Some(bad), true), (0, vec![]));
        }
        let h = 0xa53a_7977_fe76_2268u64;
        assert_eq!(cse_local_choice(Some("bools@a53a7977fe762268"), true), (2, vec![h]));
        assert_eq!(
            cse_local_choice(Some("bools@0xa53a7977fe762268, garbage"), true),
            (2, vec![h])
        );
    }
}

struct WaveUniform<'a> {
    m: &'a Module,
    block_of: Vec<usize>,
    preds: Vec<Vec<usize>>,
    idom: Vec<usize>,
    loops: Vec<Vec<bool>>,
    parted: Vec<bool>,
    uni: Vec<bool>,
}

impl WaveUniform<'_> {
    fn dominates(&self, a: usize, mut b: usize) -> bool {
        loop {
            if a == b {
                return true;
            }
            if b == 0 || self.idom[b] == usize::MAX {
                return false;
            }
            b = self.idom[b];
        }
    }

    fn is_u(&self, v: V, at: usize) -> bool {
        match v {
            V::Inst(i) => {
                let b = self.block_of[i as usize];
                self.uni[i as usize]
                    && !(self.loops.iter().zip(&self.parted))
                        .any(|(l, &p)| p && l[b] && !l[at])
            }
            V::Const(k) => !matches!(self.m.consts[k as usize].1, Const::Undef),
            _ => true,
        }
    }

    fn lane_branch(&self, x: usize) -> Option<(usize, usize)> {
        match self.m.blocks[x].term {
            Some(Term::CondBr(c, t, f)) if t != f && !self.is_u(c, x) => Some((t, f)),
            _ => None,
        }
    }

    fn op(&self, i: u32) -> bool {
        let at = self.block_of[i as usize];
        let u = |v: V| self.is_u(v, at);
        match &self.m.insts[i as usize].op {
            Op::Bin(_, a, b) | Op::Cmp(_, a, b) => u(*a) && u(*b),
            Op::Cast(_, v) | Op::Extract(v, _) => u(*v),
            Op::Select(c, t, f) => {
                u(*t)
                    && u(*f)
                    && (u(*c)
                        || self.m.first_lane_of(*t) == Some(*f)
                        || self.m.first_lane_of(*f) == Some(*t))
            }
            Op::Phi(incoming) => self.join(at, incoming),
            Op::Call(f, args) => {
                let name = self.m.funcs[*f as usize].name.as_str();
                let name = name.strip_prefix("dx.op.").unwrap_or(name);
                let arg = |n: usize| args.get(n).is_some_and(|&a| u(a));
                if [
                    "groupId.",
                    "waveReadLaneFirst.",
                    "waveActiveAllEqual.",
                    "waveActiveOp.",
                    "waveActiveBit.",
                ]
                .iter()
                .any(|p| name.starts_with(p))
                    || matches!(
                        name,
                        "waveAnyTrue" | "waveAllTrue" | "waveActiveBallot"
                    )
                {
                    true
                } else if name == "createHandleFromBinding" {
                    arg(1) && arg(2)
                } else if name.starts_with("cbufferLoadLegacy.") {
                    arg(1) && arg(2)
                } else if name == "createHandleFromHeap" {
                    arg(1) && arg(2)
                } else if name == "annotateHandle" {
                    arg(1)
                } else if name.starts_with("unary.") {
                    // Only lane-local scalar math opcodes (6..=30); screen-space derivatives
                    // (DerivCoarse/Fine 83..=86) read inactive quad neighbours and are not uniform.
                    args.first()
                        .and_then(|&a| self.m.int_k(a))
                        .is_some_and(|(_, op)| (6..=30).contains(&op))
                        && args.iter().all(|&a| u(a))
                } else if [
                    "unaryBits.",
                    "binary.",
                    "tertiary.",
                    "isSpecialFloat.",
                    "dot",
                ]
                .iter()
                .any(|p| name.starts_with(p))
                {
                    args.iter().all(|&a| u(a))
                } else {
                    false
                }
            }
            _ => false,
        }
    }

    fn join(&self, b: usize, incoming: &[(V, usize)]) -> bool {
        if b == 0
            || !incoming
                .iter()
                .all(|&(v, p)| self.idom[p] != usize::MAX && self.is_u(v, p))
        {
            return false;
        }
        // Any predecessor inside a parted loop that does not contain `b` can exit on
        // different iterations for different lanes, making the exit phi lane-varying.
        if incoming.iter().any(|&(_, p)| {
            self.loops
                .iter()
                .zip(&self.parted)
                .any(|(l, &parted)| parted && l[p] && !l[b])
        }) {
            return false;
        }
        let n = self.m.blocks.len();
        let mut seen = vec![false; n];
        let mut leaves = vec![false; n];
        let mut region = Vec::new();
        for &(_, pred) in incoming {
            let stop = if self.dominates(b, pred) {
                b
            } else {
                self.idom[b]
            };
            for &x in &region {
                seen[x] = false;
                leaves[x] = false;
            }
            region.clear();
            region.push(pred);
            seen[pred] = true;
            let mut stack = vec![pred];
            while let Some(x) = stack.pop() {
                if x == stop {
                    continue;
                }
                if x == 0 {
                    return false;
                }
                for &p in &self.preds[x] {
                    if !seen[p] {
                        seen[p] = true;
                        region.push(p);
                        stack.push(p);
                    }
                }
            }
            let mut more = true;
            while more {
                more = false;
                for &x in &region {
                    if x == pred || x == stop || leaves[x] {
                        continue;
                    }
                    let out = successors(self.m.blocks[x].term).iter().any(|&s| {
                        !seen[s]
                            || (stop == b && s == stop)
                            || (s != pred && s != stop && leaves[s])
                    });
                    if out {
                        leaves[x] = true;
                        more = true;
                    }
                }
            }
            for &x in &region {
                let Some((t, f)) = self.lane_branch(x) else {
                    continue;
                };
                if x == pred
                    || x == stop
                    || !seen[t]
                    || !seen[f]
                    || (stop == b && (t == stop || f == stop))
                    || leaves[t]
                    || leaves[f]
                {
                    return false;
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod wave_uniform_fold_tests {
    use super::*;
    use crate::emit::shader::Shader;

    fn raw_load_i32(s: &mut Shader, b: usize, h: V, off: V) -> V {
        let mask = s.m.i8(1);
        let align = s.m.i32(4);
        let undef = s.m.undef(s.t.i32);
        s.op(
            b,
            "rawBufferLoad.i32",
            Attr::ReadOnly,
            s.t.res_ret,
            139,
            &[h, off, undef, mask, align],
        )
    }

    #[test]
    fn folds_wave_read_lane_first_of_uniform_group_id_and_keeps_varying_thread_id() {
        let mut s = Shader::new(false);
        let b = s.entry;
        let i32t = s.t.i32;
        let zero = s.m.i32(0);
        let gid = s.op(b, "groupId.i32", Attr::ReadNone, i32t, 94, &[zero]);
        let tid = s.op(b, "threadId.i32", Attr::ReadNone, i32t, 93, &[zero]);
        let first_gid = s.op(b, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[gid]);
        let first_tid = s.op(b, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[tid]);
        let sum = s.m.bin(b, Bin::Add, first_gid, first_tid);
        let h = s.root_uav_handle(0);
        let mask = s.m.i8(1);
        let align = s.m.i32(4);
        let undef = s.m.undef(i32t);
        s.op(b, "rawBufferStore.i32", Attr::NoUnwind, s.t.void, 140, &[h, zero, undef, sum, undef, undef, undef, mask, align]);
        s.m.terminate(b, Term::Ret);

        s.m.optimise(FOLD | DEAD);
        let remaining_first: usize = s.m.blocks.iter().flat_map(|blk| blk.body.iter()).filter(|&&id| {
            matches!(&s.m.insts[id as usize].op, Op::Call(f, _) if s.m.funcs[*f as usize].name == "dx.op.waveReadLaneFirst.i32")
        }).count();
        assert_eq!(remaining_first, 1, "uniform groupId waveReadLaneFirst must fold, varying threadId must stay");
    }

    #[test]
    fn clears_non_uniform_on_load_handle_but_keeps_get_dimensions_handle_marked() {
        let mut s = Shader::new(false);
        let b = s.entry;
        let i32t = s.t.i32;
        let zero = s.m.i32(0);
        let gid = s.op(b, "groupId.i32", Attr::ReadNone, i32t, 94, &[zero]);
        let one = s.m.i32(1);
        let idx_size = s.m.bin(b, Bin::Add, gid, one);
        let no = s.m.bool(false);
        let yes = s.m.bool(true);
        let h_load = s.op(b, "createHandleFromHeap", Attr::ReadNone, s.t.handle, 218, &[gid, no, yes]);
        let h_size = s.op(b, "createHandleFromHeap", Attr::ReadNone, s.t.handle, 218, &[idx_size, no, yes]);
        let dims_ty = s.m.named_struct("dx.types.Dimensions", vec![i32t, i32t, i32t, i32t]);
        let dims = s.op(b, "getDimensions", Attr::ReadOnly, dims_ty, 72, &[h_size, zero]);
        let w = s.m.extract(b, dims, 0);
        let load = raw_load_i32(&mut s, b, h_load, zero);
        let v = s.m.extract(b, load, 0);
        let sum = s.m.bin(b, Bin::Add, w, v);
        let out_h = s.root_uav_handle(0);
        let mask = s.m.i8(1);
        let align = s.m.i32(4);
        let undef = s.m.undef(i32t);
        s.op(b, "rawBufferStore.i32", Attr::NoUnwind, s.t.void, 140, &[out_h, zero, undef, sum, undef, undef, undef, mask, align]);
        s.m.terminate(b, Term::Ret);

        s.m.optimise(ALL);
        let mut load_non_uni = None;
        let mut size_non_uni = None;
        for &id in s.m.blocks.iter().flat_map(|blk| blk.body.iter()) {
            if let Op::Call(f, args) = &s.m.insts[id as usize].op
                && s.m.funcs[*f as usize].name == "dx.op.createHandleFromHeap"
            {
                let mark = s.m.int_k(args[3]) == Some((1, 1));
                if args[1] == gid {
                    load_non_uni = Some(mark);
                } else {
                    size_non_uni = Some(mark);
                }
            }
        }
        assert_eq!(load_non_uni, Some(false), "uniform load heap handle should clear nonUniformIndex");
        assert_eq!(size_non_uni, Some(true), "getDimensions heap handle must keep nonUniformIndex");
    }

    #[test]
    fn kept_non_uniform_marks_survive_a_uniform_index() {
        let mut s = Shader::new(false);
        let b = s.entry;
        let i32t = s.t.i32;
        let zero = s.m.i32(0);
        let gid = s.op(b, "groupId.i32", Attr::ReadNone, i32t, 94, &[zero]);
        let no = s.m.bool(false);
        let yes = s.m.bool(true);
        let h_load = s.op(b, "createHandleFromHeap", Attr::ReadNone, s.t.handle, 218, &[gid, no, yes]);
        let load = raw_load_i32(&mut s, b, h_load, zero);
        let v = s.m.extract(b, load, 0);
        let out_h = s.root_uav_handle(0);
        let mask = s.m.i8(1);
        let align = s.m.i32(4);
        let undef = s.m.undef(i32t);
        s.op(b, "rawBufferStore.i32", Attr::NoUnwind, s.t.void, 140, &[out_h, zero, undef, v, undef, undef, undef, mask, align]);
        s.m.terminate(b, Term::Ret);

        s.m.set_keep_non_uniform(true);
        s.m.optimise(ALL);
        let marks: Vec<bool> = s.m.blocks.iter().flat_map(|blk| blk.body.iter()).filter_map(|&id| {
            if let Op::Call(f, args) = &s.m.insts[id as usize].op
                && s.m.funcs[*f as usize].name == "dx.op.createHandleFromHeap"
            {
                Some(s.m.int_k(args[3]) == Some((1, 1)))
            } else {
                None
            }
        }).collect();
        assert_eq!(marks, vec![true], "set_keep_non_uniform(true) must preserve nonUniformIndex on uniform index");
    }

    #[test]
    fn keeps_undef_deriv_and_shared_sized_index_non_uniform() {
        let mut s = Shader::new(false);
        let b = s.entry;
        let i32t = s.t.i32;
        let f32t = s.t.f32;
        let zero = s.m.i32(0);
        let undef_i = s.m.undef(i32t);
        let first_undef = s.op(b, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[undef_i]);
        let gid = s.op(b, "groupId.i32", Attr::ReadNone, i32t, 94, &[zero]);
        let gid_f = s.m.cast(b, Cast::SiToFp, gid, f32t);
        let deriv = s.op(b, "unary.f32", Attr::ReadNone, f32t, 85, &[gid_f]);
        let first_deriv = s.op(b, "waveReadLaneFirst.f32", Attr::NoUnwind, f32t, 118, &[deriv]);
        let first_deriv_i = s.m.cast(b, Cast::Bitcast, first_deriv, i32t);

        let no = s.m.bool(false);
        let yes = s.m.bool(true);
        let h_load = s.op(b, "createHandleFromHeap", Attr::ReadNone, s.t.handle, 218, &[gid, no, yes]);
        let h_size = s.op(b, "createHandleFromHeap", Attr::ReadNone, s.t.handle, 218, &[gid, no, yes]);
        let dims_ty = s.m.named_struct("dx.types.Dimensions", vec![i32t, i32t, i32t, i32t]);
        let dims = s.op(b, "getDimensions", Attr::ReadOnly, dims_ty, 72, &[h_size, zero]);
        let w = s.m.extract(b, dims, 0);
        let load = raw_load_i32(&mut s, b, h_load, zero);
        let v = s.m.extract(b, load, 0);
        let s1 = s.m.bin(b, Bin::Add, first_undef, first_deriv_i);
        let s2 = s.m.bin(b, Bin::Add, w, v);
        let sum = s.m.bin(b, Bin::Add, s1, s2);
        let out_h = s.root_uav_handle(0);
        let mask = s.m.i8(1);
        let align = s.m.i32(4);
        s.op(b, "rawBufferStore.i32", Attr::NoUnwind, s.t.void, 140, &[out_h, zero, undef_i, sum, undef_i, undef_i, undef_i, mask, align]);
        s.m.terminate(b, Term::Ret);

        s.m.optimise(FOLD | DEAD);
        let remaining_first: usize = s.m.blocks.iter().flat_map(|blk| blk.body.iter()).filter(|&&id| {
            matches!(&s.m.insts[id as usize].op, Op::Call(f, _) if s.m.funcs[*f as usize].name.starts_with("dx.op.waveReadLaneFirst."))
        }).count();
        assert_eq!(remaining_first, 2, "neither undef nor DerivFineX waveReadLaneFirst may fold");

        let mut heap_marks = Vec::new();
        for &id in s.m.blocks.iter().flat_map(|blk| blk.body.iter()) {
            if let Op::Call(f, args) = &s.m.insts[id as usize].op
                && s.m.funcs[*f as usize].name == "dx.op.createHandleFromHeap"
            {
                heap_marks.push(s.m.int_k(args[3]) == Some((1, 1)));
            }
        }
        assert!(!heap_marks.is_empty() && heap_marks.iter().all(|&m| m), "shared index with getDimensions must keep nonUniformIndex=true: {heap_marks:?}");
    }

    #[test]
    fn parted_loop_exit_phi_keeps_wave_read_lane_first() {
        let mut s = Shader::new(false);
        let entry = s.entry;
        let h = s.m.new_block();
        let b1 = s.m.new_block();
        let exit = s.m.new_block();
        let i32t = s.t.i32;
        let zero = s.m.i32(0);
        let limit = s.m.i32(64);
        let tid = s.op(entry, "threadId.i32", Attr::ReadNone, i32t, 93, &[zero]);
        s.m.terminate(entry, Term::Br(h));

        let x = s.op(h, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[tid]);
        let eq = s.m.cmp(h, pred::EQ, tid, x);
        s.m.terminate(h, Term::CondBr(eq, b1, h));

        let lt = s.m.cmp(b1, pred::IULT, x, limit);
        s.m.terminate(b1, Term::CondBr(lt, exit, h));

        let p = s.m.phi(exit, i32t);
        s.m.set_phi(p, vec![(x, b1)]);
        let y = s.op(exit, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[p]);
        let out_h = s.root_uav_handle(0);
        let mask = s.m.i8(1);
        let align = s.m.i32(4);
        let undef = s.m.undef(i32t);
        s.op(exit, "rawBufferStore.i32", Attr::NoUnwind, s.t.void, 140, &[out_h, zero, undef, y, undef, undef, undef, mask, align]);
        s.m.terminate(exit, Term::Ret);

        s.m.optimise(FOLD | DEAD);
        let exit_first: usize = s.m.blocks[exit].body.iter().filter(|&&id| {
            matches!(&s.m.insts[id as usize].op, Op::Call(f, _) if s.m.funcs[*f as usize].name == "dx.op.waveReadLaneFirst.i32")
        }).count();
        assert_eq!(exit_first, 1, "waveReadLaneFirst on parted-loop exit phi must not fold");
    }

    #[test]
    fn handle_phi_across_divergent_branch_keeps_non_uniform() {
        let mut s = Shader::new(false);
        let entry = s.entry;
        let b1 = s.m.new_block();
        let b2 = s.m.new_block();
        let join = s.m.new_block();
        let i32t = s.t.i32;
        let zero = s.m.i32(0);
        let one = s.m.i32(1);
        let two = s.m.i32(2);
        let no = s.m.bool(false);
        let yes = s.m.bool(true);
        let tid = s.op(entry, "threadId.i32", Attr::ReadNone, i32t, 93, &[zero]);
        let cond = s.m.cmp(entry, pred::EQ, tid, zero);
        s.m.terminate(entry, Term::CondBr(cond, b1, b2));

        let h1 = s.op(b1, "createHandleFromHeap", Attr::ReadNone, s.t.handle, 218, &[one, no, yes]);
        s.m.terminate(b1, Term::Br(join));

        let h2 = s.op(b2, "createHandleFromHeap", Attr::ReadNone, s.t.handle, 218, &[two, no, yes]);
        s.m.terminate(b2, Term::Br(join));

        let h_phi = s.m.phi(join, s.t.handle);
        s.m.set_phi(h_phi, vec![(h1, b1), (h2, b2)]);
        let load = raw_load_i32(&mut s, join, h_phi, zero);
        let v = s.m.extract(join, load, 0);
        let out_h = s.root_uav_handle(0);
        let mask = s.m.i8(1);
        let align = s.m.i32(4);
        let undef = s.m.undef(i32t);
        s.op(join, "rawBufferStore.i32", Attr::NoUnwind, s.t.void, 140, &[out_h, zero, undef, v, undef, undef, undef, mask, align]);
        s.m.terminate(join, Term::Ret);

        s.m.optimise(FOLD | DEAD);
        let marks: Vec<bool> = s.m.blocks.iter().flat_map(|blk| blk.body.iter()).filter_map(|&id| {
            if let Op::Call(f, args) = &s.m.insts[id as usize].op
                && s.m.funcs[*f as usize].name == "dx.op.createHandleFromHeap"
            {
                Some(s.m.int_k(args[3]) == Some((1, 1)))
            } else {
                None
            }
        }).collect();
        assert_eq!(marks, vec![true, true], "handles merged by Phi across divergent branch must keep nonUniformIndex=true");
    }

    fn store_value(s: &Shader, blk: usize) -> V {
        s.m.blocks[blk]
            .body
            .iter()
            .rev()
            .find_map(|&id| match &s.m.insts[id as usize].op {
                Op::Call(f, args) if s.m.funcs[*f as usize].name == "dx.op.rawBufferStore.i32" => {
                    Some(args[4])
                }
                _ => None,
            })
            .expect("rawBufferStore.i32 present")
    }

    #[test]
    fn early_depth_rejects_memory_effects_but_allows_private_scratch() {
        for kind in 0..4 {
            let mut s = Shader::new(false);
            let b = s.entry;
            let zero = s.m.i32(0);
            let shared = s.m.global("shared", s.t.i32, 3);
            match kind {
                0 => s.m.store(b, shared, zero),
                1 => { s.m.atomic(b, crate::emit::bitcode::Rmw::Add, shared, zero); }
                2 => { s.m.cmpxchg(b, shared, zero, zero); }
                _ => {
                    let own = s.m.private_global("scratch", zero);
                    s.m.store(b, own, zero);
                }
            }
            s.m.terminate(b, Term::Ret);
            assert_eq!(s.m.safe_for_early_depth(), kind == 3);
        }
    }

    #[test]
    fn nested_same_block_wave_read_lane_first_folds_only_when_enabled() {
        let build = || {
            let mut s = Shader::new(false);
            let b = s.entry;
            let i32t = s.t.i32;
            let zero = s.m.i32(0);
            let tid = s.op(b, "threadId.i32", Attr::ReadNone, i32t, 93, &[zero]);
            let first = s.op(b, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[tid]);
            let nested = s.op(b, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[first]);
            let out_h = s.root_uav_handle(0);
            let mask = s.m.i8(1);
            let align = s.m.i32(4);
            let undef = s.m.undef(i32t);
            s.op(b, "rawBufferStore.i32", Attr::NoUnwind, s.t.void, 140, &[out_h, zero, undef, nested, undef, undef, undef, mask, align]);
            s.m.terminate(b, Term::Ret);
            (s, first, nested)
        };

        let (mut enabled, first, nested) = build();
        assert!(enabled.m.fold_uniform_wave_reads_with(true));
        assert_eq!(store_value(&enabled, enabled.entry), first, "enabled must fold nested waveReadLaneFirst to inner");
        assert_ne!(store_value(&enabled, enabled.entry), nested);

        let (mut disabled, _first, nested) = build();
        assert!(!disabled.m.fold_uniform_wave_reads_with(false));
        assert_eq!(store_value(&disabled, disabled.entry), nested, "disabled must preserve nested waveReadLaneFirst");
    }

    #[test]
    fn cross_block_uniform_wave_read_lane_first_folds() {
        let mut s = Shader::new(false);
        let entry = s.entry;
        let b1 = s.m.new_block();
        let b2 = s.m.new_block();
        let i32t = s.t.i32;
        let zero = s.m.i32(0);
        let gid = s.op(entry, "groupId.i32", Attr::ReadNone, i32t, 94, &[zero]);
        let tid = s.op(entry, "threadId.i32", Attr::ReadNone, i32t, 93, &[zero]);
        let cond = s.m.cmp(entry, pred::EQ, tid, zero);
        s.m.terminate(entry, Term::CondBr(cond, b1, b2));

        let read_gid = s.op(b1, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[gid]);
        let out_h = s.root_uav_handle(0);
        let mask = s.m.i8(1);
        let align = s.m.i32(4);
        let undef = s.m.undef(i32t);
        s.op(b1, "rawBufferStore.i32", Attr::NoUnwind, s.t.void, 140, &[out_h, zero, undef, read_gid, undef, undef, undef, mask, align]);
        s.m.terminate(b1, Term::Ret);
        s.m.terminate(b2, Term::Ret);

        assert!(s.m.fold_uniform_wave_reads_with(true));
        assert_eq!(store_value(&s, b1), gid, "cross-block uniform groupId waveReadLaneFirst must fold");
    }

    #[test]
    fn diverging_converging_phi_and_exec_mask_change_keep_wave_read_lane_first() {
        // 1. Diverging/converging branch phi of constants.
        let mut s = Shader::new(false);
        let entry = s.entry;
        let b1 = s.m.new_block();
        let b2 = s.m.new_block();
        let join = s.m.new_block();
        let i32t = s.t.i32;
        let zero = s.m.i32(0);
        let one = s.m.i32(1);
        let two = s.m.i32(2);
        let tid = s.op(entry, "threadId.i32", Attr::ReadNone, i32t, 93, &[zero]);
        let cond = s.m.cmp(entry, pred::EQ, tid, zero);
        s.m.terminate(entry, Term::CondBr(cond, b1, b2));
        s.m.terminate(b1, Term::Br(join));
        s.m.terminate(b2, Term::Br(join));
        let p = s.m.phi(join, i32t);
        s.m.set_phi(p, vec![(one, b1), (two, b2)]);
        let w = s.op(join, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[p]);
        let out_h = s.root_uav_handle(0);
        let mask = s.m.i8(1);
        let align = s.m.i32(4);
        let undef = s.m.undef(i32t);
        s.op(join, "rawBufferStore.i32", Attr::NoUnwind, s.t.void, 140, &[out_h, zero, undef, w, undef, undef, undef, mask, align]);
        s.m.terminate(join, Term::Ret);
        s.m.fold_uniform_wave_reads_with(true);
        assert_eq!(store_value(&s, join), w, "phi across divergent lane_branch must not fold");

        // 2. Execution-mask change: waveReadLaneFirst inside one arm merged back at join.
        let mut s2 = Shader::new(false);
        let entry = s2.entry;
        let b1 = s2.m.new_block();
        let b2 = s2.m.new_block();
        let join = s2.m.new_block();
        let i32t = s2.t.i32;
        let zero = s2.m.i32(0);
        let tid = s2.op(entry, "threadId.i32", Attr::ReadNone, i32t, 93, &[zero]);
        let cond = s2.m.cmp(entry, pred::EQ, tid, zero);
        s2.m.terminate(entry, Term::CondBr(cond, b1, b2));
        let arm_first = s2.op(b1, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[tid]);
        s2.m.terminate(b1, Term::Br(join));
        s2.m.terminate(b2, Term::Br(join));
        let p2 = s2.m.phi(join, i32t);
        s2.m.set_phi(p2, vec![(arm_first, b1), (zero, b2)]);
        let w2 = s2.op(join, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[p2]);
        let out_h = s2.root_uav_handle(0);
        let mask = s2.m.i8(1);
        let align = s2.m.i32(4);
        let undef = s2.m.undef(i32t);
        s2.op(join, "rawBufferStore.i32", Attr::NoUnwind, s2.t.void, 140, &[out_h, zero, undef, w2, undef, undef, undef, mask, align]);
        s2.m.terminate(join, Term::Ret);
        s2.m.fold_uniform_wave_reads_with(true);
        assert_eq!(store_value(&s2, join), w2, "execution-mask change across lane_branch must not fold");
    }

    #[test]
    fn lds_and_memory_loads_stay_non_uniform_for_wave_splits() {
        let mut s = Shader::new(false);
        let b = s.entry;
        let i32t = s.t.i32;
        let zero = s.m.i32(0);
        let arr = s.m.array(64, i32t);
        let lds = s.m.global("lds", arr, 3);
        let ptr = s.m.element(b, lds, zero);
        let lds_val = s.m.load(b, ptr);
        let first_lds = s.op(b, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[lds_val]);
        let srv = s.root_srv_handle(0);
        let mem = raw_load_i32(&mut s, b, srv, zero);
        let mem_val = s.m.extract(b, mem, 0);
        let first_mem = s.op(b, "waveReadLaneFirst.i32", Attr::NoUnwind, i32t, 118, &[mem_val]);
        let sum = s.m.bin(b, Bin::Add, first_lds, first_mem);
        let out_h = s.root_uav_handle(0);
        let mask = s.m.i8(1);
        let align = s.m.i32(4);
        let undef = s.m.undef(i32t);
        s.op(b, "rawBufferStore.i32", Attr::NoUnwind, s.t.void, 140, &[out_h, zero, undef, sum, undef, undef, undef, mask, align]);
        s.m.terminate(b, Term::Ret);

        assert!(!s.m.fold_uniform_wave_reads_with(true));
        let remaining_first: usize = s.m.blocks[b]
            .body
            .iter()
            .filter(|&&id| {
                matches!(&s.m.insts[id as usize].op, Op::Call(f, _) if s.m.funcs[*f as usize].name == "dx.op.waveReadLaneFirst.i32")
            })
            .count();
        assert_eq!(remaining_first, 2, "LDS and rawBufferLoad results must remain non-uniform");
    }
}

fn ped_search_enabled(hash: u64, rdna3: bool, passes: u32) -> bool {
    hash == super::super::by_hash::PED_VELOCITY && rdna3 && passes & (FACTS | FOLD) == (FACTS | FOLD)
}

#[cfg(test)]
mod rdna3_ped_tests {
    use super::*;

    #[test]
    fn one_program_on_rdna3_with_both_passes() {
        let h = 0xdd24_ff46_af3a_e6ee;
        assert!(ped_search_enabled(h, true, ALL));
        assert!(!ped_search_enabled(h ^ 1, true, ALL));
        assert!(!ped_search_enabled(h, false, ALL));
        assert!(!ped_search_enabled(h, true, FACTS));
        assert!(!ped_search_enabled(h, true, FOLD));
    }

    // Reduced fixture adapted from larp-amd 076c3ea0 (GPL-3.0).
    /// The shape of dd24ff46af3ae6ee's two record searches, cut down: `count == 0` skips
    /// the first search with "not found" (-1), the join of that with what it found is asked
    /// whether it is -1, and the "found" side tests `count == 0` again (or, without
    /// `second_on_same_test`, another value). Returns the module and the blocks (skip, body,
    /// work, exit).
    fn searches(second_on_same_test: bool) -> (Module, [usize; 4]) {
        let mut m = Module::default();
        let i32t = m.int(32);
        let tid_ty = m.func_ty(i32t, vec![i32t, i32t]);
        let tid_fn = m.function("dx.op.threadId.i32", tid_ty, Some(Attr::ReadNone), false);
        let void_ty = m.void();
        let barrier_ty = m.func_ty(void_ty, vec![i32t, i32t]);
        let barrier_fn = m.function("dx.op.barrier", barrier_ty, Some(Attr::NoUnwind), false);
        let [entry, skip, search, join, body, skip2, work, exit] = [(); 8].map(|_| m.new_block());
        let (op_tid, op_bar, zero, one, seven, none) = (
            m.i32(93),
            m.i32(80),
            m.i32(0),
            m.i32(1),
            m.i32(7),
            m.i32(u32::MAX),
        );
        let count = m.call(entry, tid_fn, vec![op_tid, zero]);
        let empty = m.cmp(entry, pred::EQ, count, zero);
        m.terminate(entry, Term::CondBr(empty, skip, search));
        m.terminate(skip, Term::Br(join));
        let found = m.bin(search, Bin::Add, count, one);
        m.terminate(search, Term::Br(join));
        let record = m.phi(join, i32t);
        m.set_phi(record, vec![(none, skip), (found, search)]);
        let some = m.cmp(join, pred::NE, none, record);
        m.terminate(join, Term::CondBr(some, body, exit));
        let again = if second_on_same_test {
            empty
        } else {
            m.cmp(body, pred::EQ, count, seven)
        };
        m.bin(body, Bin::Add, record, one);
        m.terminate(body, Term::CondBr(again, skip2, work));
        m.terminate(skip2, Term::Br(exit));
        m.call(work, barrier_fn, vec![op_bar, one]);
        m.terminate(work, Term::Br(exit));
        m.terminate(exit, Term::Ret);
        (m, [skip, body, work, exit])
    }

    #[test]
    fn only_the_proven_branch_changes() {
        let (mut m, [skip, body, work, _]) = searches(true);
        let Some(Term::Br(join)) = m.blocks[skip].term else { panic!() };
        assert!(m.fold_ped_search());
        let Some(Term::CondBr(test, _, to)) = m.blocks[body].term else { panic!() };
        assert_eq!(m.int_k(test), Some((1, 0)));
        assert_eq!(to, work);
        // In the fixture a zero count skips the first search and the
        // "not found" sentinel never reaches the second count test.
        let folded_empty = m.int_k(test).unwrap().1 != 0;
        for count in [0u32, 1, 2, 32, u32::MAX - 1, u32::MAX] {
            let record = if count == 0 { u32::MAX } else { count.wrapping_add(1) };
            let found = record != u32::MAX;
            assert_eq!(found && count != 0, found && !folded_empty);
        }
        assert!(matches!(m.blocks[skip].term, Some(Term::Br(b)) if b == join));
        assert!(!m.fold_ped_search());
        assert!(!searches(false).0.fold_ped_search());
    }

    #[test]
    fn another_incoming_record_prevents_the_fold() {
        let (mut m, [skip, ..]) = searches(true);
        let Some(Term::Br(join)) = m.blocks[skip].term else { panic!() };
        let phi = m.blocks[join].phis[0];
        let one = m.i32(1);
        let Op::Phi(incoming) = &mut m.insts[phi as usize].op else { panic!() };
        incoming[0].0 = one;
        assert!(!m.fold_ped_search());
    }
}
