//! A DXIL vertex, pixel, compute or mesh shader under construction: the module,
//! the `dx.op` declarations it calls, its signatures and bound resources,
//! and the metadata and container that wrap it up (SM 6.6, validator 1.6).

use super::bitcode::{Attr, Md, Module, Ty, V};
use super::container::{self, Binding, Psv, SigElement};

mod nonuniform;

#[cfg(test)]
thread_local! {
    /// `(sampler, nonuniform)` of each view-heap handle made on this thread
    /// ([`Shader::heap_handle`]), for tests.
    pub(crate) static HEAP_HANDLES: std::cell::RefCell<Vec<(bool, bool)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Frozen DXIL producer identifier written to `llvm.ident`.
/// Decoupled from display/product branding: changing this string alters the
/// emitted DXIL bitcode and invalidates all on-disk driver PSO blob cache keys.
const DXIL_PRODUCER_IDENT: &str = "cinder";

/// Where the shader reads its user data: `b0` in this space.
pub const USER_DATA_SPACE: u32 = 0;
/// Where immediate samplers are bound: `s<n>` in this space.
pub const SAMPLER_SPACE: u32 = 0;
/// Where root CBVs and SRVs are bound: `b<root parameter index>` and
/// `t<root parameter index>` in this space.
pub const ROOT_CBV_SPACE: u32 = 1;

/// The root SRV `t<SLOT_STRIDES>` in [`ROOT_CBV_SPACE`] of a shader that
/// reads buffers through descriptors it picks from the view heap at an
/// index it computes (SM 6.6 dynamic resources): a raw buffer of
/// [`SLOT_STRIDES_COUNT`] dwords the host keeps, dword `i` the bytes per
/// element of the buffer view at heap slot `i` (0: none or not a buffer).
/// The console's descriptor holds that stride and its hardware multiplies
/// the element index by it; the program's code does not say it, and the
/// used-resource list only names what tables hold. A shader that has this
/// root SRV also tells the host that the buffer views of the whole heap
/// must be ready when it runs, not only those its tables name. The dword's
/// top bits say more of a typed buffer view ([`VIEW_INTEGER`],
/// [`VIEW_SIGNED`]): a reader of the stride takes [`VIEW_STRIDE_BITS`].
pub const SLOT_STRIDES: u8 = 255;
/// Dwords of the [`SLOT_STRIDES`] buffer: heap indices are clamped to it.
pub const SLOT_STRIDES_COUNT: u32 = 1 << 21;
/// The bits of a [`SLOT_STRIDES`] dword that hold the stride.
pub const VIEW_STRIDE_BITS: u32 = (1 << 30) - 1;
/// In a [`SLOT_STRIDES`] dword: a typed buffer view of an integer format
/// (`UINT` or `SINT`), whose 16-bit typed accesses (`_d16`) move the
/// channels' low 16 bits, not halves converted to and from floats (the
/// face network keeps its tensors in `R16G16B16A16_UINT` and `R16_UINT`
/// views). After VIctory 4243a96a (by cool_fox 9a6c829d6).
pub const VIEW_INTEGER: u32 = 1 << 31;
/// With [`VIEW_INTEGER`]: a signed (`SINT`) format.
pub const VIEW_SIGNED: u32 = 1 << 30;
/// A constant buffer has zero stride and the signed bit alone. Typed
/// signed views also carry VIEW_INTEGER. A texture or empty slot is zero.
pub const VIEW_CONSTANT: u32 = VIEW_SIGNED;

/// The root SRV `t<SLOT_SHIFTS>` in [`ROOT_CBV_SPACE`] of a shader that
/// reads a buffer through a descriptor from a table or the view heap: a raw
/// buffer of [`SLOT_STRIDES_COUNT`] dwords the host keeps, dword `i` the
/// bytes (0, 4, 8 or 12) by which the raw view at host view heap slot `i`
/// begins before the console's view it was made from (0 for any other
/// kind of view). D3D12 requires a raw view to begin on 16 bytes; the
/// console's untyped views (structured and raw) begin on any dword (the
/// instance culling's index lists), so the host makes each from
/// the 16 bytes at or below its start. The shader adds the dword to every
/// byte offset through such a view, except where the sum passes 2^32 (an
/// offset the console finds outside the view stays outside it), and takes
/// it from the bytes a size query reports. Root views have their own
/// dword for it ([`USER_VIEW_BIAS`]).
///
/// A slot that shows a host ray-tracing structure has [`SHIFT_STRUCTURE`]
/// there instead.
pub const SLOT_SHIFTS: u8 = 253;

/// The [`SLOT_SHIFTS`] dword of a host view heap slot that shows a host
/// ray-tracing structure (`cinder_gpu::rt::show`), and of no other slot. A
/// replacement that picks a structure from the view heap by a slot it reads
/// from memory (a light record's) traces only a slot with it
/// (`shaders/replace/trace_shadow_rays.hlsli` `shows_structure`): any other
/// descriptor read as a structure is undefined, and on AMD RDNA 2 the walk
/// took its bytes as a node address, page-faulted in the descriptor range
/// and removed the device, or never ended and hung the GPU, at the world's
/// first frames. No raw read goes through such a slot, so no offset takes it.
pub const SHIFT_STRUCTURE: u32 = 0x80;

/// `t<SLOT_TABLES>` in [`ROOT_CBV_SPACE`] is a raw buffer of host view
/// slots the host binds for the stage: a view table's user-data dword is
/// the byte offset of the table's list there times 8, and the descriptor at
/// byte `b` of the table (its address as the console code computes it) is
/// the view at the heap slot in dword `b / 32` of the list. A stage that
/// reads a view table's descriptor lists the slot in
/// [`super::HostShader::root_srvs`]. Sampler tables are not read through
/// lists.
///
/// The dword of a constant view says where its constants lie, and the
/// shader reads them as raw bytes: with [`CONSTANTS_IN_HEAP`] set, at the
/// offset in its low 28 bits, in units of 16 bytes, of the raw view at
/// heap slot [`heap_view_slot`]; otherwise at byte 0 of the raw view at the
/// heap slot the dword names.
///
/// The dword of a buffer view may say the same of the view's bytes
/// ([`BYTES_IN_HEAP`]), except where the shader takes the dword as a slot
/// alone ([`super::HostShader::slot_views`]): the host then makes no view
/// of them.
pub const SLOT_TABLES: u8 = 252;

/// The bit of a constant view's dword in a table's list ([`SLOT_TABLES`])
/// that says its constants lie in title memory the card reads in place.
pub const CONSTANTS_IN_HEAP: u32 = 1 << 31;

/// The bit of a buffer view's dword in a table's list ([`SLOT_TABLES`])
/// that says its bytes lie in title memory the card reads in place, in the
/// form of [`CONSTANTS_IN_HEAP`]: the view's first byte is at the offset in
/// the dword's low 28 bits, in units of 16 bytes, of the raw view at heap
/// slot [`heap_view_slot`]. The view has no end there: a read past its
/// bytes reads what lies after them in the title's memory. At no entry of
/// [`super::HostShader::slot_views`].
pub const BYTES_IN_HEAP: u32 = CONSTANTS_IN_HEAP;

/// The most bytes the view at [`heap_view_slot`] may show: a list's dword
/// names an offset in 28 bits of 16 bytes ([`CONSTANTS_IN_HEAP`]), and the
/// translation keeps the byte offset of every raw load below 2^31 - 64.
pub const CONSTANTS_REACH: u64 = 0x7fff_0000;

/// The view-heap slot of the raw view of the title memory the card reads
/// in place (the title's graphics heap), which a table's constants are
/// read through by offset ([`CONSTANTS_IN_HEAP`]): the first slot past the
/// null slot that ends the title's slots ([`view_title_limit`]), the same
/// in every shader translated under one limit. The host makes the view
/// there once and never again.
pub fn heap_view_slot() -> u32 {
    view_title_limit() + 1
}

/// Entries of the loop report's buffer ([`loop_report_slot`]), a power of
/// two; an entry is four dwords.
pub const LOOP_REPORT_ENTRIES: u32 = 1 << 16;

/// The view-heap slot of the loop report's buffer ([`super::loop_report`]):
/// the slot after [`heap_view_slot`], the same in every shader translated
/// under one limit. The host shows the buffer there, writable; where it
/// does not, the slot is null and the stores do nothing.
pub fn loop_report_slot() -> u32 {
    heap_view_slot() + 1
}

/// What the loop at console offset `offset` of program `hash` stores when a
/// lane of it is stopped by the iteration limit: the entry it stores to,
/// and the entry's dwords (the hash's halves, the offset, and the three
/// exclusive-ored with a mark, by which [`loop_report_read`] tells an entry
/// two programs wrote at once from a whole one).
pub fn loop_report_entry(hash: u64, offset: u32) -> (u32, [u32; 4]) {
    let (hi, lo) = ((hash >> 32) as u32, hash as u32);
    let entry = (lo ^ offset.wrapping_mul(0x9e37_79b1)) & (LOOP_REPORT_ENTRIES - 1);
    (entry, [hi, lo, offset, hi ^ lo ^ offset ^ LOOP_REPORT_MARK])
}

const LOOP_REPORT_MARK: u32 = 0x4c4f_4f50;

/// The program and loop offset of a loop report entry, if it is whole
/// ([`loop_report_entry`]).
pub fn loop_report_read(d: [u32; 4]) -> Option<(u64, u32)> {
    (d[3] == d[0] ^ d[1] ^ d[2] ^ LOOP_REPORT_MARK).then(|| (u64::from(d[0]) << 32 | u64::from(d[1]), d[2]))
}

/// Title memory by address (`resource::MEMORY`): console code reads and
/// writes through raw 40-bit addresses it takes from root constants,
/// descriptors and other memory (the ray-tracing structure builder and the
/// programs that walk its structures). The host keeps copies of the title
/// memory shaders use; a shader with such an access finds the copy by the
/// address:
///
/// - the root SRV `t<SLOT_MEMORY>` in [`ROOT_CBV_SPACE`] is a directory of
///   [`MEMORY_PAGES`] entries of two dwords, one per 64 KiB of title
///   address space: the number of the host copy holding that page (0: none
///   yet) and the page's byte offset in that copy;
/// - copy `n` is the raw buffer view at view-heap slot `base + n`, `base`
///   the user-data dword of kind [`USER_MEMORY_BASE`]; slot `base` itself
///   reads zeros and drops writes;
/// - the root UAV `u<SLOT_FAULTS>` takes the page numbers of accesses that
///   found no copy ([`MEMORY_FAULTS`] dwords, dword 0 a sink), which the
///   host reads afterwards to make those copies for the frames to come.
pub const SLOT_MEMORY: u8 = 254;
/// See [`SLOT_MEMORY`].
pub const SLOT_FAULTS: u8 = 253;
/// Entries of the [`SLOT_MEMORY`] directory: title addresses below 128 GiB.
pub const MEMORY_PAGES: u32 = 1 << 21;
/// Dwords of the [`SLOT_FAULTS`] buffer.
pub const MEMORY_FAULTS: u32 = 4096;
/// `RootType::Other` code of a user-data dword the host computes: the view
/// heap slot of the memory copies' views ([`SLOT_MEMORY`]).
pub const USER_MEMORY_BASE: u32 = 0x100;
/// `RootType::Other` code of a user-data dword the host computes: the low
/// 32 bits of the title address of the buffer view at dword `dword` of the
/// descriptor table of root parameter `slot`; [`USER_VIEW_ADDRESS`] + 1:
/// its bits from 32 up. (Console code reads the address out of a buffer
/// descriptor and uses it as a pointer.)
pub const USER_VIEW_ADDRESS: u32 = 0x101;
/// `RootType::Other` code of a user-data dword the host computes: the
/// bytes (0 to 15) by which the raw view the host binds for the root view
/// of root parameter `slot` begins before the title's address. A raw view
/// begins on 16 bytes of its host buffer; the console's root views begin
/// anywhere (the structure builder's counters sit at addresses ending in
/// 4 and c). The shader adds the dword to every byte offset through that
/// view. Asked for every root UAV, and for the root SRVs of programs with
/// a spilled user-data table.
pub const USER_VIEW_BIAS: u32 = 0x103;
/// `RootType::Other` code of a user-data dword the host sets: the number of
/// the first thread group in x. The console dispatches any number of groups
/// in one dimension; the host at most 65,535, so a larger dispatch runs in
/// parts, each with the groups before it here. Asked for by compute programs
/// that are told the x number alone (the one-dimensional ones).
pub const USER_GROUP_BASE: u32 = 0x104;
/// `RootType::Other` code of a user-data dword the host sets: the pixels of
/// a 2 x 2 quad the draw enables (the title's quad sample mask), bit
/// `(x & 1) | (y & 1) << 1` for the pixel at window position (x, y). Asked
/// for by the quad mask variant of a pixel program
/// (`super::translate_quad_masked`) and by the pixel stage a pipeline
/// without one gets in its variant (`super::quad_mask_ps`).
/// (`sites::USER_RTAS` takes 0x105 to 0x108.)
pub const USER_QUAD_MASK: u32 = 0x109;
/// `RootType::Other` code of a user-data dword the host sets to 0. On NVIDIA,
/// every other user-data read of a graphics stage adds it to its row
/// (`lower.rs` `user_at`, `user_zero_wanted`), so the
/// row is one the driver cannot know when it compiles the program: NVIDIA
/// drivers (seen on generations 20 to 50, drivers 566 to 621) return stale
/// values for some reads of root constants at a row the code names, in pixel
/// programs of mesh-shader pipelines (objects drawn black or flashing). The
/// same rows read at an unknown row are always right.
pub const USER_ZERO: u32 = 0x10a;

/// Live output/render height ratio for overhead cable coverage (f32 bits).
pub const USER_CABLE_AA_SCALE: u32 = 0x10d;

/// A user-data dword the host computes (`root` `Other`): the word of the
/// list of the view table at root parameter `slot` at entry `dword`, the
/// word the program would otherwise read from `t<SLOT_TABLES>`
/// (`CINDER_USER_TABLE_WORDS`, `lower.rs` `heap_index`). The host takes it from
/// the list it builds for the bind, so the program reads it from its root
/// constants instead of a buffer.
pub const USER_TABLE_WORD: u32 = 0x110;

/// `ShaderFlags` bits (metadata) and their `SFI0` feature bits.
pub(crate) mod flags {
    pub const RAW_BUFFERS: u64 = 1 << 4;
    pub const DOUBLES: u64 = 1 << 2;
    /// 16-bit types present, as native 16-bit operations (`OPT_NATIVE_F16`):
    /// LowPrecisionPresent (bit 5) and UseNativeLowPrecision (bit 23);
    /// `SFI0` Native16BitOps (0x40000).
    pub const NATIVE_16BIT: u64 = 1 << 5 | 1 << 23;
    /// ForceEarlyDepthStencil (no `SFI0` bit).
    pub const EARLY_DEPTH: u64 = 1 << 3;
    pub const STENCIL_REF: u64 = 1 << 11;
    pub const TYPED_UAV_LOADS: u64 = 1 << 13;
    pub const WAVE_OPS: u64 = 1 << 19;
    pub const BARYCENTRICS: u64 = 1 << 22;
    pub const INT64: u64 = 1 << 20;
    pub const ATOMIC_TYPED64: u64 = 1 << 27;
    pub const ATOMIC_HEAP64: u64 = 1 << 32;
    /// Inline ray queries (`crate::emit::sites`).
    pub const RAYTRACING_TIER_1_1: u64 = 1 << 25;
    /// Rasterizer-ordered views (`Shader::ordered_views`).
    pub const ROVS: u64 = 1 << 18;
    pub const RESOURCE_HEAP: u64 = 1 << 30;
    pub const SAMPLER_HEAP: u64 = 1 << 31;
}

pub(crate) struct Types {
    pub void: Ty,
    pub i1: Ty,
    pub i32: Ty,
    pub f32: Ty,
    pub handle: Ty,
    pub props: Ty,
    pub bind: Ty,
    pub cbuf_ret: Ty,
    pub res_ret: Ty,
}

/// What a mesh shader declares beyond its thread-group size.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Mesh {
    pub max_vertices: u32,
    pub max_primitives: u32,
    /// 1 lines, 2 triangles.
    pub topology: u8,
}

/// What a geometry shader declares: triangles in, triangle strips out on
/// stream 0, one instance.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Geometry {
    pub max_vertices: u32,
}

/// The null slot every host view heap keeps at its end (0: no limit). Shaders translated while
/// it is set read that slot for any view index at or past it. A read past a heap's end is
/// undefined: a host that caps its heap (NVIDIA at 1 000 000 views; a retail game's heap is
/// larger) hung its GPU (GPU-based validation: "descriptor heap index out of bounds"), and AMD
/// RDNA3 took a page fault and removed the device.
static VIEW_LIMIT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// See [`VIEW_LIMIT`]: `null_slot` is the last slot of the host's view heap, kept null.
pub fn set_view_heap_limit(null_slot: u32) {
    VIEW_LIMIT.store(null_slot, std::sync::atomic::Ordering::Relaxed);
}

/// See [`VIEW_LIMIT`]: the null slot shaders translated now clamp view indices to (0: none).
pub fn view_heap_limit() -> u32 {
    VIEW_LIMIT.load(std::sync::atomic::Ordering::Relaxed)
}

/// The end of the title's slots in the host's view heap, itself a null
/// slot (0: none). The host's own regions lie past it,
/// so an index a program computes into the heap (root type `ResourceHeap`)
/// is clamped to it; indices read from a table's list are not.
static TITLE_LIMIT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// See [`TITLE_LIMIT`].
pub fn set_view_title_limit(null_slot: u32) {
    TITLE_LIMIT.store(null_slot, std::sync::atomic::Ordering::Relaxed);
}

/// See [`TITLE_LIMIT`].
pub fn view_title_limit() -> u32 {
    TITLE_LIMIT.load(std::sync::atomic::Ordering::Relaxed)
}

pub(crate) struct Shader {
    pub m: Module,
    pub t: Types,
    pub pixel: bool,
    pub inputs: Vec<SigElement>,
    pub outputs: Vec<SigElement>,
    /// A mesh shader's per-primitive outputs.
    pub prims: Vec<SigElement>,
    /// A mesh shader (`threads` is its thread-group size).
    pub mesh: Option<Mesh>,
    /// A geometry shader (the rectangle stage, `rect.rs`); `pixel` is false.
    pub geometry: Option<Geometry>,
    /// Dwords of user data the shader reads (0: no user-data buffer).
    pub user_data: u32,
    /// Immediate samplers, bound as `s0..` in [`SAMPLER_SPACE`].
    pub samplers: u32,
    /// Bit n: immediate sampler n is a comparison sampler.
    pub cmp_samplers: u64,
    /// Root CBVs read, by root parameter index, with their handles.
    pub root_cbvs: Vec<(u8, V)>,
    /// Root SRVs (raw buffers) read, likewise.
    pub root_srvs: Vec<(u8, V)>,
    /// Root UAVs (raw buffers) read or written, likewise.
    pub root_uavs: Vec<(u8, V)>,
    pub flags: u64,
    /// Every UAV heap handle is rasterizer ordered (`by_hash::ORDERED_VIEWS`).
    pub ordered_views: bool,
    /// Pre-lowering eligibility for post-`optimise` Early-Z recovery (`flags::EARLY_DEPTH`).
    pub early_depth_recover_eligible: bool,
    pub rez_depth: bool,
    /// Every UAV globally coherent (`Lower`: a compute program that hands data between its
    /// threads through memory across group barriers).
    pub coherent_views: bool,
    /// Instruction id of the synthetic quad-mask prologue `dx.op.discard`, if emitted.
    pub quad_mask_discard: Option<u32>,
    /// A compute shader with this thread-group size.
    pub threads: Option<[u32; 3]>,
    /// The wave size a compute shader requires (`WaveSize`).
    pub wave_size: Option<u32>,
    /// Thread-group shared memory, in dwords.
    pub lds_dwords: u32,
    lds: Option<V>,
    main: V,
    pub entry: usize,
}

impl Shader {
    /// Whether a compute shader's thread group is declared as one row (see
    /// [`Shader::host_threads`]).
    pub fn flat_group(&self) -> bool {
        match (self.threads, self.wave_size, self.mesh) {
            (Some(t), Some(wave), None) => {
                wave != 0 && t[0] % wave != 0 && t.iter().product::<u32>() % wave == 0
            }
            _ => false,
        }
    }

    /// The thread group the DXIL declares: the console's, except that a
    /// compute shader requiring a wave size its group's width is not a
    /// multiple of (8x4 threads in waves of 32) declares the same threads
    /// in one row, and takes each thread's place in the console's group
    /// from its flat index.
    ///
    /// Such a shader takes a host wave to hold a wave-aligned run of the
    /// group's flat thread indices (`Lower::thread_id`). D3D12 drivers form
    /// waves that way. Vulkan promises full subgroups only to a compute
    /// shader whose group width is a multiple of the subgroup size, and
    /// vkd3d-proton asks for them only then (`state.c`: `cs_workgroup_size[0]
    /// % subgroup_size_alignment`); otherwise the lanes of a wave are the
    /// driver's choice, two threads can take the same place in the group,
    /// and the title's ray-tracing programs, which keep a stack per thread
    /// in shared memory, never finish (seen
    /// under Proton on an NVIDIA GPU: the submission stood on
    /// the card until the title's watchdog ended the run).
    pub fn host_threads(&self) -> Option<[u32; 3]> {
        let t = self.threads?;
        Some(if self.flat_group() { [t.iter().product(), 1, 1] } else { t })
    }

    pub fn new(pixel: bool) -> Self {
        let mut m = Module::default();
        let void = m.void();
        let i1 = m.int(1);
        let i8 = m.int(8);
        let i32 = m.int(32);
        let f32 = m.float();
        let i8p = m.ptr(i8);
        let handle = m.named_struct("dx.types.Handle", vec![i8p]);
        let props = m.named_struct("dx.types.ResourceProperties", vec![i32, i32]);
        let bind = m.named_struct("dx.types.ResBind", vec![i32, i32, i32, i8]);
        let cbuf_ret = m.named_struct("dx.types.CBufRet.i32", vec![i32, i32, i32, i32]);
        let res_ret = m.named_struct("dx.types.ResRet.f32", vec![f32, f32, f32, f32, i32]);
        let main_ty = m.func_ty(void, vec![]);
        m.ptr(main_ty);
        let main = m.function("main", main_ty, None, true);
        let entry = m.new_block();
        Shader {
            m,
            t: Types {
                void,
                i1,
                i32,
                f32,
                handle,
                props,
                bind,
                cbuf_ret,
                res_ret,
            },
            pixel,
            inputs: Vec::new(),
            outputs: Vec::new(),
            prims: Vec::new(),
            mesh: None,
            geometry: None,
            user_data: 0,
            samplers: 0,
            cmp_samplers: 0,
            root_cbvs: Vec::new(),
            root_srvs: Vec::new(),
            root_uavs: Vec::new(),
            flags: 0,
            ordered_views: false,
            early_depth_recover_eligible: false,
            rez_depth: false,
            coherent_views: false,
            quad_mask_discard: None,
            threads: None,
            wave_size: None,
            lds_dwords: 0,
            lds: None,
            main,
            entry,
        }
    }

    /// A compute shader written for waves of 64 lanes, rewritten for host waves of 32 whose
    /// threads each carry console lanes `n` and `n + 32` ([`super::bitcode`]'s lane pairs): it
    /// then requires waves of 32 and declares half the console's threads, in one row (a
    /// width that is a multiple of the wave size, so the host fills its waves). A group of
    /// several console waves gets one dword of group memory, from which its host waves take
    /// their console wave's number behind a group barrier of `mode` in the entry block.
    pub fn pair_lanes(&mut self, mode: u32) -> Result<(), &'static str> {
        let threads = self.threads.map(|t| t.iter().product::<u32>());
        let group = match (threads, self.wave_size, self.mesh) {
            (Some(g), Some(64), None) if g % 64 == 0 && self.lds_dwords == 0 && self.lds.is_none() => g,
            _ => return Err("lane pairs: not a compute program of whole 64-lane waves without group memory"),
        };
        let counter = if group > 64 {
            self.lds_dwords = 1;
            Some((self.lds(), 0, mode))
        } else {
            None
        };
        self.m.pair_lanes(counter)?;
        self.threads = Some([group / 2, 1, 1]);
        self.wave_size = Some(32);
        self.flags |= flags::WAVE_OPS;
        Ok(())
    }

    /// The thread-group shared memory: `[lds_dwords x i32]` in address
    /// space 3.
    pub fn lds(&mut self) -> V {
        if let Some(g) = self.lds {
            return g;
        }
        let arr = self.m.array(self.lds_dwords, self.t.i32);
        let g = self.m.global("lds", arr, 3);
        self.lds = Some(g);
        g
    }

    /// Calls `dx.op.<name>` (class and overload) with `opcode` and `args`.
    pub fn op(
        &mut self,
        block: usize,
        name: &str,
        attr: Attr,
        ret: Ty,
        opcode: u32,
        args: &[V],
    ) -> V {
        #[cfg(test)]
        record(|| name.to_owned());
        // An f16's bits widened to f32 (`legacyF16ToF32`) as a native `half`
        // extended (`fpext`) when `OPT_F16_WIDEN` is active, so the host
        // compiler sees the 16-bit value and can keep arithmetic in 16-bit.
        if opcode == 131
            && args.len() == 1
            && self.m.type_of(args[0]) == self.t.i32
            && super::f16_widen()
        {
            let (half, i16t) = (self.m.half(), self.m.int(16));
            let bits = self.m.cast(block, super::bitcode::Cast::Trunc, args[0], i16t);
            let h = self.m.cast(block, super::bitcode::Cast::Bitcast, bits, half);
            self.flags |= flags::NATIVE_16BIT;
            return self.m.cast(block, super::bitcode::Cast::FpExt, h, ret);
        }
        // A buffer offset or element index stays below 2 GiB of bytes.
        // Offsets the title computes from data wrap to near 2^32 (a record
        // before the first, `(x - 1) * stride`); the console reads zeros
        // there and so does a host that bounds the access, but NVIDIA's
        // card under vkd3d-proton adds such an offset to the buffer's
        // address without bounding it: an MMU fault on memory that is no
        // buffer's, a submission that never ends, and the title's watchdog
        // (its breadcrumbs named a different program every run; the base
        // project's pull requests 526 and 542 measured the same on an RTX
        // 5090). Clamped, the access is still past every host buffer, which
        // is bounded as before.
        let mut bounded_stack = [V::Const(0); 16];
        let bounded_heap: Vec<V>;
        let args = match opcode {
            // rawBufferLoad, rawBufferStore: bytes. bufferLoad, bufferStore:
            // elements of at most 16 bytes. atomicCompareExchange, atomicBinOp:
            // the first coordinate.
            139 | 140 | 68 | 69 | 79 | 78 => {
                let at = if opcode == 78 { 2 } else { 1 };
                let most = if matches!(opcode, 68 | 69) { 0x07ff_ffff } else { 0x7fff_ffc0 };
                let i32t = self.t.i32;
                if args.len() > at && self.m.type_of(args[at]) == i32t {
                    let last = self.m.i32(most);
                    let v = self.op(block, "binary.i32", Attr::ReadNone, i32t, 40, &[args[at], last]);
                    if args.len() <= bounded_stack.len() {
                        bounded_stack[..args.len()].copy_from_slice(args);
                        bounded_stack[at] = v;
                        &bounded_stack[..args.len()]
                    } else {
                        let mut all = args.to_vec();
                        all[at] = v;
                        bounded_heap = all;
                        &bounded_heap[..]
                    }
                } else {
                    args
                }
            }
            _ => args,
        };
        let f = if let Some(f) = self.m.existing_dx_op(name, ret, self.t.i32, args) {
            f
        } else {
            let mut params = Vec::with_capacity(1 + args.len());
            params.push(self.t.i32);
            params.extend(args.iter().map(|&a| self.m.type_of(a)));
            let fty = self.m.func_ty(ret, params);
            self.m.ptr(fty);
            self.m
                .function(&format!("dx.op.{name}"), fty, Some(attr), false)
        };
        let mut all = Vec::with_capacity(1 + args.len());
        all.push(self.m.i32(opcode));
        all.extend_from_slice(args);
        self.m.call(block, f, all)
    }

    /// The handle of the user-data constant buffer, made in the entry block.
    pub fn user_data_handle(&mut self) -> V {
        let bind = [
            self.m.i32(0),
            self.m.i32(0),
            self.m.i32(USER_DATA_SPACE),
            self.m.i8(2), // CBV
        ];
        let bind = self.m.aggregate(self.t.bind, &bind);
        let block = self.entry;
        let (i, f) = (self.m.i32(0), self.m.bool(false));
        let h = self.op(
            block,
            "createHandleFromBinding",
            Attr::ReadNone,
            self.t.handle,
            217,
            &[bind, i, f],
        );
        // The size is known in `finish`, which fixes this placeholder.
        self.annotate(block, h, 13, u32::MAX)
    }

    /// The handle of the root CBV of root parameter `slot`, made in the
    /// entry block.
    pub fn root_cbv_handle(&mut self, slot: u8) -> V {
        if let Some(&(_, h)) = self.root_cbvs.iter().find(|r| r.0 == slot) {
            return h;
        }
        let r = self.m.i32(u32::from(slot));
        let bind = [r, r, self.m.i32(ROOT_CBV_SPACE), self.m.i8(2)];
        let bind = self.m.aggregate(self.t.bind, &bind);
        let f = self.m.bool(false);
        let block = self.entry;
        let h = self.op(
            block,
            "createHandleFromBinding",
            Attr::ReadNone,
            self.t.handle,
            217,
            &[bind, r, f],
        );
        let h = self.annotate(block, h, 13, 65536);
        self.root_cbvs.push((slot, h));
        h
    }

    /// The handle of the root SRV (a raw buffer) of root parameter `slot`.
    pub fn root_srv_handle(&mut self, slot: u8) -> V {
        if let Some(&(_, h)) = self.root_srvs.iter().find(|r| r.0 == slot) {
            return h;
        }
        let r = self.m.i32(u32::from(slot));
        let bind = [r, r, self.m.i32(ROOT_CBV_SPACE), self.m.i8(0)];
        let bind = self.m.aggregate(self.t.bind, &bind);
        let f = self.m.bool(false);
        let block = self.entry;
        let h = self.op(
            block,
            "createHandleFromBinding",
            Attr::ReadNone,
            self.t.handle,
            217,
            &[bind, r, f],
        );
        let h = self.annotate(block, h, 11, 0);
        self.flags |= flags::RAW_BUFFERS;
        self.root_srvs.push((slot, h));
        h
    }

    /// The handle of the host ray-tracing structure `t<slot>` in [`ROOT_CBV_SPACE`]
    /// (`crate::emit::sites::SLOT_RTAS`), made in the entry block.
    pub fn rtas_handle(&mut self, slot: u8) -> V {
        if let Some(&(_, h)) = self.root_srvs.iter().find(|r| r.0 == slot) {
            return h;
        }
        let r = self.m.i32(u32::from(slot));
        let bind = [r, r, self.m.i32(ROOT_CBV_SPACE), self.m.i8(0)];
        let bind = self.m.aggregate(self.t.bind, &bind);
        let f = self.m.bool(false);
        let block = self.entry;
        let h = self.op(
            block,
            "createHandleFromBinding",
            Attr::ReadNone,
            self.t.handle,
            217,
            &[bind, r, f],
        );
        // (shape 16: a ray-tracing structure)
        let h = self.annotate(block, h, 16, 0);
        self.flags |= flags::RAW_BUFFERS | flags::RAYTRACING_TIER_1_1;
        self.root_srvs.push((slot, h));
        h
    }

    /// The handle of the root UAV (a raw buffer) of root parameter `slot`:
    /// `u<slot>` in [`ROOT_CBV_SPACE`].
    pub fn root_uav_handle(&mut self, slot: u8) -> V {
        if let Some(&(_, h)) = self.root_uavs.iter().find(|r| r.0 == slot) {
            return h;
        }
        let r = self.m.i32(u32::from(slot));
        let bind = [r, r, self.m.i32(ROOT_CBV_SPACE), self.m.i8(1)];
        let bind = self.m.aggregate(self.t.bind, &bind);
        let f = self.m.bool(false);
        let block = self.entry;
        let h = self.op(
            block,
            "createHandleFromBinding",
            Attr::ReadNone,
            self.t.handle,
            217,
            &[bind, r, f],
        );
        let h = self.annotate(block, h, 11 | 0x1000, 0);
        self.flags |= flags::RAW_BUFFERS;
        self.root_uavs.push((slot, h));
        h
    }

    /// The handle of immediate sampler `n` (a comparison sampler when its
    /// bit in `cmp_samplers` is set).
    pub fn sampler_handle(&mut self, block: usize, n: u32) -> V {
        let bind = [
            self.m.i32(n),
            self.m.i32(n),
            self.m.i32(SAMPLER_SPACE),
            self.m.i8(3), // sampler
        ];
        let bind = self.m.aggregate(self.t.bind, &bind);
        let (i, f) = (self.m.i32(n), self.m.bool(false));
        let h = self.op(
            block,
            "createHandleFromBinding",
            Attr::ReadNone,
            self.t.handle,
            217,
            &[bind, i, f],
        );
        let cmp = if self.cmp_samplers >> n & 1 != 0 {
            0x8000
        } else {
            0
        };
        self.annotate(block, h, 14 | cmp, 0)
    }

    pub fn annotate(&mut self, block: usize, h: V, props0: u32, props1: u32) -> V {
        #[cfg(test)]
        record(|| format!("handle {props0:#x} {props1:#x}"));
        let p = [self.m.i32(props0), self.m.i32(props1)];
        let p = self.m.aggregate(self.t.props, &p);
        self.op(
            block,
            "annotateHandle",
            Attr::ReadNone,
            self.t.handle,
            216,
            &[h, p],
        )
    }

    /// A descriptor heap handle, annotated with `props`; `nonuniform` when
    /// the index may differ between lanes (`NonUniformResourceIndex`).
    pub fn heap_handle(
        &mut self,
        block: usize,
        index: V,
        sampler: bool,
        nonuniform: bool,
        props: (u32, u32),
    ) -> V {
        self.heap_handle_with_first_lane(
            block,
            index,
            sampler,
            nonuniform,
            props,
            super::lower::heap_first_lane_enabled(),
        )
    }

    fn heap_handle_with_first_lane(
        &mut self,
        block: usize,
        index: V,
        sampler: bool,
        nonuniform: bool,
        props: (u32, u32),
        first_lane: bool,
    ) -> V {
        // On Windows AMD (`amdxc64.dll`, RDNA 2/3/4 — #151, #636): table-backed
        // descriptor indices come from `rawBufferLoad` (VGPR). Scalarizing a
        // non-constant, uniform pixel-shader index ahead of the clamp keeps the
        // handle load scalar and prevents out-of-bounds view-heap page faults.
        // Limited to pixel shaders so compute shaders keep per-lane values intact
        // (iceboerg00/larp-amd `5d7f95f`).
        let nonuniform = nonuniform::for_index(index, nonuniform);
        let index = if first_lane
            && self.pixel
            && !nonuniform
            && !matches!(index, V::Const(_))
            && !super::lower::in_lane_pairs()
        {
            self.flags |= flags::WAVE_OPS;
            self.op(block, "waveReadLaneFirst.i32", Attr::NoUnwind, self.t.i32, 118, &[index])
        } else {
            index
        };
        // a view index past the host heap (`set_view_heap_limit`) reads its null slot instead
        let limit = VIEW_LIMIT.load(std::sync::atomic::Ordering::Relaxed);
        // (as `dx.op.binary` UMin: a compare and select emitted here made the bitcode invalid)
        let index = if !sampler && limit != 0 {
            let null = self.m.i32(limit);
            let i32t = self.t.i32;
            let v = self.op(block, "binary.i32", Attr::ReadNone, i32t, 40, &[index, null]);
            v
        } else if sampler {
            // A sampler heap has at most 2,048 samplers on any host: an
            // index past that (a number read from memory the host has not
            // got yet) stays inside the largest heap there is.
            // shortcut: not the bound heap's own count, which a title
            // heap smaller than 2,048 would need.
            let last = self.m.i32(2047);
            let i32t = self.t.i32;
            let v = self.op(block, "binary.i32", Attr::ReadNone, i32t, 40, &[index, last]);
            v
        } else {
            index
        };
        self.flags |= if sampler {
            flags::SAMPLER_HEAP
        } else {
            flags::RESOURCE_HEAP
        };
        #[cfg(test)]
        HEAP_HANDLES.with(|h| h.borrow_mut().push((sampler, nonuniform)));
        let (s, n) = (self.m.bool(sampler), self.m.bool(nonuniform));
        let h = self.op(
            block,
            "createHandleFromHeap",
            Attr::ReadNone,
            self.t.handle,
            218,
            &[index, s, n],
        );
        // a UAV (bit 12) of a program of ordered views: rasterizer ordered (bit 13)
        let props0 = if self.ordered_views && props.0 & 0x1000 != 0 {
            self.flags |= flags::ROVS;
            props.0 | 0x2000
        } else {
            props.0
        };
        // (bit 14: globally coherent)
        let props0 = if self.coherent_views && props0 & 0x1000 != 0 { props0 | 0x4000 } else { props0 };
        self.annotate(block, h, props0, props.1)
    }

    /// Stores, in `block`, the loop report's entry of the loop at console
    /// offset `offset` of program `hash` ([`loop_report_entry`]) through the
    /// view at [`loop_report_slot`]. Every lane that gets here stores the
    /// same dwords.
    pub fn report_loop(&mut self, block: usize, hash: u64, offset: u32) {
        let (entry, d) = loop_report_entry(hash, offset);
        let slot = self.m.i32(loop_report_slot());
        let (s, n) = (self.m.bool(false), self.m.bool(false));
        let h = self.op(block, "createHandleFromHeap", Attr::ReadNone, self.t.handle, 218, &[slot, s, n]);
        // (a raw buffer, writable)
        let h = self.annotate(block, h, 11 | 0x1000, 0);
        self.flags |= flags::RESOURCE_HEAP | flags::RAW_BUFFERS;
        let at = self.m.i32(entry * 16);
        let undef = self.m.undef(self.t.i32);
        let [d0, d1, d2, d3] = d.map(|x| self.m.i32(x));
        let (all, align) = (self.m.i8(15), self.m.i32(4));
        let void = self.t.void;
        self.op(block, "rawBufferStore.i32", Attr::NoUnwind, void, 140, &[h, at, undef, d0, d1, d2, d3, all, align]);
    }

    /// Kills the pixel in `block` when its bit of `mask` (a [`USER_QUAD_MASK`]
    /// dword) is clear: bit `(x & 1) | (y & 1) << 1` of its window position,
    /// read from input element `position` (`SV_Position`, the pixel's
    /// centre). A killed pixel goes on as a helper of its quad: it writes no
    /// target, no depth or stencil and stores nothing.
    pub fn kill_by_quad_mask(&mut self, block: usize, position: usize, mask: V) {
        use super::bitcode::{Bin, Cast, pred};
        self.inputs[position].usage |= 0b11;
        let one = self.m.i32(1);
        let parity = |s: &mut Self, col: u8| {
            let args = [s.m.i32(position as u32), s.m.i32(0), s.m.i8(col), s.m.undef(s.t.i32)];
            let f = s.op(block, "loadInput.f32", Attr::ReadNone, s.t.f32, 4, &args);
            let i = s.m.cast(block, Cast::FpToUi, f, s.t.i32);
            s.m.bin(block, Bin::And, i, one)
        };
        let x = parity(self, 0);
        let y = parity(self, 1);
        let y = self.m.bin(block, Bin::Shl, y, one);
        let bit = self.m.bin(block, Bin::Or, x, y);
        let shifted = self.m.bin(block, Bin::LShr, mask, bit);
        let keep = self.m.bin(block, Bin::And, shifted, one);
        let zero = self.m.i32(0);
        let kill = self.m.cmp(block, pred::EQ, keep, zero);
        let inst = self.op(block, "discard", Attr::NoUnwind, self.t.void, 82, &[kill]);
        if let V::Inst(id) = inst {
            self.quad_mask_discard = Some(id);
        }
    }

    /// Declare the raster position only when the program did not already request it.
    pub(super) fn position_input(&mut self) -> usize {
        self.inputs.iter().position(|e| e.kind == 3).unwrap_or_else(|| {
            let row = self.inputs.iter().filter_map(|e| e.row).map(|r| r + 1).max().unwrap_or(0);
            self.inputs.push(SigElement {
                name: "SV_Position".into(), index: 0, kind: 3, comp: 9, interp: 4,
                row: Some(row), col: 0, cols: 4, usage: 0, half: false,
            });
            self.inputs.len() - 1
        })
    }

    /// Report raster depth once in the entry block, which dominates every
    /// return. Killed pixels cannot commit the depth or any color output.
    fn export_raster_depth(&mut self) {
        if !self.m.has_live_discard() {
            return;
        }
        let position = self.position_input();
        self.inputs[position].usage |= 4;
        let output = self.outputs.len();
        self.outputs.push(SigElement {
            name: "SV_Depth".into(), index: 0, kind: 17, comp: 9, interp: 0,
            row: None, col: 0, cols: 1, usage: 1, half: false,
        });
        let zero = self.m.i32(0);
        let args = [self.m.i32(position as u32), zero, self.m.i8(2), self.m.undef(self.t.i32)];
        let z = self.op(self.entry, "loadInput.f32", Attr::ReadNone, self.t.f32, 4, &args);
        let args = [self.m.i32(output as u32), zero, self.m.i8(0), z];
        self.op(self.entry, "storeOutput.f32", Attr::NoUnwind, self.t.void, 5, &args);
    }

    fn apply_early_depth_recovery(&mut self) {
        // Recover ForceEarlyDepthStencil only after lowering and `optimise`,
        // verifying the actual emitted DXIL contains no discards (raw or
        // synthesized), UAV stores, atomics, ray queries, ROVs, or depth/
        // stencil/coverage exports.
        if self.early_depth_recover_eligible
            && self.pixel
            && !self.outputs.iter().any(|o| matches!(o.kind, 14 | 17 | 18 | 19 | 20))
            && dxil_safe_for_early_depth(&self.m, self.flags, self.root_uavs.is_empty())
        {
            self.flags |= flags::EARLY_DEPTH;
        }
    }

    /// The finished container.
    pub fn finish(self) -> Vec<u8> {
        self.finish_with_options(super::shader_opt(), super::mesh_outputs_once(), super::row_groups())
    }

    pub(super) fn finish_with_options(mut self, options: u32, once: bool, rows: bool) -> Vec<u8> {
        let ud_size = (self.user_data * 4).next_multiple_of(16);
        self.fix_user_data_size(ud_size);
        // The clean-up, before anything is declared about the code: a
        // feature whose last use it removed must not be declared (the
        // validator compares the flags with what the code uses).
        let fast_fp = super::fast_fp();
        self.m.set_fast_fp(fast_fp, super::amd_strict_fp());
        if fast_fp {
            let strict_outputs: Vec<u32> = self
                .outputs
                .iter()
                .enumerate()
                .filter_map(|(id, o)| {
                    matches!(o.kind, 3 | 4 | 5 | 17 | 18 | 19).then_some(id as u32)
                })
                .collect();
            self.m.set_strict_outputs(strict_outputs);
        }
        if once && self.mesh.is_some() && let Some([threads, 1, 1]) = self.threads {
            self.m.write_mesh_outputs_once(threads);
        }
        let passes = options & super::bitcode::opt::MODULE;
        if passes != 0 {
            self.m.set_keep_non_uniform(nonuniform::protect_marks());
            if options & super::OPT_PLACE_VALUES != 0
                && self.threads.is_some()
                && self.mesh.is_none()
                && self.geometry.is_none()
                && !self.pixel
            {
                self.m.local_lane_masks = super::by_hash::local_lane_masks();
                self.m.place_shared = !self.m.local_lane_masks
                    && super::by_hash::placement_auto(super::by_hash::current_hash());
            }
            self.m.optimise(passes);
            let used = self.m.usage();
            for (flag, used) in [
                (flags::WAVE_OPS, used.wave_ops),
                (flags::INT64, used.int64),
                (flags::TYPED_UAV_LOADS, used.typed_uav_loads),
                (flags::RESOURCE_HEAP, used.heap_views),
                (flags::SAMPLER_HEAP, used.heap_samplers),
                (flags::ATOMIC_TYPED64 | flags::ATOMIC_HEAP64, used.atomic64),
                (flags::NATIVE_16BIT, used.native_16bit),
            ] {
                if !used {
                    self.flags &= !flag;
                }
            }
            self.m.set_native_16bit(self.flags & flags::NATIVE_16BIT != 0);
        }
        if rows && !self.pixel && self.geometry.is_none()
            && let (Some(threads), None, None) = (self.threads, self.wave_size, self.mesh)
            && self.m.one_row(threads)
        {
            self.m.drop_unused_functions();
            self.threads = Some([threads.iter().product(), 1, 1]);
        }
        // NoDrop removes the dither kill. Never reintroduce a depth output
        // for the suppressed path (the mixed alpha program is not re-Z).
        if self.rez_depth
            && super::by_hash::current_lowering().lod_crossfade != super::by_hash::LodCrossfadeMode::NoDrop
        {
            self.export_raster_depth();
        }
        let mut resources = None;
        let mut bindings = Vec::new();
        let i32c = |s: &mut Self, v: u32| {
            let c = s.m.i32(v);
            s.m.md_value(c)
        };
        if self.user_data > 0
            || self.samplers > 0
            || !self.root_cbvs.is_empty()
            || !self.root_srvs.is_empty()
            || !self.root_uavs.is_empty()
        {
            let empty = self.m.md_str("");
            let mut cbvs = None;
            let mut cbv_list = Vec::new();
            if self.user_data > 0 {
                let arr = self.m.array(self.user_data.next_multiple_of(4), self.t.i32);
                let ty = self.m.named_struct("UserData", vec![arr]);
                let p = self.m.ptr(ty);
                let u = self.m.undef(p);
                let ops = vec![
                    Some(i32c(&mut self, 0)),
                    Some(self.m.md_value(u)),
                    Some(empty),
                    Some(i32c(&mut self, USER_DATA_SPACE)),
                    Some(i32c(&mut self, 0)),
                    Some(i32c(&mut self, 1)),
                    Some(i32c(&mut self, ud_size)),
                    None,
                ];
                cbv_list.push(Some(self.m.md_node(ops)));
                bindings.push(Binding {
                    kind: 2,
                    space: USER_DATA_SPACE,
                    register: 0,
                    dxil_kind: 13,
                });
            }
            let blob = self.m.array(16384, self.t.i32);
            let ty = self.m.named_struct("RootCbv", vec![blob]);
            let p = self.m.ptr(ty);
            let u = self.m.undef(p);
            for (slot, _) in self.root_cbvs.clone() {
                let ops = vec![
                    Some(i32c(&mut self, cbv_list.len() as u32)),
                    Some(self.m.md_value(u)),
                    Some(empty),
                    Some(i32c(&mut self, ROOT_CBV_SPACE)),
                    Some(i32c(&mut self, u32::from(slot))),
                    Some(i32c(&mut self, 1)),
                    Some(i32c(&mut self, 65536)),
                    None,
                ];
                cbv_list.push(Some(self.m.md_node(ops)));
                bindings.push(Binding {
                    kind: 2,
                    space: ROOT_CBV_SPACE,
                    register: u32::from(slot),
                    dxil_kind: 13,
                });
            }
            if !cbv_list.is_empty() {
                cbvs = Some(self.m.md_node(cbv_list));
            }
            let mut srvs = None;
            if !self.root_srvs.is_empty() {
                let ty = self
                    .m
                    .named_struct("struct.ByteAddressBuffer", vec![self.t.i32]);
                let p = self.m.ptr(ty);
                let u = self.m.undef(p);
                let mut list = Vec::new();
                for (n, (slot, _)) in self.root_srvs.clone().into_iter().enumerate() {
                    // A host ray-tracing structure (`crate::emit::sites`): shape 16, its element
                    // type (tag 0) i32 (4), as the HLSL compiler declares one.
                    let rtas = super::sites::is_rtas_slot(slot);
                    let (u, shape, extra) = if rtas {
                        let ty = self.m.named_struct("struct.RaytracingAccelerationStructure", vec![self.t.i32]);
                        let p = self.m.ptr(ty);
                        let extra = vec![Some(i32c(&mut self, 0)), Some(i32c(&mut self, 4))];
                        (self.m.undef(p), 16, Some(self.m.md_node(extra)))
                    } else {
                        (u, 11, None)
                    };
                    let ops = vec![
                        Some(i32c(&mut self, n as u32)),
                        Some(self.m.md_value(u)),
                        Some(empty),
                        Some(i32c(&mut self, ROOT_CBV_SPACE)),
                        Some(i32c(&mut self, u32::from(slot))),
                        Some(i32c(&mut self, 1)),
                        Some(i32c(&mut self, shape)),
                        Some(i32c(&mut self, 0)),
                        extra,
                    ];
                    list.push(Some(self.m.md_node(ops)));
                    bindings.push(Binding {
                        kind: 4,
                        space: ROOT_CBV_SPACE,
                        register: u32::from(slot),
                        dxil_kind: shape,
                    });
                }
                srvs = Some(self.m.md_node(list));
            }
            let mut uavs = None;
            if !self.root_uavs.is_empty() {
                let ty = self
                    .m
                    .named_struct("struct.RWByteAddressBuffer", vec![self.t.i32]);
                let p = self.m.ptr(ty);
                let u = self.m.undef(p);
                let no = self.m.bool(false);
                let no = self.m.md_value(no);
                let mut list = Vec::new();
                for (n, (slot, _)) in self.root_uavs.clone().into_iter().enumerate() {
                    // Id, variable, name, space, lower bound, range size,
                    // shape (11: raw buffer), globally coherent, counter,
                    // rasterizer ordered, no extra properties.
                    let ops = vec![
                        Some(i32c(&mut self, n as u32)),
                        Some(self.m.md_value(u)),
                        Some(empty),
                        Some(i32c(&mut self, ROOT_CBV_SPACE)),
                        Some(i32c(&mut self, u32::from(slot))),
                        Some(i32c(&mut self, 1)),
                        Some(i32c(&mut self, 11)),
                        Some(no),
                        Some(no),
                        Some(no),
                        None,
                    ];
                    list.push(Some(self.m.md_node(ops)));
                    bindings.push(Binding {
                        kind: 7,
                        space: ROOT_CBV_SPACE,
                        register: u32::from(slot),
                        dxil_kind: 11,
                    });
                }
                uavs = Some(self.m.md_node(list));
            }
            let mut samplers = None;
            if self.samplers > 0 {
                let ty = self.m.named_struct("struct.SamplerState", vec![self.t.i32]);
                let p = self.m.ptr(ty);
                let u = self.m.undef(p);
                let mut list = Vec::new();
                for n in 0..self.samplers {
                    let kind = (self.cmp_samplers >> n & 1) as u32;
                    let ops = vec![
                        Some(i32c(&mut self, n)),
                        Some(self.m.md_value(u)),
                        Some(empty),
                        Some(i32c(&mut self, SAMPLER_SPACE)),
                        Some(i32c(&mut self, n)),
                        Some(i32c(&mut self, 1)),
                        // Sampler kind: 1 comparison.
                        Some(i32c(&mut self, kind)),
                        None,
                    ];
                    list.push(Some(self.m.md_node(ops)));
                    bindings.push(Binding {
                        kind: 1,
                        space: SAMPLER_SPACE,
                        register: n,
                        dxil_kind: 14,
                    });
                }
                samplers = Some(self.m.md_node(list));
            }
            resources = Some(self.m.md_node(vec![srvs, uavs, cbvs, samplers]));
            // PSV0 lists them as the module does: CBVs, samplers, SRVs, UAVs.
            bindings.sort_by_key(|b| match b.kind {
                2 => 0,
                1 => 1,
                7 => 3,
                _ => 2,
            });
        }
        if let Some(r) = resources {
            self.m.named_md("dx.resources", vec![r]);
        }

        let graphics = self.threads.is_none() || self.mesh.is_some();
        if graphics {
            // shortcut: every output is declared to depend on every input; the
            // exact sets need a dependence pass. Drivers read this state.
            let scalars = |els: &[SigElement]| {
                els.iter()
                    .filter_map(|e| e.row.map(|r| r * 4 + u32::from(e.col + e.cols)))
                    .max()
                    .unwrap_or(0)
            };
            let (ni, no) = (scalars(&self.inputs), scalars(&self.outputs));
            let mut view = vec![ni, no];
            // Mesh shaders have no inputs: then the primitive outputs' count.
            if self.mesh.is_some() {
                view.push(scalars(&self.prims));
            }
            for _ in 0..ni {
                for k in 0..no.div_ceil(32) {
                    let bits = (no - 32 * k).min(32);
                    view.push(if bits == 32 {
                        u32::MAX
                    } else {
                        (1 << bits) - 1
                    });
                }
            }
            // A geometry shader lists four streams: the other three have
            // no outputs.
            if self.geometry.is_some() {
                view.extend([0, 0, 0]);
            }
            let arr = self.m.array(view.len() as u32, self.t.i32);
            let elems: Vec<V> = view.iter().map(|&v| self.m.i32(v)).collect();
            let arr = self.m.aggregate(arr, &elems);
            let arr = self.m.md_value(arr);
            let view_node = self.m.md_node(vec![Some(arr)]);
            self.m.named_md("dx.viewIdState", vec![view_node]);
        }

        let sigs = if graphics {
            let ins = self.signature_md(self.inputs.clone());
            let outs = self.signature_md(self.outputs.clone());
            let prims = self.signature_md(self.prims.clone());
            Some(self.m.md_node(vec![ins, outs, prims]))
        } else {
            None
        };
        // A pixel shader with an SV_StencilRef output (as DXC collects it).
        if self.pixel && self.outputs.iter().any(|o| o.kind == 20) {
            self.flags |= flags::STENCIL_REF;
        }
        self.apply_early_depth_recovery();
        // Entry properties: shader flags (tag 0), geometry state (1),
        // thread-group size (4), wave size (11).
        let mut props = Vec::new();
        if self.flags != 0 {
            props.push(i32c(&mut self, 0));
            let i64t = self.m.int(64);
            let f = self.m.int_const(i64t, self.flags as i64);
            props.push(self.m.md_value(f));
        }
        if let Some(g) = self.geometry {
            // Input primitive (3: triangles), maximum vertices, stream
            // mask, output topology (5: triangle strips), instances.
            props.push(i32c(&mut self, 1));
            let state = [3, g.max_vertices, 1, 5, 1].map(|n| Some(i32c(&mut self, n)));
            props.push(self.m.md_node(state.to_vec()));
        }
        if let Some(threads) = self.host_threads() {
            let t = threads.map(|n| Some(i32c(&mut self, n)));
            let t = self.m.md_node(t.to_vec());
            match self.mesh {
                // Mesh state (tag 9): threads, maximum vertices and
                // primitives, topology, payload bytes.
                Some(mesh) => {
                    props.push(i32c(&mut self, 9));
                    let state = [
                        mesh.max_vertices,
                        mesh.max_primitives,
                        mesh.topology.into(),
                        0,
                    ]
                    .map(|n| Some(i32c(&mut self, n)));
                    let mut node = vec![Some(t)];
                    node.extend(state);
                    props.push(self.m.md_node(node));
                }
                None => {
                    props.push(i32c(&mut self, 4));
                    props.push(t);
                }
            }
        }
        if let Some(n) = self.wave_size {
            props.push(i32c(&mut self, 11));
            let n = Some(i32c(&mut self, n));
            props.push(self.m.md_node(vec![n]));
        }
        let props =
            (!props.is_empty()).then(|| self.m.md_node(props.into_iter().map(Some).collect()));
        let main = self.m.md_value(self.main);
        let name = self.m.md_str("main");
        let entry = self
            .m
            .md_node(vec![Some(main), Some(name), sigs, resources, props]);

        let ident = self.m.md_str(DXIL_PRODUCER_IDENT);
        let ident = self.m.md_node(vec![Some(ident)]);
        self.m.named_md("llvm.ident", vec![ident]);
        let one = i32c(&mut self, 1);
        let six = i32c(&mut self, 6);
        let version = self.m.md_node(vec![Some(one), Some(six)]);
        self.m.named_md("dx.version", vec![version]);
        self.m.named_md("dx.valver", vec![version]);
        // Program kinds: 0 pixel, 1 vertex, 2 geometry, 5 compute, 13 mesh.
        let (name, kind) = match (self.threads, self.pixel) {
            _ if self.mesh.is_some() => ("ms", 13u32),
            _ if self.geometry.is_some() => ("gs", 2),
            (Some(_), _) => ("cs", 5u32),
            (None, true) => ("ps", 0),
            (None, false) => ("vs", 1),
        };
        let name = self.m.md_str(name);
        let sm = self.m.md_node(vec![Some(name), Some(six), Some(six)]);
        self.m.named_md("dx.shaderModel", vec![sm]);
        self.m.named_md("dx.entryPoints", vec![entry]);

        // (`CINDER_JOIN_EDGES`: one exit block for a loop whose exits all lead
        // to one join, as DXC writes them; before the latches are made one)
        if super::join_edges() {
            self.m.skip_empty_edges();
        }
        if super::loop_tails_enabled() {
            self.m.duplicate_loop_tails();
        }
        // dxil-spirv's structurizer (vkd3d-proton v3.1-83 and later) takes
        // the module as the lowering made it, once every loop has one latch.
        let lod = super::by_hash::current_lowering();
        if kind == 0 {
            match lod.lod_crossfade {
                super::by_hash::LodCrossfadeMode::NoDrop => {
                    let sv_pos_id = self.inputs.iter().position(|e| e.kind == 3).map(|i| i as u32);
                    self.m.suppress_lod_crossfade_discards(
                        sv_pos_id,
                        lod.lod_crossfade_preserve_alpha,
                        self.quad_mask_discard,
                    );
                    if super::defer_pixel_discards() {
                        self.m.unify_pixel_discards();
                    }
                }
                super::by_hash::LodCrossfadeMode::Dissolve => {
                    self.m.dissolve_pixel_discards();
                }
                super::by_hash::LodCrossfadeMode::Off => {
                    if super::defer_pixel_discards() {
                        self.m.unify_pixel_discards();
                    }
                }
            }
        }
        self.m.single_latches();
        let bitcode = self.m.write();
        let mut dxil = Vec::with_capacity(24 + bitcode.len());
        dxil.extend((kind << 16 | 0x66).to_le_bytes());
        dxil.extend((((24 + bitcode.len()) / 4) as u32).to_le_bytes());
        dxil.extend(b"DXIL");
        dxil.extend(0x106u32.to_le_bytes());
        dxil.extend(16u32.to_le_bytes());
        dxil.extend((bitcode.len() as u32).to_le_bytes());
        dxil.extend(&bitcode);

        let mut features = 0u64;
        if self.flags & flags::DOUBLES != 0 {
            features |= 0x1;
        }
        if self.flags & flags::STENCIL_REF != 0 {
            features |= 0x200;
        }
        if self.flags & flags::TYPED_UAV_LOADS != 0 {
            features |= 0x800;
        }
        if self.flags & flags::ROVS != 0 {
            features |= 0x1000;
        }
        if self.flags & flags::WAVE_OPS != 0 {
            features |= 0x4000;
        }
        if self.flags & flags::INT64 != 0 {
            features |= 0x8000;
        }
        if self.flags & flags::BARYCENTRICS != 0 {
            features |= 0x2_0000;
        }
        if self.flags & flags::RESOURCE_HEAP != 0 {
            features |= 0x200_0000;
        }
        if self.flags & flags::SAMPLER_HEAP != 0 {
            features |= 0x400_0000;
        }
        if self.flags & flags::ATOMIC_TYPED64 != 0 {
            features |= 0x40_0000;
        }
        if self.flags & flags::ATOMIC_HEAP64 != 0 {
            features |= 0x1000_0000;
        }
        if self.flags & flags::RAYTRACING_TIER_1_1 != 0 {
            features |= 0x10_0000;
        }
        if self.flags & flags::NATIVE_16BIT != 0 {
            features |= 0x4_0000;
        }
        let sfi0 = features.to_le_bytes();
        let isg1 = container::signature(&self.inputs, true);
        let osg1 = container::signature(&self.outputs, false);
        let flag = if self.pixel {
            self.outputs.iter().any(|o| (17..=19).contains(&o.kind))
        } else {
            self.outputs.iter().any(|o| o.kind == 3)
        };
        let psv0 = container::psv(&Psv {
            stage: kind as u8,
            flag: flag && self.threads.is_none(),
            inputs: &self.inputs,
            outputs: &self.outputs,
            prims: &self.prims,
            mesh: self.mesh.map(|m| (m, self.lds_dwords * 4)),
            geometry: self.geometry.map(|g| g.max_vertices),
            bindings: &bindings,
            threads: self.host_threads().unwrap_or_default(),
            wave_size: self.wave_size,
        });
        let hash = [0u8; 20];
        let psg1 = container::signature(&self.prims, false);
        let mut parts: Vec<(&[u8; 4], &[u8])> =
            vec![(b"SFI0", &sfi0), (b"ISG1", &isg1), (b"OSG1", &osg1)];
        if self.mesh.is_some() {
            parts.push((b"PSG1", &psg1));
        }
        parts.extend([(b"PSV0", &psv0[..]), (b"HASH", &hash), (b"DXIL", &dxil)]);
        container::build(&parts)
    }

    /// The user-data buffer's annotation carries its size, known only now.
    fn fix_user_data_size(&mut self, size: u32) {
        let old = [self.m.i32(13), self.m.i32(u32::MAX)];
        let old = self.m.aggregate(self.t.props, &old);
        let new = [self.m.i32(13), self.m.i32(size)];
        let new = self.m.aggregate(self.t.props, &new);
        self.m.replace_const(old, new);
    }

    fn signature_md(&mut self, elements: Vec<SigElement>) -> Option<Md> {
        if elements.is_empty() {
            return None;
        }
        let mut list = Vec::new();
        for (id, e) in elements.iter().enumerate() {
            let c32 = |s: &mut Self, v: u32| {
                let c = s.m.i32(v);
                Some(s.m.md_value(c))
            };
            let c8 = |s: &mut Self, v: u8| {
                let c = s.m.i8(v);
                Some(s.m.md_value(c))
            };
            let idx = c32(self, e.index);
            let indices = Some(self.m.md_node(vec![idx]));
            let usage = if e.usage != 0 {
                let (tag, mask) = (c32(self, 3), c32(self, u32::from(e.usage)));
                Some(self.m.md_node(vec![tag, mask]))
            } else {
                None
            };
            let ops = vec![
                c32(self, id as u32),
                Some(self.m.md_str(&e.name)),
                c8(self, e.comp),
                c8(self, e.kind),
                indices,
                c8(self, e.interp),
                c32(self, 1),
                c8(self, e.cols),
                c32(self, e.row.unwrap_or(u32::MAX)),
                c8(self, if e.row.is_some() { e.col } else { u8::MAX }),
                usage,
            ];
            list.push(Some(self.m.md_node(ops)));
        }
        Some(self.m.md_node(list))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emit::lower::{heap_first_lane_for, with_lane_pairs};

    /// Pure decision table for `CINDER_HEAP_FIRST_LANE`: on by default on Windows
    /// AMD only, off on NVIDIA and under Wine, and explicitly overrideable.
    #[test]
    fn heap_first_lane_decision_table() {
        let cases = [
            // (is_amd, on_wine, env_override, expected)
            (true, false, None, true),
            (true, true, None, false),
            (false, false, None, false),
            (false, true, None, false),
            (true, false, Some(""), true),
            (true, false, Some("  "), true),
            (true, false, Some("0"), false),
            (true, false, Some(" 0 "), false),
            (true, true, Some("1"), true),
            (false, false, Some("1"), true),
            (false, true, Some(" 1 "), true),
            (false, false, Some("0"), false),
        ];
        for (is_amd, on_wine, override_val, expected) in cases {
            assert_eq!(
                heap_first_lane_for(is_amd, on_wine, override_val),
                expected,
                "is_amd={is_amd} on_wine={on_wine} override={override_val:?}"
            );
        }
    }

    /// `heap_handle_with_first_lane` scalarizes non-constant, uniform
    /// pixel-shader heap indices with `WAVE_OPS` when enabled, while leaving
    /// disabled, non-pixel, non-uniform, constant, and lane-paired calls alone.
    /// Does not touch process-global `HOST_IS_AMD` or environment variables.
    #[test]
    fn heap_handle_first_lane_pixel_only() {
        // 1. Enabled + pixel + dynamic + uniform -> sets WAVE_OPS.
        let mut ps = Shader::new(true);
        let entry = ps.entry;
        let zero = ps.m.i32(0);
        let dyn_idx = ps.op(entry, "threadId.i32", Attr::ReadNone, ps.t.i32, 93, &[zero]);
        ps.heap_handle_with_first_lane(entry, dyn_idx, false, false, (11, 0), true);
        assert_ne!(ps.flags & flags::WAVE_OPS, 0);

        // 2. Disabled + pixel + dynamic + uniform -> never sets WAVE_OPS.
        let mut ps_off = Shader::new(true);
        let entry = ps_off.entry;
        let zero = ps_off.m.i32(0);
        let dyn_idx = ps_off.op(entry, "threadId.i32", Attr::ReadNone, ps_off.t.i32, 93, &[zero]);
        ps_off.heap_handle_with_first_lane(entry, dyn_idx, false, false, (11, 0), false);
        assert_eq!(ps_off.flags & flags::WAVE_OPS, 0);

        // 3. Enabled + pixel + non-uniform -> never sets WAVE_OPS.
        let mut ps_nu = Shader::new(true);
        let entry = ps_nu.entry;
        let zero = ps_nu.m.i32(0);
        let dyn_idx = ps_nu.op(entry, "threadId.i32", Attr::ReadNone, ps_nu.t.i32, 93, &[zero]);
        ps_nu.heap_handle_with_first_lane(entry, dyn_idx, false, true, (11, 0), true);
        assert_eq!(ps_nu.flags & flags::WAVE_OPS, 0);

        // 4. Enabled + pixel + constant index -> never sets WAVE_OPS.
        let mut ps_const = Shader::new(true);
        let entry = ps_const.entry;
        let c_idx = ps_const.m.i32(42);
        ps_const.heap_handle_with_first_lane(entry, c_idx, false, false, (11, 0), true);
        assert_eq!(ps_const.flags & flags::WAVE_OPS, 0);

        // 5. Enabled + non-pixel (compute/mesh) -> never sets WAVE_OPS.
        let mut cs = Shader::new(false);
        let entry = cs.entry;
        let zero = cs.m.i32(0);
        let dyn_idx = cs.op(entry, "threadId.i32", Attr::ReadNone, cs.t.i32, 93, &[zero]);
        cs.heap_handle_with_first_lane(entry, dyn_idx, false, false, (11, 0), true);
        assert_eq!(cs.flags & flags::WAVE_OPS, 0);

        // 6. Enabled + pixel inside lane-paired execution -> never sets WAVE_OPS.
        let mut ps_lp = Shader::new(true);
        let entry = ps_lp.entry;
        let zero = ps_lp.m.i32(0);
        let dyn_idx = ps_lp.op(entry, "threadId.i32", Attr::ReadNone, ps_lp.t.i32, 93, &[zero]);
        with_lane_pairs(|| {
            ps_lp.heap_handle_with_first_lane(entry, dyn_idx, false, false, (11, 0), true);
        });
        assert_eq!(ps_lp.flags & flags::WAVE_OPS, 0);
    }

    use crate::emit::bitcode::{Bin, Term};

    fn slow_op(
        s: &mut Shader,
        block: usize,
        name: &str,
        attr: Attr,
        ret: Ty,
        opcode: u32,
        args: &[V],
    ) -> V {
        let mut params = vec![s.t.i32];
        params.extend(args.iter().map(|&a| s.m.type_of(a)));
        let fty = s.m.func_ty(ret, params);
        s.m.ptr(fty);
        let f = s.m.function(&format!("dx.op.{name}"), fty, Some(attr), false);
        let mut all = vec![s.m.i32(opcode)];
        all.extend(args);
        s.m.call(block, f, all)
    }

    fn build_shader(use_fast: bool) -> Vec<u8> {
        let mut s = Shader::new(false);
        s.threads = Some([64, 1, 1]);
        let b = s.entry;
        let h_srv = s.root_srv_handle(0);
        let h_uav = s.root_uav_handle(1);
        let zero = s.m.i32(0);
        let one = s.m.i32(1);
        let undef = s.m.undef(s.t.i32);
        let four = s.m.i32(4);
        let mask = s.m.i8(15);
        let i32t = s.t.i32;
        let res_ret = s.t.res_ret;
        let voidt = s.t.void;
        let mut acc = zero;
        for step in 0..16u32 {
            let off = s.m.i32(step * 4);
            let loaded = if use_fast {
                s.op(b, "rawBufferLoad.i32", Attr::ReadOnly, res_ret, 139, &[h_srv, off, undef, mask, four])
            } else {
                let last = s.m.i32(0x7fff_ffc0);
                let clamped = slow_op(&mut s, b, "binary.i32", Attr::ReadNone, i32t, 40, &[off, last]);
                slow_op(&mut s, b, "rawBufferLoad.i32", Attr::ReadOnly, res_ret, 139, &[h_srv, clamped, undef, mask, four])
            };
            let v0 = s.m.extract(b, loaded, 0);
            let sum = if use_fast {
                s.op(b, "binary.i32", Attr::ReadNone, i32t, 40, &[v0, acc])
            } else {
                slow_op(&mut s, b, "binary.i32", Attr::ReadNone, i32t, 40, &[v0, acc])
            };
            acc = s.m.bin(b, Bin::Add, sum, one);
        }
        let store_off = s.m.i32(64);
        if use_fast {
            s.op(b, "rawBufferStore.i32", Attr::NoUnwind, voidt, 140, &[h_uav, store_off, undef, acc, acc, acc, acc, mask, four]);
        } else {
            let last = s.m.i32(0x7fff_ffc0);
            let clamped = slow_op(&mut s, b, "binary.i32", Attr::ReadNone, i32t, 40, &[store_off, last]);
            slow_op(&mut s, b, "rawBufferStore.i32", Attr::NoUnwind, voidt, 140, &[h_uav, clamped, undef, acc, acc, acc, acc, mask, four]);
        }
        s.m.terminate(b, Term::Ret);
        s.finish()
    }

    // Two branches with the same long dependency chain and different
    // side effects. Exceeds both real placement thresholds without fixtures.
    fn repeated_compute() -> Vec<u8> {
        use crate::emit::bitcode::pred;
        let mut s = Shader::new(false);
        s.threads = Some([64, 1, 1]);
        let entry = s.entry;
        let uav = s.root_uav_handle(1);
        let zero = s.m.i32(0);
        let four = s.m.i32(4);
        let mask = s.m.i8(1);
        let undef = s.m.undef(s.t.i32);
        let id = s.op(entry, "threadId.i32", Attr::ReadNone, s.t.i32, 93, &[zero]);
        let cond = s.m.cmp(entry, pred::IULT, id, four);
        let left = s.m.new_block();
        let right = s.m.new_block();
        let exit = s.m.new_block();
        s.m.terminate(entry, Term::CondBr(cond, left, right));
        for (block, off) in [(left, zero), (right, four)] {
            let mut x = id;
            for n in 0..1550 {
                let factor = s.m.i32(3 + n * 2);
                x = s.m.bin(block, Bin::Mul, x, factor);
                x = s.m.bin(block, Bin::Xor, x, factor);
            }
            s.op(
                block,
                "rawBufferStore.i32",
                Attr::NoUnwind,
                s.t.void,
                140,
                &[uav, off, undef, x, undef, undef, undef, mask, four],
            );
            s.m.terminate(block, Term::Br(exit));
        }
        s.m.terminate(exit, Term::Ret);
        s.finish()
    }

    #[test]
    fn place_values_compiles_valid_dxil_only_on_explicit_amd_and_round_trips() {
        use crate::emit;
        const CHILD: &str = "TEST_PLACE_COMPUTE";
        if let Ok(mode) = std::env::var(CHILD) {
            let mode = mode.as_str();
            let amd = !mode.starts_with("other");
            emit::set_host_amd(amd);
            emit::set_host_rdna2(mode.starts_with("rdna2"));
            let hash = match mode {
                "rdna2" => 0xa53a_7977_fe76_2268,
                "rdna2-shade" => 0x5a51_983c_7d66_607b,
                "pinned" => 0x922e_1d0e_e1e1_9a85,
                "generic" => 0x1234,
                _ => 0x39f0_e9ae_b156_a61c,
            };
            let _guard = emit::by_hash::enter_hash(hash);
            let (bytes, checks) = emit::audit_placement(repeated_compute);
            assert_eq!(
                checks.len(),
                usize::from(matches!(mode, "on" | "generic")),
                "{mode}: {checks:?}"
            );
            assert!(checks.iter().all(Result::is_ok), "{checks:?}");
            assert_eq!(bytes[4..20], emit::container_digest(&bytes));
            #[cfg(windows)]
            if let Some(path) = emit::validator::Validator::default_path() {
                emit::validator::Validator::load(Some(&path))
                    .unwrap()
                    .validate(&mut bytes.clone())
                    .unwrap();
                println!("validated {}", path.display());
            }
            println!("placement-dxil {} {}", bytes.len(), blake3::hash(&bytes));
            return;
        }
        let run = |mode: &str, value: Option<&str>| {
            let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
            cmd.args([
                "place_values_compiles_valid_dxil_only_on_explicit_amd_and_round_trips",
                "--nocapture",
            ])
            .env(CHILD, mode)
            .env_remove("CINDER_PLACE_VALUES")
            .env_remove("CINDER_CSE_LOCAL")
            .env_remove("CINDER_SHADER_OPT")
            .env("LARP_PLACE_VALUES", "1");
            if let Some(v) = value {
                cmd.env("CINDER_PLACE_VALUES", v);
            }
            let out = cmd.output().unwrap();
            let text = String::from_utf8(out.stdout).unwrap();
            assert!(
                out.status.success(),
                "{mode} {text} {}",
                String::from_utf8_lossy(&out.stderr)
            );
            let row = text
                .lines()
                .find(|l| l.starts_with("placement-dxil "))
                .unwrap();
            println!(
                "{mode} {row} {}",
                text.lines()
                    .find(|l| l.starts_with("validated "))
                    .unwrap_or("no validator")
            );
            row.to_owned()
        };
        let a = run("default", None);
        let b = run("on", Some("1"));
        assert_ne!(a, b);
        assert_eq!(a, run("off", Some("0")));
        assert_eq!(run("other-off", None), run("other-on", Some("on")));
        assert_eq!(a, run("rdna2", Some("1")));
        assert_eq!(a, run("rdna2-shade", Some("1")));
        assert_eq!(a, run("pinned", Some("1")));
        assert_eq!(b, run("generic", Some("1")));
    }

    #[test]
    fn shader_op_fast_path_matches_slow_path_bit_exact() {
        assert_eq!(build_shader(true), build_shader(false));
    }

    #[test]
    fn dxil_producer_ident_is_frozen_for_pso_cache_stability() {
        assert_eq!(DXIL_PRODUCER_IDENT, "cinder");
        // Emitted DXIL bitcode must stay deterministic across identical builds.
        assert_eq!(build_shader(true), build_shader(true));
    }

    fn base_ps_for_early_depth(eligible: bool) -> Shader {
        let mut s = Shader::new(true);
        s.early_depth_recover_eligible = eligible;
        s.outputs.push(SigElement {
            name: "SV_Target".into(),
            index: 0,
            kind: 0,
            comp: 9,
            interp: 0,
            row: Some(0),
            col: 0,
            cols: 4,
            usage: 0xF,
            half: false,
        });
        s
    }

    #[test]
    fn lod_modes_validate_with_and_without_a_quad_mask() {
        use crate::emit::{by_hash::{self, LodCrossfadeMode::*}, validator::Validator};
        use crate::emit::bitcode::pred;
        let path = Validator::default_path();
        let mut validator = path.as_deref().map(|p| Validator::load(Some(p)).unwrap());
        for quad in [false, true] {
            for preserve in [false, true] {
                let mut outputs = Vec::new();
                for mode in [Off, Dissolve, NoDrop] {
                    let _scope = by_hash::enter_lowering(by_hash::Lowering {
                        lod_crossfade: mode,
                        lod_crossfade_preserve_alpha: preserve,
                        ..Default::default()
                    });
                    let mut s = Shader::new(true);
                    s.inputs.push(SigElement {
                        name: "SV_Position".into(), index: 0, kind: 3, comp: 9, interp: 4,
                        row: Some(0), col: 0, cols: 4, usage: 1, half: false,
                    });
                    let b = s.entry;
                    if quad {
                        let mask = s.m.i32(5);
                        s.kill_by_quad_mask(b, 0, mask);
                    }
                    let args = [s.m.i32(0), s.m.i32(0), s.m.i8(0), s.m.undef(s.t.i32)];
                    let x = s.op(b, "loadInput.f32", Attr::ReadNone, s.t.f32, 4, &args);
                    let half = s.m.f32(0.5f32.to_bits());
                    let kill = s.m.cmp(b, pred::OLT, x, half);
                    let dead = s.m.new_block();
                    let live = s.m.new_block();
                    s.m.terminate(b, Term::CondBr(kill, dead, live));
                    let yes = s.m.bool(true);
                    s.op(dead, "discard", Attr::NoUnwind, s.t.void, 82, &[yes]);
                    s.m.terminate(dead, Term::Ret);
                    s.m.terminate(live, Term::Ret);
                    let mut dxil = s.finish();
                    if let Some(v) = &mut validator {
                        v.validate(&mut dxil).unwrap_or_else(|e| panic!("{mode:?} quad={quad}: {e}"));
                    }
                    outputs.push(dxil);
                }
                if !crate::emit::defer_pixel_discards() {
                    assert_ne!(outputs[0], outputs[1]);
                }
                assert_ne!(outputs[1], outputs[2]);
            }
        }
    }

    #[test]
    fn rez_requires_a_live_kill_and_reads_position_z() {
        let mut s = base_ps_for_early_depth(false);
        let b = s.entry;
        let dead = s.m.new_block();
        let yes = s.m.bool(true);
        let no = s.m.bool(false);
        s.op(dead, "discard", Attr::NoUnwind, s.t.void, 82, &[yes]);
        s.op(b, "discard", Attr::NoUnwind, s.t.void, 82, &[no]);
        s.export_raster_depth();
        assert!(s.inputs.is_empty());
        assert_eq!(s.outputs.len(), 1);
        s.op(b, "discard", Attr::NoUnwind, s.t.void, 82, &[yes]);
        s.export_raster_depth();
        assert_eq!((s.inputs[0].kind, s.inputs[0].usage), (3, 4));
        assert_eq!((s.outputs[1].kind, s.outputs[1].usage), (17, 1));
    }

    #[test]
    fn early_depth_recovery_post_lowering_cases() {
        // 1. Plain side-effect-free PS recovers EARLY_DEPTH.
        let mut s = base_ps_for_early_depth(true);
        let b = s.entry;
        let zero = s.m.f32(0);
        let out_id = s.m.i32(0);
        let row = s.m.i32(0);
        let col = s.m.i8(0);
        s.op(b, "storeOutput.f32", Attr::NoUnwind, s.t.void, 5, &[out_id, row, col, zero]);
        s.m.terminate(b, Term::Ret);
        s.apply_early_depth_recovery();
        assert_ne!(s.flags & flags::EARLY_DEPTH, 0);

        // 2. Raw discard blocked.
        let mut s = base_ps_for_early_depth(true);
        let b = s.entry;
        let t = s.m.bool(true);
        s.op(b, "discard", Attr::NoUnwind, s.t.void, 82, &[t]);
        s.m.terminate(b, Term::Ret);
        assert!(!dxil_safe_for_early_depth(&s.m, s.flags, s.root_uavs.is_empty()));

        // 3. Lowering-synthesized discard (e.g. LaneExit::End / guarded export in branch block) blocked.
        let mut s = base_ps_for_early_depth(true);
        let entry = s.entry;
        let kill_blk = s.m.new_block();
        let ok_blk = s.m.new_block();
        let cond = s.m.bool(false);
        s.m.terminate(entry, Term::CondBr(cond, kill_blk, ok_blk));
        let t = s.m.bool(true);
        s.op(kill_blk, "discard", Attr::NoUnwind, s.t.void, 82, &[t]);
        s.m.terminate(kill_blk, Term::Ret);
        s.m.terminate(ok_blk, Term::Ret);
        assert!(!dxil_safe_for_early_depth(&s.m, s.flags, s.root_uavs.is_empty()));

        // 4. UAV store blocked (rawBufferStore, bufferStore, textureStore).
        for (op_name, opcode) in [
            ("rawBufferStore.i32", 140),
            ("bufferStore.f32", 69),
            ("textureStore.f32", 67),
        ] {
            let mut s = base_ps_for_early_depth(true);
            let b = s.entry;
            let zero = s.m.i32(0);
            let h = s.heap_handle_with_first_lane(b, zero, false, false, (11 | 0x1000, 0), false);
            let undef = s.m.undef(s.t.i32);
            let mask = s.m.i8(15);
            let align = s.m.i32(4);
            s.op(b, op_name, Attr::NoUnwind, s.t.void, opcode, &[h, zero, undef, zero, zero, zero, zero, mask, align]);
            s.m.terminate(b, Term::Ret);
            assert!(!dxil_safe_for_early_depth(&s.m, s.flags, s.root_uavs.is_empty()), "{op_name} must block");
        }

        // 5. Atomic op blocked (atomicBinOp, atomicCompareExchange).
        for (op_name, opcode) in [("atomicBinOp.i32", 78), ("atomicCompareExchange.i32", 79)] {
            let mut s = base_ps_for_early_depth(true);
            let b = s.entry;
            let zero = s.m.i32(0);
            let h = s.heap_handle_with_first_lane(b, zero, false, false, (11 | 0x1000, 0), false);
            let i32t = s.t.i32;
            s.op(b, op_name, Attr::NoUnwind, i32t, opcode, &[h, zero, zero, zero, zero, zero]);
            s.m.terminate(b, Term::Ret);
            assert!(!dxil_safe_for_early_depth(&s.m, s.flags, s.root_uavs.is_empty()), "{op_name} must block");
        }

        // 6. Depth / stencil export blocked (outputs kind 17..=20).
        for kind in [17u8, 18, 19, 20] {
            let mut s = base_ps_for_early_depth(true);
            s.outputs[0].kind = kind;
            s.m.terminate(s.entry, Term::Ret);
            s.apply_early_depth_recovery();
            assert_eq!(s.flags & flags::EARLY_DEPTH, 0, "output kind {kind} must block recovery");
        }

        // 7. Coverage blocked (dx.op.coverage and output kind 14).
        let mut s = base_ps_for_early_depth(true);
        let b = s.entry;
        let i32t = s.t.i32;
        s.op(b, "coverage", Attr::ReadOnly, i32t, 91, &[]);
        s.m.terminate(b, Term::Ret);
        assert!(!dxil_safe_for_early_depth(&s.m, s.flags, s.root_uavs.is_empty()));

        // 8. Ray query / ROV / root UAV blocked.
        for op_name in ["allocateRayQuery", "rayQuery_Proceed.i1", "traceRay"] {
            let mut s = base_ps_for_early_depth(true);
            let b = s.entry;
            let i32t = s.t.i32;
            s.op(b, op_name, Attr::NoUnwind, i32t, 178, &[]);
            s.m.terminate(b, Term::Ret);
            assert!(!dxil_safe_for_early_depth(&s.m, s.flags, s.root_uavs.is_empty()), "{op_name} must block");
        }
        let s_rt = base_ps_for_early_depth(true);
        assert!(!dxil_safe_for_early_depth(&s_rt.m, s_rt.flags | flags::RAYTRACING_TIER_1_1, true));
        assert!(!dxil_safe_for_early_depth(&s_rt.m, s_rt.flags | flags::ROVS, true));
        assert!(!dxil_safe_for_early_depth(&s_rt.m, s_rt.flags, false));

        // 9. Native explicit Early Depth stays set (and ineligible for re-recovery).
        let mut s_native = base_ps_for_early_depth(false);
        s_native.flags |= flags::EARLY_DEPTH;
        s_native.m.terminate(s_native.entry, Term::Ret);
        assert!(!dxil_safe_for_early_depth(&s_native.m, s_native.flags, true));
        assert_ne!(s_native.flags & flags::EARLY_DEPTH, 0);

        // 10. `early_depth_recover = false` (`eligible = false`) leaves EARLY_DEPTH unset.
        let mut s_off = base_ps_for_early_depth(false);
        s_off.m.terminate(s_off.entry, Term::Ret);
        s_off.apply_early_depth_recovery();
        assert_eq!(s_off.flags & flags::EARLY_DEPTH, 0);
    }
}

fn dxil_safe_for_early_depth(m: &Module, flags: u64, root_uavs_empty: bool) -> bool {
    flags & (flags::EARLY_DEPTH | flags::RAYTRACING_TIER_1_1 | flags::ROVS) == 0
        && root_uavs_empty
        && m.safe_for_early_depth()
}

#[cfg(test)]
thread_local! {
    /// While set ([`recording`]): the `dx.op` calls a translation on this
    /// thread emits, by name, and its handles' properties, in order.
    static RECORDED: std::cell::RefCell<Option<Vec<String>>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
fn record(what: impl FnOnce() -> String) {
    RECORDED.with(|r| {
        if let Some(all) = r.borrow_mut().as_mut() {
            all.push(what());
        }
    });
}

/// Runs `f`, and gives what it emitted ([`RECORDED`]) with its result.
#[cfg(test)]
pub(crate) fn recording<T>(f: impl FnOnce() -> T) -> (T, Vec<String>) {
    RECORDED.with(|r| *r.borrow_mut() = Some(Vec::new()));
    let out = f();
    let all = RECORDED.with(|r| r.borrow_mut().take()).unwrap_or_default();
    (out, all)
}
