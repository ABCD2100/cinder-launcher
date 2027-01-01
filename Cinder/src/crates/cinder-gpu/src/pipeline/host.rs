//! Host pipelines for title pipelines (decision 0007, step 3): the
//! title's graphics state with the translated shaders, under a root
//! signature of our own that the translated shaders' bindings define
//! (`cinder_shader::emit`): per stage one block of root constants for the
//! user data, root views for the title's root views, static samplers for
//! the immediate samplers, and directly indexed heaps.

use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::sync::{Arc, LazyLock, OnceLock, RwLock};

use cinder_shader::emit::{ROOT_CBV_SPACE, SAMPLER_SPACE, USER_DATA_SPACE};
use windows::Win32::Graphics::Direct3D::ID3DBlob;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::PCSTR;

use super::{Shader, Translated};
use crate::host::host;

pub use super::manifest::summary as cache_summary;

#[cfg(test)]
#[path = "host/tests.rs"]
mod tests;

const WIRE_MESH_HASH: &str = "38ad582f523fd7cf";
const WIRE_PIXEL_HASH: &str = "d42a2d8a9d2c954a";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WireConservativeMode {
    Off,
    Rdna3Only,
}

fn parse_wire_no_conservative(raw: Option<&str>) -> WireConservativeMode {
    let Some(raw) = raw else {
        return WireConservativeMode::Off;
    };
    let clean = raw.trim().trim_matches('"').trim().to_ascii_lowercase();
    match clean.as_str() {
        "" | "0" | "off" | "false" | "no" => WireConservativeMode::Off,
        "1" | "on" | "true" | "yes" | "rdna3" | "auto" => WireConservativeMode::Rdna3Only,
        other => {
            tracing::warn!(
                value = other,
                "CINDER_RDNA3_WIRE_NO_CONSERVATIVE: expected 0|1|rdna3|auto, defaulting to off"
            );
            WireConservativeMode::Off
        }
    }
}

fn wire_no_conservative_mode() -> WireConservativeMode {
    static MODE: OnceLock<WireConservativeMode> = OnceLock::new();
    *MODE.get_or_init(|| {
        parse_wire_no_conservative(std::env::var("CINDER_RDNA3_WIRE_NO_CONSERVATIVE").ok().as_deref())
    })
}

fn wire_no_conservative_active_for(
    mode: WireConservativeMode,
    is_rdna3: bool,
    mesh_hash: Option<&str>,
    pixel_hash: Option<&str>,
) -> bool {
    let matches_wire = mesh_hash == Some(WIRE_MESH_HASH) && pixel_hash == Some(WIRE_PIXEL_HASH);
    // The shadow pass has the same driver issue, independently of its pixel stage.
    let shadow = mesh_hash == Some("32c5e0e62380b489") && !crate::host::on_wine();
    (matches_wire || shadow)
        && match mode {
            WireConservativeMode::Off => false,
            WireConservativeMode::Rdna3Only => is_rdna3,
        }
}

/// A stream's graphics state, owned (the title's stream lives only for the
/// creation call). Subobjects the stream leaves out keep D3D12's defaults.
pub(crate) struct GraphicsState {
    blend: D3D12_BLEND_DESC,
    sample_mask: u32,
    rasterizer: D3D12_RASTERIZER_DESC,
    /// Unscaled `DepthBias` passed by the title in subobject 10.
    title_depth_bias: i32,
    depth: D3D12_DEPTH_STENCIL_DESC,
    depth_bounds: bool,
    /// Input elements, their names pointing into `names`.
    inputs: Vec<D3D12_INPUT_ELEMENT_DESC>,
    names: Vec<CString>,
    strip_cut: D3D12_INDEX_BUFFER_STRIP_CUT_VALUE,
    pub(crate) topology: D3D12_PRIMITIVE_TOPOLOGY_TYPE,
    pub(crate) targets: D3D12_RT_FORMAT_ARRAY,
    depth_format: DXGI_FORMAT,
    /// Whether subobject 16 asked for console format 118 (`D16_UNORM_S8_UINT`),
    /// which `pc_format` promotes to `D24_UNORM_S8_UINT` (45).
    promoted_d16_s8: bool,
    samples: DXGI_SAMPLE_DESC,
}

// SAFETY: `inputs`'s `SemanticName` pointers reference the `CString` heap buffers owned by
// `names`; after construction the state is only read.
unsafe impl Send for GraphicsState {}
// SAFETY: as above.
unsafe impl Sync for GraphicsState {}

impl Default for GraphicsState {
    fn default() -> Self {
        let target = D3D12_RENDER_TARGET_BLEND_DESC {
            SrcBlend: D3D12_BLEND_ONE,
            DestBlend: D3D12_BLEND_ZERO,
            BlendOp: D3D12_BLEND_OP_ADD,
            SrcBlendAlpha: D3D12_BLEND_ONE,
            DestBlendAlpha: D3D12_BLEND_ZERO,
            BlendOpAlpha: D3D12_BLEND_OP_ADD,
            LogicOp: D3D12_LOGIC_OP_NOOP,
            RenderTargetWriteMask: D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8,
            ..Default::default()
        };
        let keep = D3D12_DEPTH_STENCILOP_DESC {
            StencilFailOp: D3D12_STENCIL_OP_KEEP,
            StencilDepthFailOp: D3D12_STENCIL_OP_KEEP,
            StencilPassOp: D3D12_STENCIL_OP_KEEP,
            StencilFunc: D3D12_COMPARISON_FUNC_ALWAYS,
        };
        GraphicsState {
            blend: D3D12_BLEND_DESC {
                RenderTarget: [target; 8],
                ..Default::default()
            },
            sample_mask: u32::MAX,
            rasterizer: D3D12_RASTERIZER_DESC {
                FillMode: D3D12_FILL_MODE_SOLID,
                CullMode: D3D12_CULL_MODE_BACK,
                DepthClipEnable: true.into(),
                ..Default::default()
            },
            title_depth_bias: 0,
            depth: D3D12_DEPTH_STENCIL_DESC {
                DepthEnable: true.into(),
                DepthWriteMask: D3D12_DEPTH_WRITE_MASK_ALL,
                DepthFunc: D3D12_COMPARISON_FUNC_LESS,
                StencilReadMask: 0xff,
                StencilWriteMask: 0xff,
                FrontFace: keep,
                BackFace: keep,
                ..Default::default()
            },
            depth_bounds: false,
            inputs: Vec::new(),
            names: Vec::new(),
            strip_cut: D3D12_INDEX_BUFFER_STRIP_CUT_VALUE_DISABLED,
            topology: D3D12_PRIMITIVE_TOPOLOGY_TYPE_UNDEFINED,
            targets: D3D12_RT_FORMAT_ARRAY::default(),
            depth_format: DXGI_FORMAT_UNKNOWN,
            promoted_d16_s8: false,
            samples: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
        }
    }
}

/// Integer render target formats: D3D12 cannot blend into them.
fn integer_format(f: DXGI_FORMAT) -> bool {
    matches!(
        f,
        DXGI_FORMAT_R32G32B32A32_UINT
            | DXGI_FORMAT_R32G32B32A32_SINT
            | DXGI_FORMAT_R32G32B32_UINT
            | DXGI_FORMAT_R32G32B32_SINT
            | DXGI_FORMAT_R16G16B16A16_UINT
            | DXGI_FORMAT_R16G16B16A16_SINT
            | DXGI_FORMAT_R32G32_UINT
            | DXGI_FORMAT_R32G32_SINT
            | DXGI_FORMAT_R10G10B10A2_UINT
            | DXGI_FORMAT_R8G8B8A8_UINT
            | DXGI_FORMAT_R8G8B8A8_SINT
            | DXGI_FORMAT_R16G16_UINT
            | DXGI_FORMAT_R16G16_SINT
            | DXGI_FORMAT_R32_UINT
            | DXGI_FORMAT_R32_SINT
            | DXGI_FORMAT_R8G8_UINT
            | DXGI_FORMAT_R8G8_SINT
            | DXGI_FORMAT_R16_UINT
            | DXGI_FORMAT_R16_SINT
            | DXGI_FORMAT_R8_UINT
            | DXGI_FORMAT_R8_SINT
    )
}

/// The title's blend state as the host takes it: blending off on integer
/// render targets. The console ignores blending there, and titles leave it
/// on (the world sets it on an `R8_UINT` target), but D3D12 does not allow
/// it: vkd3d-proton refuses such a pipeline with `E_INVALIDARG` ("using
/// integer format is not supported"), and its draws are lost. With one
/// description for every target, each target gets its own copy so the
/// others keep theirs.
fn host_blend(blend: &D3D12_BLEND_DESC, targets: &D3D12_RT_FORMAT_ARRAY) -> D3D12_BLEND_DESC {
    let count = (targets.NumRenderTargets as usize).min(8);
    let per_target = blend.IndependentBlendEnable.as_bool();
    let blends = |i: usize| {
        blend.RenderTarget[if per_target { i } else { 0 }]
            .BlendEnable
            .as_bool()
    };
    if !(0..count).any(|i| integer_format(targets.RTFormats[i]) && blends(i)) {
        return *blend;
    }
    let mut host = *blend;
    if !per_target {
        host.IndependentBlendEnable = true.into();
        host.RenderTarget = [blend.RenderTarget[0]; 8];
    }
    for i in 0..count {
        if integer_format(targets.RTFormats[i]) {
            host.RenderTarget[i].BlendEnable = false.into();
        }
    }
    host
}

impl GraphicsState {
    /// Whether a draw can set the quad sample mask with this pipeline (the
    /// title's dithered fade-in, `super::quad_pipeline`): depth-tested,
    /// depth format 20, triangles, one sample. Every quad mask variant seen
    /// in a catalog was of such a pipeline, but most pipelines of that kind
    /// never get one asked for.
    pub(crate) fn takes_quad_mask(&self) -> bool {
        self.depth.DepthEnable.as_bool() && self.depth_format.0 == 20 && self.topology.0 == 3 && self.samples.Count == 1
    }

    /// `CINDER_D16_DEPTH_BIAS=0` (compat `LARP_D16_DEPTH_BIAS=0`) disables the
    /// D16_S8 -> D24_S8 constant depth-bias scale (LarpCity #706, GPL-3.0-or-later).
    fn d16_depth_bias_enabled() -> bool {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *ON.get_or_init(|| {
            cinder_core::switch::asked("CINDER_D16_DEPTH_BIAS")
                .or_else(|| cinder_core::switch::asked("LARP_D16_DEPTH_BIAS"))
                .unwrap_or(true)
        })
    }

    fn apply_d16_s8_depth_bias(&mut self) {
        const D16_TO_D24_BIAS_SCALE: i32 = 256;
        self.rasterizer.DepthBias = if self.promoted_d16_s8 && Self::d16_depth_bias_enabled() {
            self.title_depth_bias.saturating_mul(D16_TO_D24_BIAS_SCALE)
        } else {
            self.title_depth_bias
        };
    }

    /// Takes in one subobject of a stream: its type, then its data at +4
    /// (+8 for those holding pointers). Whether it took anything from it.
    ///
    /// # Safety
    /// `at` points at a whole subobject of type `kind`.
    pub(crate) unsafe fn read(&mut self, kind: u32, at: *const u8) -> bool {
        // SAFETY: the caller passes a whole subobject.
        unsafe {
            let data = at.add(4);
            match kind {
                8 => self.blend = data.cast::<D3D12_BLEND_DESC>().read_unaligned(),
                9 => self.sample_mask = data.cast::<u32>().read_unaligned(),
                10 => {
                    self.rasterizer = data.cast::<D3D12_RASTERIZER_DESC>().read_unaligned();
                    self.title_depth_bias = self.rasterizer.DepthBias;
                    self.apply_d16_s8_depth_bias();
                }
                11 => {
                    self.depth = data.cast::<D3D12_DEPTH_STENCIL_DESC>().read_unaligned();
                    self.depth_bounds = false;
                }
                21 => {
                    let d = data.cast::<D3D12_DEPTH_STENCIL_DESC1>().read_unaligned();
                    self.depth_bounds = d.DepthBoundsTestEnable.as_bool();
                    self.depth = D3D12_DEPTH_STENCIL_DESC {
                        DepthEnable: d.DepthEnable,
                        DepthWriteMask: d.DepthWriteMask,
                        DepthFunc: d.DepthFunc,
                        StencilEnable: d.StencilEnable,
                        StencilReadMask: d.StencilReadMask,
                        StencilWriteMask: d.StencilWriteMask,
                        FrontFace: d.FrontFace,
                        BackFace: d.BackFace,
                    };
                }
                12 => {
                    let layout = at.add(8).cast::<D3D12_INPUT_LAYOUT_DESC>().read_unaligned();
                    if layout.pInputElementDescs.is_null() {
                        return false;
                    }
                    let elements = std::slice::from_raw_parts(
                        layout.pInputElementDescs,
                        layout.NumElements as usize,
                    );
                    self.names = elements
                        .iter()
                        .map(|e| CStr::from_ptr(e.SemanticName.0.cast()).to_owned())
                        .collect();
                    self.inputs = elements
                        .iter()
                        .zip(&self.names)
                        .map(|(e, name)| D3D12_INPUT_ELEMENT_DESC {
                            SemanticName: PCSTR(name.as_ptr().cast()),
                            Format: DXGI_FORMAT(
                                crate::resource::pc_format(e.Format.0 as u32) as i32
                            ),
                            ..*e
                        })
                        .collect();
                }
                13 => {
                    self.strip_cut =
                        D3D12_INDEX_BUFFER_STRIP_CUT_VALUE(data.cast::<i32>().read_unaligned())
                }
                14 => {
                    self.topology =
                        D3D12_PRIMITIVE_TOPOLOGY_TYPE(data.cast::<i32>().read_unaligned())
                }
                15 => {
                    self.targets = data.cast::<D3D12_RT_FORMAT_ARRAY>().read_unaligned();
                    for f in &mut self.targets.RTFormats {
                        f.0 = crate::resource::target_format(crate::resource::pc_format(
                            f.0 as u32,
                        )) as i32;
                    }
                }
                16 => {
                    const XBOX_D16_UNORM_S8_UINT: u32 = 118;
                    let f = data.cast::<u32>().read_unaligned();
                    self.promoted_d16_s8 = f == XBOX_D16_UNORM_S8_UINT;
                    self.depth_format = DXGI_FORMAT(crate::resource::pc_format(f) as i32);
                    self.apply_d16_s8_depth_bias();
                }
                17 => self.samples = data.cast::<DXGI_SAMPLE_DESC>().read_unaligned(),
                _ => return false,
            }
        }
        true
    }

    /// Installs input layout elements directly from owned semantic names and
    /// `[semantic_index, format, input_slot, aligned_byte_offset, input_slot_class, instance_data_step_rate]`
    /// records (matching `read(12, ...)` without an intermediate copy).
    pub(crate) fn set_input_layout(
        &mut self,
        names: Vec<CString>,
        fields: impl IntoIterator<Item = [u32; 6]>,
    ) {
        self.names = names;
        self.inputs = self
            .names
            .iter()
            .zip(fields)
            .map(|(name, f)| D3D12_INPUT_ELEMENT_DESC {
                SemanticName: PCSTR(name.as_ptr().cast()),
                SemanticIndex: f[0],
                Format: DXGI_FORMAT(crate::resource::pc_format(f[1]) as i32),
                InputSlot: f[2],
                AlignedByteOffset: f[3],
                InputSlotClass: D3D12_INPUT_CLASSIFICATION(f[4] as i32),
                InstanceDataStepRate: f[5],
            })
            .collect();
    }

    /// Everything the state holds, as text: part of a pipeline's name in
    /// its blob on disk and of the key a title pipeline has across runs.
    pub(crate) fn describe(&self) -> String {
        self.describe_with_rasterizer(&self.rasterizer)
    }

    /// Like [`Self::describe`], using an effective rasterizer state when a
    /// pipeline override alters it (such as disabling conservative raster).
    pub(crate) fn describe_with_rasterizer(&self, rasterizer: &D3D12_RASTERIZER_DESC) -> String {
        let inputs: Vec<String> = self
            .inputs
            .iter()
            .zip(&self.names)
            .map(|(e, name)| {
                format!(
                    "{name:?} {} {} {} {} {} {}",
                    e.SemanticIndex, e.Format.0, e.InputSlot, e.AlignedByteOffset, e.InputSlotClass.0, e.InstanceDataStepRate
                )
            })
            .collect();
        let bounds = if self.depth_bounds {
            " depth-bounds"
        } else {
            ""
        };
        format!(
            "{:?} {} {:?} {:?}{bounds} {inputs:?} {} {} {:?} {} {:?}",
            self.blend,
            self.sample_mask,
            rasterizer,
            self.depth,
            self.strip_cut.0,
            self.topology.0,
            self.targets,
            self.depth_format.0,
            self.samples
        )
    }

    fn depth1(&self) -> D3D12_DEPTH_STENCIL_DESC1 {
        let d = &self.depth;
        D3D12_DEPTH_STENCIL_DESC1 {
            DepthEnable: d.DepthEnable,
            DepthWriteMask: d.DepthWriteMask,
            DepthFunc: d.DepthFunc,
            StencilEnable: d.StencilEnable,
            StencilReadMask: d.StencilReadMask,
            StencilWriteMask: d.StencilWriteMask,
            FrontFace: d.FrontFace,
            BackFace: d.BackFace,
            DepthBoundsTestEnable: self.depth_bounds.into(),
        }
    }

    /// The vertex buffer slots the input layout reads.
    fn slots(&self) -> u32 {
        self.inputs
            .iter()
            .fold(0, |m, e| m | 1 << e.InputSlot.min(31))
    }

    /// The input elements with their byte offsets worked out.
    fn elements(&self) -> Vec<Input> {
        let mut next = [0u32; 32];
        self.inputs
            .iter()
            .map(|e| {
                let slot = e.InputSlot.min(31) as usize;
                let format = e.Format.0 as u32;
                let offset = if e.AlignedByteOffset == D3D12_APPEND_ALIGNED_ELEMENT {
                    next[slot]
                } else {
                    e.AlignedByteOffset
                };
                let bytes = crate::resource::element(format).map_or(0, |(b, _)| b as u32);
                // Saturating: a catalog record can name an offset near
                // u32::MAX, which wrapped (or panicked in debug) here.
                next[slot] = offset.saturating_add(bytes);
                Input {
                    slot: slot as u32,
                    offset,
                    format,
                    per_instance: e.InputSlotClass == D3D12_INPUT_CLASSIFICATION_PER_INSTANCE_DATA,
                }
            })
            .collect()
    }
}

/// One input element: vertex buffer slot, byte offset, format.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Input {
    pub(crate) slot: u32,
    pub(crate) offset: u32,
    pub(crate) format: u32,
    pub(crate) per_instance: bool,
}

/// The console's own primitive topology types.
const RECTANGLES: i32 = 19;
const QUADS: i32 = 32;

/// One stage of a host pipeline and where its bindings go.
pub(crate) struct Stage {
    pub(crate) shader: Arc<Shader>,
    /// The root parameter of its user data, and its size in dwords.
    pub(crate) user_data: Option<(u32, u32)>,
    /// Root parameters of its root views: (title root parameter, ours).
    pub(crate) root_cbvs: Vec<(u8, u32)>,
    pub(crate) root_srvs: Vec<(u8, u32)>,
    /// Root UAVs: one-view tables.
    pub(crate) root_uavs: Vec<(u8, u32)>,
    /// The program walks structures by the sites table
    /// (`cinder_shader::emit::sites::listed`) and binds no host structure
    /// view: what `crate::rt::walks_bound` is told of at each bind.
    pub(crate) walks_listed: bool,
    /// Its replacement picks structures from the view heap
    /// (`crate::shader_replace::heap_structures`): each bind keeps what the
    /// heap's structure slots show (`crate::rt::heap_structures`).
    pub(crate) heap_structures: bool,
    /// The stage runs its program's quad mask variant (`Shader::quad_translated`).
    pub(crate) quad: bool,
    /// The stage fell back to the unreplaced translation after a refused replacement PSO (VODKA `490597c`).
    pub(crate) fallback: bool,
    /// What a bind reads of the stage's program ([`Plan`]).
    pub(crate) plan: Plan,
}

/// What a bind of a stage reads of its program alone, laid out once when
/// the host pipeline is made (`crate::draw`'s `bind` and `table_lists`).
pub(crate) struct Plan {
    /// It reads its view tables through lists (`t<SLOT_TABLES>`).
    pub(crate) lists: bool,
    /// It reads list words from its user data (`USER_TABLE_WORD`), which a
    /// bind fills from the lists it builds.
    pub(crate) words: bool,
    /// It reads title memory by address (`t<SLOT_MEMORY>`); it traces a
    /// host structure (a structure view's root SRV).
    pub(crate) memory: bool,
    pub(crate) structures: bool,
    /// The root SRV slots whose raw view's early bytes the shader adds
    /// (`USER_VIEW_BIAS`), one bit per slot.
    pub(crate) biased: [u64; 4],
    /// The user-data entry that holds structure view k's title address:
    /// (root parameter, dword).
    pub(crate) structure_user: [Option<(u8, u32)>; cinder_shader::emit::sites::RTAS_VIEWS as usize],
    /// The used-resource entries read through tables.
    pub(crate) table_used: Vec<cinder_shader::UsedResource>,
    /// The tables whose user-data dword the stage reads or whose entries it
    /// names, by root parameter in order.
    pub(crate) tables: Vec<TablePlan>,
}

/// One table of a [`Plan`].
pub(crate) struct TablePlan {
    pub(crate) slot: u8,
    /// Its used-resource entries.
    pub(crate) used: Vec<cinder_shader::UsedResource>,
    /// The kind the stage names entry k as (its first used-resource entry
    /// there), for k up to the highest entry it names.
    pub(crate) named: Vec<Option<cinder_shader::ResourceType>>,
    /// The entries it names, a bit each (entry k: bit k % 64 of word
    /// k / 64): what a bind tests a list's owed entries against.
    pub(crate) named_bits: Vec<u64>,
    /// The views it picks by a root constant (`root_indexed_views`).
    pub(crate) indexed: Vec<cinder_shader::resource::RootIndexedView>,
    /// The entries the shader moves halves through (`half_views`), in order,
    /// each once; and their dwords as the shader gives them.
    pub(crate) halves: Vec<u32>,
    pub(crate) half_dwords: Vec<u32>,
    /// The entries whose dword the shader takes as a view's slot alone
    /// (`slot_views`), as bits (entry k is bit k % 64 of word k / 64);
    /// `every_slot`: every entry of the table. At the others a buffer
    /// view's bytes may be named by their place.
    pub(crate) slot_bits: Vec<u64>,
    pub(crate) every_slot: bool,
    /// The constant views in the table the shader reads (`constant_reads`):
    /// dword of the view, end of its reads at fixed offsets, reads at
    /// computed ones. Diagnostics builds.
    #[cfg(feature = "diagnostics")]
    pub(crate) constant_reads: Vec<(u32, u32, u32)>,
}

impl TablePlan {
    pub(crate) fn needs_slot(&self, k: u32) -> bool {
        self.every_slot || self.slot_bits.get(k as usize / 64).is_some_and(|w| w & (1 << (k % 64)) != 0)
    }
}

impl Plan {
    fn of(t: &Translated) -> Plan {
        use cinder_shader::RootType;
        use cinder_shader::emit::{SLOT_MEMORY, SLOT_TABLES, USER_VIEW_BIAS, sites};
        let host = &t.host;
        let mut biased = [0u64; 4];
        for u in host.user_data.iter().filter(|u| u.root == RootType::Other(USER_VIEW_BIAS)) {
            biased[usize::from(u.slot / 64)] |= 1 << (u.slot % 64);
        }
        let mut structure_user = [None; sites::RTAS_VIEWS as usize];
        for (k, user) in structure_user.iter_mut().enumerate() {
            *user = host
                .user_data
                .iter()
                .find(|u| u.root == RootType::Other(sites::USER_RTAS + k as u32))
                .map(|u| (u.slot, u.dword));
        }
        let table_used: Vec<_> = t.used.iter().filter(|u| u.root == RootType::Table).copied().collect();
        // LarpCity #1150 (gamingwithhomie, ZakME), vodka-continued cd11447f.
        // Hit lookups can intentionally read beyond the one-record paint
        // buffer. Only a bounded SRV returns zero there, unlike a heap offset.
        let srv = |u: &cinder_shader::UsedResource, stride| u.kind == cinder_shader::ResourceType::Srv && u.stride == stride;
        let lookup = [68, 116].iter().all(|&s| table_used.iter().any(|u| srv(u, s)));
        let mut slots: Vec<u8> = host
            .user_data
            .iter()
            .filter(|u| {
                u.root == RootType::Table
                    || u.root == RootType::Other(cinder_shader::emit::USER_TABLE_WORD)
            })
            .map(|u| u.slot)
            .chain(table_used.iter().map(|u| u.slot))
            .collect();
        slots.sort_unstable();
        slots.dedup();
        let tables = slots
            .into_iter()
            .map(|slot| {
                let used: Vec<_> = table_used.iter().filter(|u| u.slot == slot).copied().collect();
                let mut named = Vec::new();
                for u in &used {
                    let k = (u.table_offset_dwords / 8) as usize;
                    if named.len() <= k {
                        named.resize(k + 1, None);
                    }
                    named[k].get_or_insert(u.kind);
                }
                let mut named_bits = vec![0u64; named.len().div_ceil(64)];
                for (k, _) in named.iter().enumerate().filter(|(_, kind)| kind.is_some()) {
                    named_bits[k / 64] |= 1 << (k % 64);
                }
                let half_dwords: Vec<u32> = host.half_views.iter().filter(|h| h.0 == slot).map(|h| h.1).collect();
                let mut halves: Vec<u32> = half_dwords.iter().map(|d| d / 8).collect();
                halves.sort_unstable();
                halves.dedup();
                TablePlan {
                    slot,
                    used,
                    named,
                    named_bits,
                    indexed: host.root_indexed_views.iter().filter(|v| v.table_slot == slot).copied().collect(),
                    halves,
                    half_dwords,
                    slot_bits: {
                        let mut bits = Vec::new();
                        let bounded = table_used.iter().filter(|u| lookup && u.slot == slot && srv(u, 64))
                            .map(|u| (slot, u.table_offset_dwords / 8));
                        for v in host.slot_views.iter().copied()
                            .filter(|v| v.0 == slot && v.1 != cinder_shader::emit::EVERY_ENTRY).chain(bounded) {
                            let at = v.1 as usize / 64;
                            if bits.len() <= at {
                                bits.resize(at + 1, 0u64);
                            }
                            bits[at] |= 1 << (v.1 % 64);
                        }
                        bits
                    },
                    every_slot: host.slot_views.contains(&(slot, cinder_shader::emit::EVERY_ENTRY)),
                    #[cfg(feature = "diagnostics")]
                    constant_reads: host
                        .constant_reads
                        .iter()
                        .filter(|r| r.0 == slot)
                        .map(|&(_, dword, end, computed)| (dword, end, computed))
                        .collect(),
                }
            })
            .collect();
        let words = host.user_data.iter().any(|u| u.root == RootType::Other(cinder_shader::emit::USER_TABLE_WORD));
        Plan {
            // Lists also for a program that reads some of their words only
            // from its user data (`USER_TABLE_WORD`): building them is what
            // makes the views they name readable and what the words come from.
            lists: host.root_srvs.contains(&SLOT_TABLES) || words,
            words,
            memory: host.root_srvs.contains(&SLOT_MEMORY),
            structures: host.root_srvs.iter().any(|&s| sites::is_rtas_slot(s)),
            biased,
            structure_user,
            table_used,
            tables,
        }
    }

    /// Whether the shader adds the early bytes of root SRV `slot`'s raw view.
    pub(crate) fn biased(&self, slot: u8) -> bool {
        self.biased[usize::from(slot / 64)] & 1 << (slot % 64) != 0
    }
}

impl Stage {
    pub(crate) fn translated(&self) -> &Translated {
        if self.fallback {
            self.shader.unreplaced_translated()
        } else if self.quad {
            self.shader.quad_translated()
        } else {
            self.shader.translated()
        }
        .expect("host pipelines are made from translated shaders")
    }
}

pub(crate) struct HostPipeline {
    /// A compute pipeline (else graphics).
    pub(crate) compute: bool,
    /// A mesh pipeline (graphics without vertex input).
    pub(crate) mesh: bool,
    pub(crate) pso: ID3D12PipelineState,
    pub(crate) root: ID3D12RootSignature,
    /// Vertex, then pixel stage, or the compute stage.
    pub(crate) stages: Vec<Stage>,
    /// The vertex buffer slots it reads (bit per slot).
    pub(crate) slots: u32,
    pub(crate) inputs: Vec<Input>,
    /// Has the geometry stage that completes the console's rectangles
    /// (`cinder_shader::emit::rect_list_gs`): its rectangle draws go out
    /// as the title gives them, three vertices a rectangle.
    pub(crate) rects: bool,
    /// Its shaders, for reports of slow submissions.
    pub(crate) name: String,
    /// Its depth, stencil, cull and blend state in short, for the frame
    /// listing (empty for compute).
    #[cfg_attr(not(feature = "diagnostics"), allow(dead_code))]
    pub(crate) state: String,
    /// The title's sample count and sample mask for it (1 and all enabled for
    /// compute): what the quad sample mask is compared with
    /// (`crate::draw::State::quad_class`).
    pub(crate) samples: u32,
    pub(crate) sample_mask: u32,
    /// A quad mask variant (`super::quad_pipeline`) of a title pipeline with
    /// no pixel stage, which it was given (`super::quad_mask_stage`).
    pub(crate) quad_stage: bool,
    /// What the card's time spent in it goes under (`crate::cardzones::pipeline`): made at its
    /// first mark and kept for the run.
    pub(crate) card_name: std::sync::OnceLock<&'static str>,
}

/// How [`with_rect_fallback`] ended.
#[derive(Debug)]
enum Fallback<T> {
    /// Made, with the rectangle geometry stage if the `bool`.
    Made(T, bool),
    /// Its blob is on disk: not made now (`super::blobs::unless_on_disk`),
    /// and not refused.
    PassedOver,
    /// The host refused it.
    Refused(windows::core::Error),
}

/// A graphics pipeline by `make(with_gs)`: with the rectangle geometry
/// stage if `gs`, once more without it (after `retrying`) if the host
/// refused that. A creation `passed_over` says was passed over, the first
/// or the one without the geometry stage, is neither tried again nor
/// refused.
fn with_rect_fallback<T>(
    gs: bool,
    mut make: impl FnMut(bool) -> windows::core::Result<T>,
    passed_over: impl Fn() -> bool,
    retrying: impl FnOnce(),
) -> Fallback<T> {
    let made = make(gs);
    if made.is_err() && passed_over() {
        return Fallback::PassedOver;
    }
    let (made, gs) = match made {
        Err(_) if gs => {
            retrying();
            (make(false), false)
        }
        made => (made, gs),
    };
    match made {
        Ok(pso) => Fallback::Made(pso, gs),
        Err(_) if passed_over() => Fallback::PassedOver,
        Err(e) => Fallback::Refused(e),
    }
}

/// Logs a pipeline that gets no host pipeline, once per reason.
fn refuse(reason: &'static str, shaders: &[Arc<Shader>]) -> Option<HostPipeline> {
    static SEEN: std::sync::Mutex<Vec<&str>> = std::sync::Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if !seen.contains(&reason) {
        seen.push(reason);
        tracing::warn!(?shaders, "host pipeline: none for this pipeline, {reason}");
    }
    None
}

/// A stage considered for mesh-to-pixel signature linking: its console
/// container, its cached translation's bindings and whether that is a
/// replacement's (`crate::shader_replace`).
struct LinkStage<'a> {
    container: &'a [u8],
    host: &'a cinder_shader::emit::HostShader,
    replaced: bool,
}

/// Whether `HostPipeline::new` links a mesh program to its pixel stage
/// ([`link_mesh_stages`]): a mesh pipeline with a pixel stage of the title's
/// own (not the quad mask variant's synthetic one, which reads no mesh
/// outputs), unless `CINDER_MESH_LINK=0` (or `LARP_MESH_LINK=0`) turns it off.
fn mesh_link_wanted(mesh: bool, stages: usize, synthetic_pixel: bool, switch: Option<&str>) -> bool {
    let off = switch.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false"));
    mesh && stages == 2 && !synthetic_pixel && !off
}

/// `CINDER_MESH_LINK` (compat fallback `LARP_MESH_LINK`), read once.
fn mesh_link_switch() -> Option<&'static str> {
    static SWITCH: OnceLock<Option<String>> = OnceLock::new();
    SWITCH
        .get_or_init(|| {
            std::env::var("CINDER_MESH_LINK")
                .or_else(|_| std::env::var("LARP_MESH_LINK"))
                .ok()
        })
        .as_deref()
}

/// What [`link_mesh_stages`] gives.
#[derive(Debug, PartialEq)]
enum MeshLink {
    /// The cached mesh form already exports what the pixel stage reads.
    Unchanged,
    /// The relinked mesh DXIL and, when it was relinked too, the pixel stage's.
    Linked(Arc<[u8]>, Option<Arc<[u8]>>),
    /// A relink changed a stage's binding ABI: no host pipeline.
    Refused(&'static str),
    /// A relink did not translate: no host pipeline.
    Failed,
}

/// Oversized mesh programs are cached in a depth-only form (only the system
/// values: `mesh_prologue` in `cinder-shader`), which a color pipeline's pixel
/// stage cannot link against (D3D12 error 666, "Signatures between stages are
/// incompatible"; `vodka-rdna #482`). The mesh program is translated again
/// with the outputs its pixel stage reads (`cinder_shader::emit::link_mesh`),
/// and the pixel program with the inputs it reads only (`link_pixel`). Both
/// must keep the cached translation's bindings, which the root signature is
/// made from.
fn link_mesh_stages(
    mesh: LinkStage<'_>,
    mesh_dxil: &[u8],
    pixel: LinkStage<'_>,
    pixel_dxil: &[u8],
    masked: bool,
    link_mesh: impl FnOnce(&[u8], &[u8], &[u8]) -> Result<Option<cinder_shader::emit::HostShader>, String>,
    link_pixel: impl FnOnce(&[u8], bool) -> Result<cinder_shader::emit::HostShader, String>,
) -> MeshLink {
    if mesh.replaced || mesh.container.is_empty() {
        return MeshLink::Unchanged;
    }
    let mut linked = match link_mesh(mesh.container, mesh_dxil, pixel_dxil) {
        Ok(None) => return MeshLink::Unchanged,
        Ok(Some(linked)) => linked,
        Err(error) => {
            tracing::warn!(%error, "host mesh pipeline: mesh signature link failed");
            return MeshLink::Failed;
        }
    };
    let mesh_bytes: Arc<[u8]> = Arc::from(std::mem::take(&mut linked.dxil));
    if !linked.same_abi(mesh.host) {
        return MeshLink::Refused("linked mesh binding ABI changed");
    }
    if pixel.replaced || pixel.container.is_empty() {
        return MeshLink::Linked(mesh_bytes, None);
    }
    let mut compact = match link_pixel(pixel.container, masked) {
        Ok(compact) => compact,
        Err(error) => {
            tracing::warn!(%error, "host mesh pipeline: pixel signature link failed");
            return MeshLink::Failed;
        }
    };
    let pixel_bytes: Arc<[u8]> = Arc::from(std::mem::take(&mut compact.dxil));
    if !compact.same_abi(pixel.host) {
        return MeshLink::Refused("linked pixel binding ABI changed");
    }
    MeshLink::Linked(mesh_bytes, Some(pixel_bytes))
}

impl HostPipeline {
    /// A host pipeline for vertex and pixel shaders with the graphics
    /// state `g`, or for one compute shader. With `quad`, the quad mask
    /// variant of the graphics one (`super::quad_pipeline`).
    pub(crate) fn new(key: &str, shaders: &[Arc<Shader>], g: Option<&GraphicsState>, quad: bool) -> Option<HostPipeline> {
        Self::build(key, shaders, g, quad, false)
    }

    fn build(
        key: &str,
        shaders: &[Arc<Shader>],
        g: Option<&GraphicsState>,
        quad: bool,
        fallback: bool,
    ) -> Option<HostPipeline> {
        if crate::host::device_lost() { return None; }
        let _zone = cinder_tracy::zone!("host pipeline", "{shaders:?}");
        // For the report when the host device is removed: what this thread
        // has on disk from here on.
        super::blobs::label(format!("{shaders:?}"));
        let find = |stage| shaders.iter().find(|s| s.stage == stage);
        let compute = match shaders {
            [cs] if cs.stage == "compute" => Some(cs),
            _ => None,
        };
        if compute.is_none()
            && shaders
                .iter()
                .any(|s| !matches!(s.stage, "vertex" | "pixel" | "mesh"))
        {
            return refuse(
                "only vertex, mesh, pixel and compute stages are translated",
                shaders,
            );
        }
        let mesh = find("mesh");
        if quad && compute.is_some() {
            return refuse("a quad mask variant of a compute pipeline", shaders);
        }
        // The variant's pixel stage where the pipeline has none.
        let quad_stage = match (quad, find("pixel"), mesh.or(find("vertex"))) {
            (true, None, Some(first)) => Some(super::quad_mask_stage(first)?),
            _ => None,
        };
        // Each stage, and whether it runs its program's quad mask variant.
        let stages = if let Some(cs) = compute {
            vec![(cs, D3D12_SHADER_VISIBILITY_ALL, false)]
        } else {
            let first = match (mesh, find("vertex")) {
                (Some(ms), _) => (ms, D3D12_SHADER_VISIBILITY_MESH, false),
                (None, Some(vs)) => (vs, D3D12_SHADER_VISIBILITY_VERTEX, false),
                (None, None) => return refuse("no vertex or mesh shader", shaders),
            };
            let mut stages = vec![first];
            stages.extend(find("pixel").map(|ps| (ps, D3D12_SHADER_VISIBILITY_PIXEL, quad)));
            stages.extend(quad_stage.as_ref().map(|ps| (ps, D3D12_SHADER_VISIBILITY_PIXEL, false)));
            stages
        };
        if mesh.is_some() && !host()?.mesh_shaders() {
            return refuse("the host GPU has no mesh shaders (or no shader model 6.6)", shaders);
        }
        let can_fallback = !fallback
            && stages
                .iter()
                .any(|&(s, _, q)| !q && s.translated().is_some_and(|t| t.replaced));
        let translation = |s, q| select_translation(s, q, fallback);
        fn select_translation(s: &Shader, q: bool, fallback: bool) -> Option<&Translated> {
            if fallback && !q && s.translated().is_some_and(|t| t.replaced) {
                s.unreplaced_translated()
            } else if q {
                s.quad_translated()
            } else {
                s.translated()
            }
        }
        for &(s, _, quad) in &stages {
            translation(s, quad)?;
        }
        let host = host()?;
        // The adapter does not change for the process: ask DXGI once, not
        // once per pipeline.
        static IS_AMD: OnceLock<bool> = OnceLock::new();
        let is_amd = *IS_AMD.get_or_init(|| host.is_amd());

        // The root signature the translated shaders' bindings define.
        let mut params: Vec<D3D12_ROOT_PARAMETER1> = Vec::new();
        // The ranges table parameters point at, alive until the root
        // signature is made.
        let mut ranges: Vec<Box<D3D12_DESCRIPTOR_RANGE1>> = Vec::new();
        let mut samplers = Vec::new();
        let mut bound = Vec::new();
        // Where the driver keeps the static samplers (`super::samplers`).
        let mut places = Vec::new();
        // On AMD, place every stage's user-data root constants ahead of all
        // root views so hot per-draw constants stay in the first user-data
        // SGPRs instead of spilling behind another stage's descriptors.
        let user_data = if constants_first(is_amd) {
            let wanted = stages
                .iter()
                .map(|&(shader, visibility, quad)| Some((translation(shader, quad)?.host.user_data_dwords(), visibility)))
                .collect::<Option<Vec<_>>>()?;
            hoist_user_data(&mut params, &wanted)
        } else {
            vec![None; stages.len()]
        };
        for (k, &(shader, visibility, quad)) in stages.iter().enumerate() {
            let translated = translation(shader, quad)?;
            let t = &translated.host;
            let stage_fallback = fallback && !quad && shader.translated().is_some_and(|t| t.replaced);
            let mut stage = Stage {
                shader: shader.clone(),
                user_data: user_data[k],
                root_cbvs: Vec::new(),
                root_srvs: Vec::new(),
                root_uavs: Vec::new(),
                walks_listed: !t.root_srvs.iter().any(|&s| cinder_shader::emit::sites::is_rtas_slot(s))
                    && u64::from_str_radix(&shader.hash, 16).is_ok_and(cinder_shader::emit::sites::listed),
                heap_structures: !stage_fallback && crate::shader_replace::heap_structures(&shader.hash),
                quad,
                fallback: stage_fallback,
                plan: Plan::of(translated),
            };
            let dwords = t.user_data_dwords();
            if dwords > 0 && stage.user_data.is_none() {
                stage.user_data = Some((params.len() as u32, dwords));
                params.push(user_data_param(dwords, visibility));
            }
            for (slots, kind, out) in [
                (
                    &t.root_cbvs,
                    D3D12_ROOT_PARAMETER_TYPE_CBV,
                    &mut stage.root_cbvs,
                ),
                (
                    &t.root_srvs,
                    D3D12_ROOT_PARAMETER_TYPE_SRV,
                    &mut stage.root_srvs,
                ),
                (
                    &t.root_uavs,
                    D3D12_ROOT_PARAMETER_TYPE_UAV,
                    &mut stage.root_uavs,
                ),
            ] {
                for &slot in slots {
                    let uav = kind == D3D12_ROOT_PARAMETER_TYPE_UAV;
                    if tabled(kind, slot) {
                        ranges.push(Box::new(D3D12_DESCRIPTOR_RANGE1 {
                            RangeType: if uav {
                                D3D12_DESCRIPTOR_RANGE_TYPE_UAV
                            } else {
                                D3D12_DESCRIPTOR_RANGE_TYPE_SRV
                            },
                            NumDescriptors: 1,
                            BaseShaderRegister: u32::from(slot),
                            RegisterSpace: ROOT_CBV_SPACE,
                            Flags: D3D12_DESCRIPTOR_RANGE_FLAG_DESCRIPTORS_VOLATILE
                                | D3D12_DESCRIPTOR_RANGE_FLAG_DATA_VOLATILE,
                            OffsetInDescriptorsFromTableStart: 0,
                        }));
                        let range: *const D3D12_DESCRIPTOR_RANGE1 = &**ranges.last()?;
                        out.push((slot, params.len() as u32));
                        params.push(D3D12_ROOT_PARAMETER1 {
                            ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                            Anonymous: D3D12_ROOT_PARAMETER1_0 {
                                DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE1 {
                                    NumDescriptorRanges: 1,
                                    pDescriptorRanges: range,
                                },
                            },
                            ShaderVisibility: visibility,
                        });
                        continue;
                    }
                    out.push((slot, params.len() as u32));
                    params.push(D3D12_ROOT_PARAMETER1 {
                        ParameterType: kind,
                        Anonymous: D3D12_ROOT_PARAMETER1_0 {
                            Descriptor: D3D12_ROOT_DESCRIPTOR1 {
                                ShaderRegister: u32::from(slot),
                                RegisterSpace: ROOT_CBV_SPACE,
                                Flags: root_descriptor_flags(kind, slot),
                            },
                        },
                        ShaderVisibility: visibility,
                    });
                }
            }
            places.extend(super::samplers::places(&host.device, &t.static_samplers));
            for (n, s) in t.static_samplers.iter().enumerate() {
                samplers.push(D3D12_STATIC_SAMPLER_DESC {
                    Filter: D3D12_FILTER(s.filter as i32),
                    AddressU: D3D12_TEXTURE_ADDRESS_MODE(s.address[0] as i32),
                    AddressV: D3D12_TEXTURE_ADDRESS_MODE(s.address[1] as i32),
                    AddressW: D3D12_TEXTURE_ADDRESS_MODE(s.address[2] as i32),
                    MipLODBias: s.mip_lod_bias,
                    MaxAnisotropy: s.max_anisotropy,
                    ComparisonFunc: D3D12_COMPARISON_FUNC(s.comparison as i32),
                    BorderColor: D3D12_STATIC_BORDER_COLOR(s.border as i32),
                    MinLOD: s.min_lod,
                    MaxLOD: s.max_lod,
                    ShaderRegister: n as u32,
                    RegisterSpace: SAMPLER_SPACE,
                    ShaderVisibility: visibility,
                });
            }
            bound.push(stage);
        }
        if is_amd {
            note_root_cost(&params);
        }
        note_root_total(&params);
        let visible: Vec<D3D12_SHADER_VISIBILITY> = stages.iter().map(|&(_, v, _)| v).collect();
        let deny = if compute.is_some() || !deny_unused_stages(is_amd) {
            D3D12_ROOT_SIGNATURE_FLAG_NONE
        } else {
            denied_stages(&visible)
        };
        if crate::host::device_lost() { return None; }
        let (root, mut root_blob) = match root_signature(&host.device, &params, &samplers, compute.is_some(), deny) {
            Ok(root) => root,
            Err(e) if can_fallback => {
                tracing::warn!(
                    error = %e,
                    ?shaders,
                    "host root signature: refused with a shader replacement, retrying with the translation"
                );
                return Self::build(key, shaders, g, quad, true);
            }
            Err(e) => {
                tracing::warn!(error = %e, ?shaders, "host root signature: refused");
                return None;
            }
        };
        // Only names the cached blobs from here on.
        root_blob.extend(places);
        // Oversized mesh programs cached in depth-only form, relinked against
        // this pipeline's pixel stage (`link_mesh_stages`, `vodka-rdna #482`).
        let mut linked_dxils: [Option<Arc<[u8]>>; 2] = [None, None];
        if let Some(ms) =
            mesh.filter(|_| mesh_link_wanted(true, stages.len(), quad_stage.is_some(), mesh_link_switch()))
        {
            let (ps, _, masked) = stages[1];
            let (ms_t, ps_t) = (translation(ms, false)?, translation(ps, masked)?);
            let link = link_mesh_stages(
                LinkStage {
                    container: &ms.container,
                    host: &ms_t.host,
                    replaced: ms_t.replaced,
                },
                &ms_t.host.dxil,
                LinkStage {
                    container: &ps.container,
                    host: &ps_t.host,
                    replaced: ps_t.replaced,
                },
                &ps_t.host.dxil,
                masked,
                |original, cached, pixel| {
                    cinder_shader::emit::link_mesh(original, cached, pixel).map_err(|e| e.to_string())
                },
                |original, masked| {
                    cinder_shader::emit::link_pixel(original, masked).map_err(|e| e.to_string())
                },
            );
            match link {
                MeshLink::Unchanged => {}
                MeshLink::Linked(ms_dxil, ps_dxil) => {
                    tracing::debug!(?shaders, pixel = ps_dxil.is_some(), "host mesh pipeline: mesh outputs linked to the pixel stage");
                    linked_dxils[0] = Some(ms_dxil);
                    linked_dxils[1] = ps_dxil;
                }
                MeshLink::Refused(_) | MeshLink::Failed if can_fallback => {
                    tracing::warn!(?shaders, "mesh link failed with a replacement, retrying with the translation");
                    return Self::build(key, shaders, g, quad, true);
                }
                MeshLink::Refused(reason) => return refuse(reason, shaders),
                MeshLink::Failed => return None,
            }
        }
        // The same code as bytes for the pipeline's name on disk, borrowed
        // (a stage's DXIL runs to hundreds of kilobytes).
        let dxil = |i: usize| {
            if let Some(bytes) = linked_dxils.get(i).and_then(|x| x.as_deref()) {
                return bytes;
            }
            code_slice(stages.get(i).and_then(|&(s, _, quad)| translation(s, quad)))
        };
        let code = |i: usize| {
            let bytes = dxil(i);
            if bytes.is_empty() {
                D3D12_SHADER_BYTECODE::default()
            } else {
                D3D12_SHADER_BYTECODE {
                    pShaderBytecode: bytes.as_ptr().cast(),
                    BytecodeLength: bytes.len(),
                }
            }
        };
        if compute.is_some() {
            let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                // SAFETY: a borrowed pointer the description never releases.
                pRootSignature: unsafe { std::mem::transmute_copy(&root) },
                CS: code(0),
                ..Default::default()
            };
            let name = super::blobs::name("compute", &root_blob, &[dxil(0)], "");
            // Before the host compiles it: a crash in the driver's compiler
            // leaves this line without the "made" line after it.
            tracing::trace!(?shaders, "host pipeline: creating");
            let made = timed_pipeline(
                key,
                &name,
                "compute",
                // SAFETY: the description points at live data; the cached
                // blob outlives the call.
                |cached| unsafe {
                    host.device.CreateComputePipelineState(&*with_cached(&desc, cached, |d, c| d.CachedPSO = c))
                },
            );
            let pso = match made {
                Ok(pso) => pso,
                Err(_) if crate::host::device_lost() || super::blobs::passed_over() => return None,
                Err(e) if can_fallback => {
                    tracing::warn!(
                        error = %e,
                        ?shaders,
                        "host pipeline: refused with a shader replacement, retrying with the translation"
                    );
                    host.log_messages();
                    return Self::build(key, shaders, g, quad, true);
                }
                Err(e) => {
                    tracing::warn!(error = %e, ?shaders, "host pipeline: refused");
                    host.log_messages();
                    return None;
                }
            };
            tracing::trace!(?shaders, "host pipeline: made");
            crate::host::name(&pso, || format!("{shaders:?}"));
            return Some(HostPipeline {
                compute: true,
                mesh: false,
                pso,
                root,
                stages: bound,
                name: format!("{shaders:?}"),
                slots: 0,
                inputs: Vec::new(),
                rects: false,
                state: String::new(),
                samples: 1,
                sample_mask: u32::MAX,
                quad_stage: false,
                card_name: std::sync::OnceLock::new(),
            });
        }
        let Some(g) = g else {
            return refuse("graphics state not kept (plain description)", shaders);
        };
        let depth_bounds = if g.depth_bounds {
            if host.depth_bounds() {
                true
            } else {
                static SEEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
                if SEEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 4 {
                    tracing::warn!(
                        "depth bounds test: a pipeline enables it and the host GPU does not support it, its draws pass \
                         at every depth"
                    );
                }
                false
            }
        } else {
            false
        };
        // The variant's sample mask: all enabled, the quad mask in its place.
        let sample_mask = if quad { u32::MAX } else { g.sample_mask };
        if mesh.is_some() {
            let mut rasterizer = g.rasterizer;
            let pixel_hash = find("pixel").map(|s| s.hash.as_str());
            let mesh_hash = mesh.map(|s| s.hash.as_str());
            if wire_no_conservative_active_for(
                wire_no_conservative_mode(),
                cinder_shader::emit::host_is_rdna3(),
                mesh_hash,
                pixel_hash,
            ) && rasterizer.ConservativeRaster != D3D12_CONSERVATIVE_RASTERIZATION_MODE_OFF
            {
                rasterizer.ConservativeRaster = D3D12_CONSERVATIVE_RASTERIZATION_MODE_OFF;
                static LOGGED: std::sync::Once = std::sync::Once::new();
                LOGGED.call_once(|| {
                    tracing::info!(
                        mesh = ?mesh_hash,
                        pixel = ?pixel_hash,
                        "mesh pipeline: disabled conservative rasterization (CINDER_RDNA3_WIRE_NO_CONSERVATIVE)"
                    );
                });
            }
            let mesh_state = if quad {
                format!("{} quad mask", g.describe_with_rasterizer(&rasterizer))
            } else {
                g.describe_with_rasterizer(&rasterizer)
            };
            // "triangles": the stream names its topology (`mesh_pipeline`).
            let name = super::blobs::name("mesh triangles", &root_blob, &[dxil(0), dxil(1)], &mesh_state);
            // Before the host compiles it: a crash in the driver's compiler
            // leaves this line without the "made" line after it.
            tracing::trace!(?shaders, "host pipeline: creating");
            let pso = match mesh_pipeline(
                key,
                &host.device,
                &root,
                code(0),
                code(1),
                g,
                rasterizer,
                sample_mask,
                depth_bounds,
                &name,
            ) {
                Ok(pso) => pso,
                // Its blob is on disk: not made now (`super::blobs::unless_on_disk`).
                Err(_) if crate::host::device_lost() || super::blobs::passed_over() => return None,
                Err(e) if can_fallback => {
                    tracing::warn!(
                        error = %e,
                        ?shaders,
                        "host mesh pipeline: refused with a shader replacement, retrying with the translation"
                    );
                    host.log_messages();
                    return Self::build(key, shaders, Some(g), quad, true);
                }
                Err(e) => {
                    tracing::warn!(error = %e, ?shaders, "host mesh pipeline: refused");
                    host.log_messages();
                    return None;
                }
            };
            tracing::trace!(?shaders, "host mesh pipeline: made");
            crate::host::name(&pso, || format!("{shaders:?}"));
            return Some(HostPipeline {
                compute: false,
                mesh: true,
                pso,
                root,
                stages: bound,
                name: format!("{shaders:?}"),
                slots: 0,
                inputs: Vec::new(),
                rects: false,
                state: String::new(),
                samples: g.samples.Count.max(1),
                sample_mask: g.sample_mask,
                quad_stage: quad_stage.is_some(),
                card_name: std::sync::OnceLock::new(),
            });
        }

        let state = if quad { format!("{} quad mask", g.describe()) } else { g.describe() };
        // A pipeline the title makes for rectangles gets a geometry stage
        // that completes each one from the three vertices the vertex
        // shader made. Without it (refused here or by the host) the draws
        // fall back on what `draw` does for rectangles.
        let mut rect_gs = None;
        if g.topology.0 == RECTANGLES {
            let ps = stages.get(1).and_then(|&(s, _, quad)| translation(s, quad));
            let vs = &translation(stages[0].0, stages[0].2)?.host.dxil;
            match cinder_shader::emit::rect_list_gs(vs, ps.map(|t| &t.host.dxil[..])) {
                Ok(gs) => rect_gs = Some(gs),
                Err(e) => tracing::warn!(error = %e, ?shaders, "rectangle geometry stage: not made, the draws fall back"),
            }
        }
        let mut desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
            // SAFETY: a borrowed pointer the description never releases.
            pRootSignature: unsafe { std::mem::transmute_copy(&root) },
            VS: code(0),
            PS: code(1),
            GS: rect_gs.as_ref().map_or(D3D12_SHADER_BYTECODE::default(), |gs| {
                D3D12_SHADER_BYTECODE {
                    pShaderBytecode: gs.as_ptr().cast(),
                    BytecodeLength: gs.len(),
                }
            }),
            BlendState: host_blend(&g.blend, &g.targets),
            SampleMask: sample_mask,
            RasterizerState: g.rasterizer,
            DepthStencilState: g.depth,
            InputLayout: D3D12_INPUT_LAYOUT_DESC {
                pInputElementDescs: g.inputs.as_ptr(),
                NumElements: g.inputs.len() as u32,
            },
            IBStripCutValue: g.strip_cut,
            // The console's rectangle and quad types draw as triangles on
            // the host (see `draw`).
            PrimitiveTopologyType: match g.topology.0 {
                RECTANGLES | QUADS => D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                _ => g.topology,
            },
            NumRenderTargets: g.targets.NumRenderTargets,
            RTVFormats: g.targets.RTFormats,
            DSVFormat: g.depth_format,
            SampleDesc: g.samples,
            ..Default::default()
        };
        // A pipeline with the geometry stage has a name of its own on
        // disk; the others keep theirs.
        let name = |gs: Option<&Vec<u8>>| match gs {
            Some(gs) => super::blobs::name("graphics rectangles", &root_blob, &[dxil(0), dxil(1), &gs[..]], &state),
            None => super::blobs::name("graphics", &root_blob, &[dxil(0), dxil(1)], &state),
        };
        let make = |desc: &D3D12_GRAPHICS_PIPELINE_STATE_DESC, name: &str| {
            if depth_bounds {
                return graphics_depth_bounds_pipeline(key, &host.device, &root, desc, g.depth1(), name);
            }
            timed_pipeline(
                key,
                name,
                "graphics",
                // SAFETY: the description points at live data; the cached
                // blob outlives the call.
                |cached| unsafe {
                    host.device.CreateGraphicsPipelineState(&*with_cached(desc, cached, |d, c| d.CachedPSO = c))
                },
            )
        };
        // Before the host compiles it: a crash in the driver's compiler
        // leaves this line without the "made" line after it.
        tracing::trace!(?shaders, "host pipeline: creating");
        let made = with_rect_fallback(
            rect_gs.is_some(),
            |with_gs| {
                if !with_gs {
                    desc.GS = D3D12_SHADER_BYTECODE::default();
                }
                make(&desc, &name(rect_gs.as_ref().filter(|_| with_gs)))
            },
            || crate::host::device_lost() || super::blobs::passed_over(),
            || {
                tracing::warn!(?shaders, "host pipeline: refused with the rectangle geometry stage, made again without it");
                host.log_messages();
            },
        );
        let pso = match made {
            Fallback::Made(pso, with_gs) => {
                if !with_gs {
                    rect_gs = None;
                }
                pso
            }
            // Its blob is on disk: not made now (`super::blobs::unless_on_disk`).
            Fallback::PassedOver => return None,
            Fallback::Refused(e) if can_fallback => {
                tracing::warn!(
                    error = %e,
                    ?shaders,
                    "host pipeline: refused with a shader replacement, retrying with the translation"
                );
                host.log_messages();
                return Self::build(key, shaders, Some(g), quad, true);
            }
            Fallback::Refused(e) => {
                tracing::warn!(error = %e, ?shaders, "host pipeline: refused");
                host.log_messages();
                return None;
            }
        };
        tracing::trace!(?shaders, "host pipeline: made");
        crate::host::name(&pso, || format!("{shaders:?}"));
        tracing::trace!(
            ?shaders,
            depth = ?g.depth,
            depth_bounds,
            dsv = g.depth_format.0,
            targets = ?&g.targets.RTFormats[..g.targets.NumRenderTargets.min(8) as usize],
            blend = ?g.blend.RenderTarget[0],
            cull = g.rasterizer.CullMode.0,
            "host pipeline: graphics state"
        );
        Some(HostPipeline {
            compute: false,
            mesh: false,
            pso,
            root,
            stages: bound,
            name: format!("{shaders:?}"),
            slots: g.slots(),
            inputs: g.elements(),
            rects: rect_gs.is_some(),
            samples: g.samples.Count.max(1),
            sample_mask: g.sample_mask,
            quad_stage: quad_stage.is_some(),
            card_name: std::sync::OnceLock::new(),
            state: {
                let (d, r, b) = (&g.depth, &g.rasterizer, &g.blend.RenderTarget[0]);
                let face = |f: &D3D12_DEPTH_STENCILOP_DESC| {
                    format!(
                        "fail {} depth-fail {} pass {} func {}",
                        f.StencilFailOp.0, f.StencilDepthFailOp.0, f.StencilPassOp.0, f.StencilFunc.0
                    )
                };
                let bounds = if depth_bounds { " bounds true" } else { "" };
                format!(
                    "depth {} write {} func {}{bounds}; stencil {} read {:#x} write {:#x} front [{}] back [{}]; cull {} front-ccw {}; blend {} src {} dst {} op {} mask {:#x}",
                    d.DepthEnable.as_bool(),
                    d.DepthWriteMask.0,
                    d.DepthFunc.0,
                    d.StencilEnable.as_bool(),
                    d.StencilReadMask,
                    d.StencilWriteMask,
                    face(&d.FrontFace),
                    face(&d.BackFace),
                    r.CullMode.0,
                    r.FrontCounterClockwise.as_bool(),
                    b.BlendEnable.as_bool(),
                    b.SrcBlend.0,
                    b.DestBlend.0,
                    b.BlendOp.0,
                    b.RenderTargetWriteMask
                )
            },
        })
    }
}

// Include worker builds without changing the blob cache or attributing
// concurrent workers' driver calls to an unrelated waiting draw.
#[derive(Default)]
struct DriverTimes {
    cached: std::cell::Cell<std::time::Duration>,
    uncached: std::cell::Cell<std::time::Duration>,
}

impl DriverTimes {
    fn timed<T>(&self, cached: bool, call: impl FnOnce() -> T) -> T {
        let start = std::time::Instant::now();
        let result = call();
        self.add(cached, start.elapsed());
        result
    }

    fn add(&self, cached: bool, elapsed: std::time::Duration) {
        let counter = if cached { &self.cached } else { &self.uncached };
        counter.set(counter.get() + elapsed);
    }

    fn split(&self, total: std::time::Duration) -> [f64; 3] {
        let (cached, uncached) = (self.cached.get(), self.uncached.get());
        [cached, uncached, total.saturating_sub(cached + uncached)].map(|t| t.as_secs_f64() * 1000.0)
    }
}

// Accumulated driver CPU-thread wall times overlap. Count only actual
// creation callbacks, not manifest hits or pending jobs that never call D3D.
static WARM_DRIVER: [std::sync::atomic::AtomicU64; 5] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 5];

fn warm_callback<T>(cached: bool, create: impl FnOnce() -> T) -> T {
    use std::sync::atomic::Ordering::Relaxed;
    let start = std::time::Instant::now();
    let result = create();
    let us = start.elapsed().as_micros() as u64;
    WARM_DRIVER[usize::from(!cached)].fetch_add(us, Relaxed);
    WARM_DRIVER[2].fetch_add(1, Relaxed);
    if us >= 50_000 {
        WARM_DRIVER[3].fetch_add(1, Relaxed);
    }
    WARM_DRIVER[4].fetch_max(us, Relaxed);
    result
}

pub(super) fn warm_driver_report(elapsed: std::time::Duration, complete: bool) -> (std::time::Duration, u64) {
    let [cached, uncached, calls, slow, max] = WARM_DRIVER.each_ref().map(|c| c.load(std::sync::atomic::Ordering::Relaxed));
    tracing::info!(complete, wall_ms = elapsed.as_millis() as u64, calls, slow,
        cached_ms = cached / 1000, uncached_ms = uncached / 1000, peak_ms = max / 1000,
        "safe entry: menu driver calls");
    (std::time::Duration::from_micros(cached.saturating_add(uncached)), slow)
}

pub(super) static COMPILING: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

thread_local! {
    // The guard also covers translation and setup. Only a fault during an
    // actual create strands this thread's increment of COMPILING.
    pub(super) static IN_CREATE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn timed_pipeline(
    key: &str,
    name: &str,
    kind: &str,
    create: impl Fn(Option<&[u8]>) -> windows::core::Result<ID3D12PipelineState>,
) -> windows::core::Result<ID3D12PipelineState> {
    // Re-check for every cached attempt and uncached retry.
    let create = |blob: Option<&[u8]>| {
        struct Active;
        impl Drop for Active {
            fn drop(&mut self) {
                IN_CREATE.set(false);
                COMPILING.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
            }
        }
        COMPILING.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        IN_CREATE.set(true);
        let _active = Active;
        crate::host::if_device_alive(|| create(blob))
            .unwrap_or_else(|| Err(windows::core::Error::from(windows::Win32::Foundation::E_ABORT)))
    };
    if !super::make::in_world() {
        if super::make::holding_input() && super::make::safe_entry() {
            return super::blobs::pipeline(name, kind, |blob| warm_callback(blob.is_some(), || create(blob)));
        }
        return super::blobs::pipeline(name, kind, create);
    }
    let costs = DriverTimes::default();
    let start = std::time::Instant::now();
    let result = super::blobs::pipeline(name, kind, |blob| costs.timed(blob.is_some(), || create(blob)));
    let elapsed = start.elapsed();
    if elapsed >= super::make::SLOW_BUILD {
        let [cached, uncached, other] = costs.split(elapsed);
        tracing::info!(
            tid = crate::host::thread_id(), kind, blob_key = name, pso = %key,
            "pipeline: slow creation in play cached_driver_ms={cached:.2} uncached_driver_ms={uncached:.2} other_ms={other:.2}"
        );
    }
    result
}

#[cfg(test)]
#[test]
fn driver_times_include_cached_failure_and_fallback_separately() {
    use std::time::Duration;
    let costs = DriverTimes::default();
    costs.add(true, Duration::from_millis(2));
    costs.add(false, Duration::from_millis(100));
    assert_eq!(costs.split(Duration::from_millis(105)), [2.0, 100.0, 3.0]);
    assert_eq!(costs.split(Duration::ZERO)[2], 0.0);
    assert_eq!(costs.timed(true, || Err::<(), _>(7)), Err(7));
}

/// The host's cached pipeline in `cached` (none: an empty one), as a
/// description or a stream gives it at creation (`pipeline::blobs`).
fn cached_pso(cached: Option<&[u8]>) -> D3D12_CACHED_PIPELINE_STATE {
    cached.map_or(D3D12_CACHED_PIPELINE_STATE::default(), |bytes| D3D12_CACHED_PIPELINE_STATE {
        pCachedBlob: bytes.as_ptr().cast(),
        CachedBlobSizeInBytes: bytes.len(),
    })
}

/// A copy of `desc` with `cached` set in it by `set` (`pipeline::blobs`).
/// Bit for bit, and never dropped: the description's root signature is a
/// borrowed pointer that neither copy releases.
fn with_cached<D>(
    desc: &D,
    cached: Option<&[u8]>,
    set: impl FnOnce(&mut D, D3D12_CACHED_PIPELINE_STATE),
) -> std::mem::ManuallyDrop<D> {
    // SAFETY: a plain description; the copy is never dropped (above).
    let mut copy = std::mem::ManuallyDrop::new(unsafe { std::ptr::read(desc) });
    set(&mut copy, cached_pso(cached));
    copy
}

/// A stream subobject: its type, then its description, pointer-aligned.
#[repr(C, align(8))]
struct Sub<T>(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE, T);

fn stream_pipeline<S>(
    key: &str,
    device: &ID3D12Device,
    stream: &mut S,
    name: &str,
    kind: &str,
) -> windows::core::Result<ID3D12PipelineState> {
    use windows::core::Interface;
    /// The stream with a cached pipeline after its subobjects
    /// (`pipeline::blobs`).
    #[repr(C)]
    struct Cached<S> {
        stream: std::mem::ManuallyDrop<S>,
        cached: Sub<D3D12_CACHED_PIPELINE_STATE>,
    }
    let desc = D3D12_PIPELINE_STATE_STREAM_DESC {
        SizeInBytes: size_of::<S>(),
        pPipelineStateSubobjectStream: std::ptr::from_mut(stream).cast(),
    };
    let cast;
    let device = match device2(device) {
        Some(device) => device,
        None => {
            cast = device.cast::<ID3D12Device2>()?;
            &cast
        }
    };
    timed_pipeline(
        key,
        name,
        kind,
        |cached| match cached {
            // SAFETY: the stream holds whole subobjects pointing at live data.
            None => unsafe { device.CreatePipelineState(&desc) },
            Some(_) => {
                let mut with = Cached {
                    // SAFETY: subobjects of plain data and borrowed
                    // pointers, copied bit for bit and never dropped.
                    stream: std::mem::ManuallyDrop::new(unsafe { std::ptr::read(&*stream) }),
                    cached: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_CACHED_PSO, cached_pso(cached)),
                };
                let desc = D3D12_PIPELINE_STATE_STREAM_DESC {
                    SizeInBytes: size_of::<Cached<S>>(),
                    pPipelineStateSubobjectStream: std::ptr::from_mut(&mut with).cast(),
                };
                // SAFETY: as above; the cached blob outlives the call.
                unsafe { device.CreatePipelineState(&desc) }
            }
        },
    )
}

/// The host device's `ID3D12Device2`, asked of it once rather than at each
/// stream pipeline (mesh pipelines and those with the depth bounds test).
/// Shared between threads: D3D12 devices are free-threaded (as `make`'s
/// `Pending` relies on), and the binding marks the interface `Send + Sync`.
struct Device2(ID3D12Device2);

/// The `ID3D12Device2` of `device` if it is the device the first stream
/// pipeline was made on and has one; `None` for any other (a test's second
/// device), whose caller asks it afresh. The kept interface holds a
/// reference on that device, so its address is never reused by another.
fn device2(device: &ID3D12Device) -> Option<&'static ID3D12Device2> {
    use windows::core::Interface;
    static DEVICE2: OnceLock<(usize, Option<Device2>)> = OnceLock::new();
    let raw = device.as_raw() as usize;
    let (saved, device2) = DEVICE2.get_or_init(|| (raw, device.cast::<ID3D12Device2>().ok().map(Device2)));
    if *saved == raw { device2.as_ref().map(|d| &d.0) } else { None }
}

/// A graphics pipeline enabling the depth bounds test: `D3D12_GRAPHICS_PIPELINE_STATE_DESC`
/// has no field for `DepthBoundsTestEnable`, so it is created and loaded as a
/// pipeline-state stream with `DEPTH_STENCIL1`.
fn graphics_depth_bounds_pipeline(
    key: &str,
    device: &ID3D12Device,
    root: &ID3D12RootSignature,
    d: &D3D12_GRAPHICS_PIPELINE_STATE_DESC,
    depth: D3D12_DEPTH_STENCIL_DESC1,
    name: &str,
) -> windows::core::Result<ID3D12PipelineState> {
    use windows::core::Interface;
    #[repr(C)]
    struct Stream {
        root: Sub<*mut std::ffi::c_void>,
        vs: Sub<D3D12_SHADER_BYTECODE>,
        ps: Sub<D3D12_SHADER_BYTECODE>,
        blend: Sub<D3D12_BLEND_DESC>,
        mask: Sub<u32>,
        raster: Sub<D3D12_RASTERIZER_DESC>,
        depth: Sub<D3D12_DEPTH_STENCIL_DESC1>,
        input: Sub<D3D12_INPUT_LAYOUT_DESC>,
        strip_cut: Sub<D3D12_INDEX_BUFFER_STRIP_CUT_VALUE>,
        topology: Sub<D3D12_PRIMITIVE_TOPOLOGY_TYPE>,
        targets: Sub<D3D12_RT_FORMAT_ARRAY>,
        dsv: Sub<DXGI_FORMAT>,
        samples: Sub<DXGI_SAMPLE_DESC>,
    }
    #[repr(C)]
    struct StreamGs {
        base: Stream,
        gs: Sub<D3D12_SHADER_BYTECODE>,
    }
    let targets = D3D12_RT_FORMAT_ARRAY {
        RTFormats: d.RTVFormats,
        NumRenderTargets: d.NumRenderTargets,
    };
    let base = Stream {
        root: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_ROOT_SIGNATURE, root.as_raw()),
        vs: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_VS, d.VS),
        ps: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PS, d.PS),
        blend: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_BLEND, d.BlendState),
        mask: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_SAMPLE_MASK, d.SampleMask),
        raster: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RASTERIZER, d.RasterizerState),
        depth: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL1, depth),
        input: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_INPUT_LAYOUT, d.InputLayout),
        strip_cut: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_IB_STRIP_CUT_VALUE, d.IBStripCutValue),
        topology: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PRIMITIVE_TOPOLOGY, d.PrimitiveTopologyType),
        targets: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RENDER_TARGET_FORMATS, targets),
        dsv: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL_FORMAT, d.DSVFormat),
        samples: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_SAMPLE_DESC, d.SampleDesc),
    };
    if d.GS.pShaderBytecode.is_null() {
        let mut stream = base;
        stream_pipeline(key, device, &mut stream, name, "graphics")
    } else {
        let mut stream = StreamGs {
            base,
            gs: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_GS, d.GS),
        };
        stream_pipeline(key, device, &mut stream, name, "graphics")
    }
}

/// A mesh pipeline from the title's graphics state: the pipeline-state
/// stream form (no input layout).
///
/// The stream names a triangle topology, which D3D12 does not need for a
/// mesh shader but the debug layer wants to agree with the shader (1323).
/// The translation makes triangle mesh shaders only (`mesh_prologue`
/// refuses others).
fn mesh_pipeline(
    key: &str,
    device: &ID3D12Device,
    root: &ID3D12RootSignature,
    ms: D3D12_SHADER_BYTECODE,
    ps: D3D12_SHADER_BYTECODE,
    g: &GraphicsState,
    rasterizer: D3D12_RASTERIZER_DESC,
    sample_mask: u32,
    depth_bounds: bool,
    name: &str,
) -> windows::core::Result<ID3D12PipelineState> {
    use windows::core::Interface;
    #[repr(C)]
    struct Stream<D> {
        root: Sub<*mut std::ffi::c_void>,
        ms: Sub<D3D12_SHADER_BYTECODE>,
        ps: Sub<D3D12_SHADER_BYTECODE>,
        blend: Sub<D3D12_BLEND_DESC>,
        mask: Sub<u32>,
        raster: Sub<D3D12_RASTERIZER_DESC>,
        depth: Sub<D>,
        targets: Sub<D3D12_RT_FORMAT_ARRAY>,
        dsv: Sub<DXGI_FORMAT>,
        samples: Sub<DXGI_SAMPLE_DESC>,
        topology: Sub<D3D12_PRIMITIVE_TOPOLOGY_TYPE>,
    }
    let build = |depth: Sub<_>| {
        let mut stream = Stream {
            root: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_ROOT_SIGNATURE, root.as_raw()),
            ms: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_MS, ms),
            ps: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PS, ps),
            blend: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_BLEND, host_blend(&g.blend, &g.targets)),
            mask: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_SAMPLE_MASK, sample_mask),
            raster: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RASTERIZER, rasterizer),
            depth,
            targets: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RENDER_TARGET_FORMATS, g.targets),
            dsv: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL_FORMAT, g.depth_format),
            samples: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_SAMPLE_DESC, g.samples),
            topology: Sub(
                D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PRIMITIVE_TOPOLOGY,
                D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
            ),
        };
        stream_pipeline(key, device, &mut stream, name, "mesh")
    };
    if depth_bounds {
        let mut stream = Stream {
            root: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_ROOT_SIGNATURE, root.as_raw()),
            ms: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_MS, ms),
            ps: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PS, ps),
            blend: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_BLEND, host_blend(&g.blend, &g.targets)),
            mask: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_SAMPLE_MASK, sample_mask),
            raster: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RASTERIZER, rasterizer),
            depth: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL1, g.depth1()),
            targets: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_RENDER_TARGET_FORMATS, g.targets),
            dsv: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL_FORMAT, g.depth_format),
            samples: Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_SAMPLE_DESC, g.samples),
            topology: Sub(
                D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_PRIMITIVE_TOPOLOGY,
                D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
            ),
        };
        stream_pipeline(key, device, &mut stream, name, "mesh")
    } else {
        build(Sub(D3D12_PIPELINE_STATE_SUBOBJECT_TYPE_DEPTH_STENCIL, g.depth))
    }
}

/// The bytes of a stage's shader code, borrowed from its translation (none
/// for an absent stage): what [`HostPipeline::new`]'s `code` points the
/// description at.
fn code_slice(t: Option<&Translated>) -> &[u8] {
    t.map_or(&[], |t| &t.host.dxil[..])
}

/// Root-descriptor flags for a non-tabled root parameter (`LarpCity #5497`):
/// - Provably read-only layer metadata root SRVs (`SLOT_STRIDES`, `SLOT_SHIFTS`)
///   use `DATA_STATIC_WHILE_SET_AT_EXECUTE` (their entries cannot mutate while an
///   executing command list reads them without racing the descriptor heap itself),
///   letting drivers (notably AMD `amdxc64`) cache metadata loads in scalar cache
///   without volatile coherence overhead.
/// - Title root CBVs (`D3D12_ROOT_PARAMETER_TYPE_CBV`) stay `DATA_VOLATILE`
///   because 256B-aligned title CBVs can bind GPU-owned `shadow.buffer` memory
///   written by compute/copies while graphics root CBVs stay bound across `Sent`
///   deduplication.
/// - `SLOT_MEMORY` stays `DATA_VOLATILE` because `memory.rs` mutates the shared
///   CPU-mapped directory buffer concurrently while earlier lists run.
/// - Title root SRVs, ray-tracing TLAS SRVs (`SLOT_RTAS + k`), and all UAVs
///   stay `DATA_VOLATILE`.
fn root_descriptor_flags(
    kind: D3D12_ROOT_PARAMETER_TYPE,
    slot: u8,
) -> D3D12_ROOT_DESCRIPTOR_FLAGS {
    match kind {
        D3D12_ROOT_PARAMETER_TYPE_SRV
            if matches!(
                slot,
                cinder_shader::emit::SLOT_STRIDES | cinder_shader::emit::SLOT_SHIFTS
            ) =>
        {
            D3D12_ROOT_DESCRIPTOR_FLAG_DATA_STATIC_WHILE_SET_AT_EXECUTE
        }
        _ => D3D12_ROOT_DESCRIPTOR_FLAG_DATA_VOLATILE,
    }
}

/// Whether a stage's root view `slot` of `kind` is a one-view table (one root
/// dword) rather than a root descriptor (two). A table: the title's root UAVs,
/// a view of the buffer's host copy whose size bounds the shader's writes, and
/// our table lists (`SLOT_TABLES`), which the view of the scratch chunk bounds.
/// Everything else is a root descriptor: the title's root SRVs and constant
/// views, at their bytes in the host copy (`crate::draw`), and ours (the tables
/// of strides and of raw view shifts, the directory of title memory by address
/// and its fault notes, ray tracing's).
fn tabled(kind: D3D12_ROOT_PARAMETER_TYPE, slot: u8) -> bool {
    if kind == D3D12_ROOT_PARAMETER_TYPE_UAV {
        !(slot == cinder_shader::emit::SLOT_FAULTS
            || slot == cinder_shader::emit::sites::SLOT_RT_COUNTS
            || crate::rt::is_positions_slot(slot))
    } else {
        kind == D3D12_ROOT_PARAMETER_TYPE_SRV && slot == cinder_shader::emit::SLOT_TABLES
    }
}

fn user_data_param(dwords: u32, visibility: D3D12_SHADER_VISIBILITY) -> D3D12_ROOT_PARAMETER1 {
    D3D12_ROOT_PARAMETER1 {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
        Anonymous: D3D12_ROOT_PARAMETER1_0 {
            Constants: D3D12_ROOT_CONSTANTS {
                ShaderRegister: 0,
                RegisterSpace: USER_DATA_SPACE,
                Num32BitValues: dwords,
            },
        },
        ShaderVisibility: visibility,
    }
}

/// Pushes one user-data root constants parameter per stage of `stages`
/// (`(dwords, visibility)`, none where `dwords == 0`) onto `params`, before
/// any root view, and returns each stage's `(root index, dwords)`.
pub(crate) fn hoist_user_data(
    params: &mut Vec<D3D12_ROOT_PARAMETER1>,
    stages: &[(u32, D3D12_SHADER_VISIBILITY)],
) -> Vec<Option<(u32, u32)>> {
    stages
        .iter()
        .map(|&(dwords, visibility)| {
            (dwords > 0).then(|| {
                let at = params.len() as u32;
                params.push(user_data_param(dwords, visibility));
                (at, dwords)
            })
        })
        .collect()
}

/// On AMD (`is_amd()`), place every stage's user-data root constants ahead of
/// any stage's root views. Temporary A/B kill-switch `CINDER_ROOT_CONSTANTS_FIRST=0`
/// disables this for comparison; remove the env var once RX 9070 XT A/B confirms
/// the win. Never enabled when `!is_amd`.
fn constants_first(is_amd: bool) -> bool {
    static DISABLED: OnceLock<bool> = OnceLock::new();
    is_amd && !*DISABLED.get_or_init(|| std::env::var_os("CINDER_ROOT_CONSTANTS_FIRST").is_some_and(|v| v == "0"))
}

/// On AMD (`is_amd()`), set `D3D12_ROOT_SIGNATURE_FLAG_DENY_*_SHADER_ROOT_ACCESS`
/// for graphics stages absent from the pipeline. Temporary A/B kill-switch
/// `CINDER_ROOT_DENY_UNUSED=0` disables this for comparison; remove the env var
/// once RX 9070 XT A/B confirms the win. Never enabled when `!is_amd`.
fn deny_unused_stages(is_amd: bool) -> bool {
    static DISABLED: OnceLock<bool> = OnceLock::new();
    is_amd && !*DISABLED.get_or_init(|| std::env::var_os("CINDER_ROOT_DENY_UNUSED").is_some_and(|v| v == "0"))
}

/// Root dwords one AMD graphics stage can take before the driver spills the
/// rest of its root arguments to memory: an estimate of the user-data SGPRs
/// left after the ones the driver keeps for itself (heap bases, spill table
/// pointer), not a documented limit. It only drives the debug note in
/// `note_root_cost`.
const ROOT_DWORD_BUDGET: u32 = 13;

/// `(total_dwords, max_stage_dwords)` across `params` using D3D12 root cost
/// rules (constants = `Num32BitValues`, descriptor table = 1, root view = 2).
pub(crate) fn root_cost(params: &[D3D12_ROOT_PARAMETER1]) -> (u32, u32) {
    let mut total = 0u32;
    let mut all = 0u32;
    let mut vs = 0u32;
    let mut ms = 0u32;
    let mut ps = 0u32;
    for p in params {
        // SAFETY: `ParameterType` selects the active union field.
        let cost = unsafe {
            match p.ParameterType {
                D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS => p.Anonymous.Constants.Num32BitValues,
                D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE => 1,
                _ => 2,
            }
        };
        total += cost;
        match p.ShaderVisibility {
            D3D12_SHADER_VISIBILITY_ALL => all += cost,
            D3D12_SHADER_VISIBILITY_VERTEX => vs += cost,
            D3D12_SHADER_VISIBILITY_MESH => ms += cost,
            D3D12_SHADER_VISIBILITY_PIXEL => ps += cost,
            // Translated pipelines give geometry, hull, domain and
            // amplification no root parameter of their own, so the
            // per-stage maximum leaves them out; they still count in `total`.
            _ => {}
        }
    }
    let most = all + vs.max(ms).max(ps);
    (total, most)
}

/// The largest root signature made, in dwords, said when it grows past 48;
/// one past the 64 D3D12 allows (the pipeline then fails) is a warning. The
/// translator keeps each stage's user data under a cap (`user_words_cap`)
/// chosen so that this does not happen.
fn note_root_total(params: &[D3D12_ROOT_PARAMETER1]) {
    use std::sync::atomic::{AtomicU32, Ordering};
    static MOST: AtomicU32 = AtomicU32::new(48);
    let (total, _) = root_cost(params);
    if total > MOST.fetch_max(total, Ordering::Relaxed) {
        if total > 64 {
            tracing::warn!(total, "root signature: past the 64 dwords D3D12 allows, the pipeline fails");
        } else {
            tracing::info!(total, "root signature: the largest so far, in dwords of 64");
        }
    }
}

fn note_root_cost(params: &[D3D12_ROOT_PARAMETER1]) {
    use std::sync::atomic::{AtomicU64, Ordering};
    static PIPELINES: AtomicU64 = AtomicU64::new(0);
    static OVER_BUDGET: AtomicU64 = AtomicU64::new(0);
    let n = PIPELINES.fetch_add(1, Ordering::Relaxed) + 1;
    let (total, most) = root_cost(params);
    if most > ROOT_DWORD_BUDGET {
        let over = OVER_BUDGET.fetch_add(1, Ordering::Relaxed) + 1;
        if over.is_power_of_two() {
            tracing::debug!(
                total_dwords = total,
                max_stage_dwords = most,
                budget = ROOT_DWORD_BUDGET,
                over_budget = over,
                pipelines = n,
                "amd root signature exceeds 13-dword user-data budget"
            );
        }
    }
}

/// The stages a graphics root signature denies root access to: those no
/// translated pipeline runs (hull, domain, amplification), plus any of vertex,
/// mesh, and pixel absent from `visible`. Geometry access is kept because
/// `rect_list_gs` may be attached after the root signature is created.
pub(crate) fn denied_stages(visible: &[D3D12_SHADER_VISIBILITY]) -> D3D12_ROOT_SIGNATURE_FLAGS {
    let mut deny = D3D12_ROOT_SIGNATURE_FLAG_DENY_HULL_SHADER_ROOT_ACCESS
        | D3D12_ROOT_SIGNATURE_FLAG_DENY_DOMAIN_SHADER_ROOT_ACCESS
        | D3D12_ROOT_SIGNATURE_FLAG_DENY_AMPLIFICATION_SHADER_ROOT_ACCESS;
    for (stage, flag) in [
        (D3D12_SHADER_VISIBILITY_VERTEX, D3D12_ROOT_SIGNATURE_FLAG_DENY_VERTEX_SHADER_ROOT_ACCESS),
        (D3D12_SHADER_VISIBILITY_MESH, D3D12_ROOT_SIGNATURE_FLAG_DENY_MESH_SHADER_ROOT_ACCESS),
        (D3D12_SHADER_VISIBILITY_PIXEL, D3D12_ROOT_SIGNATURE_FLAG_DENY_PIXEL_SHADER_ROOT_ACCESS),
    ] {
        if !visible.contains(&stage) {
            deny |= flag;
        }
    }
    deny
}

fn root_signature(
    device: &ID3D12Device,
    params: &[D3D12_ROOT_PARAMETER1],
    samplers: &[D3D12_STATIC_SAMPLER_DESC],
    compute: bool,
    deny: D3D12_ROOT_SIGNATURE_FLAGS,
) -> windows::core::Result<(ID3D12RootSignature, Vec<u8>)> {
    let input = if compute {
        D3D12_ROOT_SIGNATURE_FLAG_NONE
    } else {
        D3D12_ROOT_SIGNATURE_FLAG_ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT
    };
    let desc = D3D12_VERSIONED_ROOT_SIGNATURE_DESC {
        Version: windows::Win32::Graphics::Direct3D12::D3D_ROOT_SIGNATURE_VERSION_1_1,
        Anonymous: D3D12_VERSIONED_ROOT_SIGNATURE_DESC_0 {
            Desc_1_1: D3D12_ROOT_SIGNATURE_DESC1 {
                NumParameters: params.len() as u32,
                pParameters: params.as_ptr(),
                NumStaticSamplers: samplers.len() as u32,
                pStaticSamplers: samplers.as_ptr(),
                Flags: input
                    | D3D12_ROOT_SIGNATURE_FLAG_CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED
                    | D3D12_ROOT_SIGNATURE_FLAG_SAMPLER_HEAP_DIRECTLY_INDEXED
                    | deny,
            },
        },
    };
    // SAFETY: the description points at live arrays; the blob is read in
    // full before it is released.
    unsafe {
        let mut blob: Option<ID3DBlob> = None;
        let mut error: Option<ID3DBlob> = None;
        if let Err(e) = D3D12SerializeVersionedRootSignature(&desc, &mut blob, Some(&mut error)) {
            if let Some(error) = error {
                let text = std::slice::from_raw_parts(
                    error.GetBufferPointer().cast::<u8>(),
                    error.GetBufferSize(),
                );
                tracing::warn!("host root signature: not serialized: {}", String::from_utf8_lossy(text));
            }
            return Err(e);
        }
        let blob = blob.ok_or_else(windows::core::Error::empty)?;
        let bytes =
            std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
        Ok((cached_root(device, bytes)?, bytes.to_vec()))
    }
}

/// A root signature shared by every host pipeline whose serialized root
/// signature is the same. Made once, never changed after, and only read:
/// D3D12 root signatures are free-threaded immutable objects (as `make`'s
/// `Pending` relies on), and the binding marks the interface `Send + Sync`.
struct SharedRoot(ID3D12RootSignature);

/// The root signature `device` makes of the serialized `bytes`, made once
/// per device and bytes: many title pipelines translate to the same few
/// root signatures, and the host makes each anew otherwise. A failure is
/// not kept. Keyed by the device's address as well, so a second device (a
/// test's) never gets the first one's; the host itself makes one device for
/// the run (`crate::host::host`).
///
/// Keying by the raw address is sound although the map holds no reference
/// to the device itself: every root signature kept under an address is a
/// child of that device, and a D3D12 device child holds a reference on the
/// device that made it (`ID3D12DeviceChild::GetDevice` hands it back). The
/// entries are never removed, so a device with an entry here stays alive
/// for the process, and its address can never be freed and reused by
/// another device that would then be served the first one's root signatures.
fn cached_root(device: &ID3D12Device, bytes: &[u8]) -> windows::core::Result<ID3D12RootSignature> {
    use windows::core::Interface;
    type Roots = HashMap<usize, HashMap<Vec<u8>, SharedRoot>>;
    static ROOTS: LazyLock<RwLock<Roots>> = LazyLock::new(Default::default);
    let raw = device.as_raw() as usize;
    if let Some(root) = ROOTS.read().unwrap_or_else(|e| e.into_inner()).get(&raw).and_then(|roots| roots.get(bytes)) {
        return Ok(root.0.clone());
    }
    // Made outside the lock: the driver may take a while.
    // SAFETY: `bytes` is a whole serialized root signature.
    let made: ID3D12RootSignature = crate::host::if_device_alive(|| unsafe { device.CreateRootSignature(0, bytes) })
        .ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_ABORT))??;
    let mut roots = ROOTS.write().unwrap_or_else(|e| e.into_inner());
    // Another thread may have made the same one meanwhile: every caller
    // takes the one kept first.
    let kept = roots.entry(raw).or_default().entry(bytes.to_vec()).or_insert(SharedRoot(made));
    Ok(kept.0.clone())
}

#[cfg(test)]
mod cache_tests {
    use super::*;

    #[test]
    fn borrowed_code_names_blobs_as_copied_code_did() {
        let vs: Vec<u8> = (0..4096u32).map(|i| (i * 31 % 251) as u8).collect();
        let ps: Vec<u8> = (0..777u32).map(|i| (i * 7 % 13) as u8).collect();
        // The copies the names were made of before: a stage's bytes out of
        // its description, none for an absent stage.
        let copied = |code: Option<&[u8]>| -> Vec<u8> {
            let desc = code.map_or(D3D12_SHADER_BYTECODE::default(), |c| D3D12_SHADER_BYTECODE {
                pShaderBytecode: c.as_ptr().cast(),
                BytecodeLength: c.len(),
            });
            if desc.pShaderBytecode.is_null() {
                return Vec::new();
            }
            // SAFETY: points at `code`, alive here.
            unsafe { std::slice::from_raw_parts(desc.pShaderBytecode.cast::<u8>(), desc.BytecodeLength) }.to_vec()
        };
        let root = [9u8, 8, 7];
        let gs = [5u8; 33];
        for (kind, code, state) in [
            ("compute", vec![Some(&vs[..])], ""),
            ("graphics", vec![Some(&vs[..]), Some(&ps[..])], "state"),
            ("graphics", vec![Some(&vs[..]), None], "state"),
            ("mesh triangles", vec![Some(&ps[..]), Some(&vs[..])], "mesh state"),
        ] {
            let borrowed: Vec<&[u8]> = code.iter().map(|c| c.unwrap_or(&[])).collect();
            let copies: Vec<Vec<u8>> = code.iter().map(|&c| copied(c)).collect();
            let copies: Vec<&[u8]> = copies.iter().map(|c| &c[..]).collect();
            assert_eq!(
                super::super::blobs::name(kind, &root, &borrowed, state),
                super::super::blobs::name(kind, &root, &copies, state),
                "{kind}"
            );
            let mut with_gs = borrowed.clone();
            with_gs.push(&gs);
            let mut copies_gs = copies.clone();
            copies_gs.push(&gs);
            assert_eq!(
                super::super::blobs::name(kind, &root, &with_gs, state),
                super::super::blobs::name(kind, &root, &copies_gs, state),
            );
        }
        assert!(code_slice(None).is_empty());
    }

    /// A serialized root signature with `constants` root constants.
    fn serialized_root(constants: u32) -> Vec<u8> {
        let param = D3D12_ROOT_PARAMETER1 {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
            Anonymous: D3D12_ROOT_PARAMETER1_0 {
                Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: 0, Num32BitValues: constants },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        };
        let desc = D3D12_VERSIONED_ROOT_SIGNATURE_DESC {
            Version: D3D_ROOT_SIGNATURE_VERSION_1_1,
            Anonymous: D3D12_VERSIONED_ROOT_SIGNATURE_DESC_0 {
                Desc_1_1: D3D12_ROOT_SIGNATURE_DESC1 { NumParameters: 1, pParameters: &param, ..Default::default() },
            },
        };
        let mut blob: Option<ID3DBlob> = None;
        // SAFETY: the description points at `param`, alive here.
        unsafe {
            D3D12SerializeVersionedRootSignature(&desc, &mut blob, None).expect("serialized");
            let blob = blob.expect("blob");
            std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize()).to_vec()
        }
    }

    #[test]
    #[ignore = "requires a D3D12 hardware adapter and WARP"]
    fn root_signatures_and_device2_are_kept_per_device() {
        use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;
        use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter, IDXGIFactory4};
        use windows::core::Interface;
        let device = |adapter: Option<&windows::core::IUnknown>| {
            let mut device: Option<ID3D12Device> = None;
            // SAFETY: a plain device creation.
            unsafe { D3D12CreateDevice(adapter, D3D_FEATURE_LEVEL_11_0, &mut device) }.expect("device");
            device.expect("device")
        };
        let hardware = device(None);
        // SAFETY: plain DXGI calls.
        let warp: IDXGIAdapter = unsafe { CreateDXGIFactory1::<IDXGIFactory4>().expect("factory").EnumWarpAdapter() }
            .expect("WARP");
        let warp = device(Some(&warp.cast().expect("IUnknown")));
        // vkd3d-proton (cinder under Wine) hands back the hardware device for
        // the WARP adapter, so there is no second device to compare with.
        let two_devices = hardware.as_raw() != warp.as_raw();
        if !two_devices {
            eprintln!("WARP gave the hardware device itself; the cross-device checks are skipped");
        }

        let (four, eight) = (serialized_root(4), serialized_root(8));
        let a = cached_root(&hardware, &four).expect("made");
        let b = cached_root(&hardware, &four).expect("kept");
        assert_eq!(a.as_raw(), b.as_raw(), "one root signature per device and bytes");
        assert_ne!(a.as_raw(), cached_root(&hardware, &eight).expect("made").as_raw());
        if two_devices {
            let w = cached_root(&warp, &four).expect("made on WARP");
            assert_ne!(a.as_raw(), w.as_raw(), "another device makes its own");
            assert_eq!(
                w.as_raw(),
                cached_root(&warp, &four).expect("kept").as_raw()
            );
        }
        assert!(cached_root(&hardware, b"not a root signature").is_err());
        assert!(cached_root(&hardware, b"not a root signature").is_err(), "a failure is not kept");

        let first = device2(&hardware).expect("ID3D12Device2");
        assert!(std::ptr::eq(first, device2(&hardware).expect("kept")));
        if two_devices {
            assert!(device2(&warp).is_none(), "another device asks afresh");
        }
    }
}

#[cfg(test)]
mod quad_mask_tests {
    use super::*;

    /// A state that takes the quad mask: depth test on, depth format 20
    /// (`DXGI_FORMAT_D32_FLOAT_S8X24_UINT`), triangles, one sample.
    fn eligible() -> GraphicsState {
        let mut g = GraphicsState::default();
        g.depth.DepthEnable = true.into();
        g.depth_format = DXGI_FORMAT(20);
        g.topology = D3D12_PRIMITIVE_TOPOLOGY_TYPE(3);
        g.samples.Count = 1;
        g
    }

    #[test]
    fn takes_quad_mask_accepts_depth_tested_single_sample_triangles() {
        assert!(eligible().takes_quad_mask());
    }

    #[test]
    fn takes_quad_mask_rejects_each_other_case() {
        let mut g = eligible();
        g.depth.DepthEnable = false.into();
        assert!(!g.takes_quad_mask(), "depth test off");

        let mut g = eligible();
        g.depth_format = DXGI_FORMAT(40); // D32_FLOAT
        assert!(!g.takes_quad_mask(), "other depth format");
        g.depth_format = DXGI_FORMAT(0);
        assert!(!g.takes_quad_mask(), "no depth format");

        for topology in [0, 1, 2, 4] {
            let mut g = eligible();
            g.topology = D3D12_PRIMITIVE_TOPOLOGY_TYPE(topology);
            assert!(!g.takes_quad_mask(), "topology type {topology}");
        }

        for count in [2, 4, 8] {
            let mut g = eligible();
            g.samples.Count = count;
            assert!(!g.takes_quad_mask(), "{count} samples");
        }
    }

    #[test]
    fn the_default_state_does_not_take_the_quad_mask() {
        // Topology undefined and no depth format: not prewarmed.
        assert!(!GraphicsState::default().takes_quad_mask());
    }
}

#[cfg(test)]
mod root_descriptor_flag_tests {
    use super::*;

    #[test]
    fn root_descriptor_flags_marks_only_read_only_layer_srvs_static_and_serializes() {
        // Provably read-only layer root SRVs (`SLOT_STRIDES`, `SLOT_SHIFTS`) get
        // DATA_STATIC_WHILE_SET_AT_EXECUTE.
        for slot in [
            cinder_shader::emit::SLOT_STRIDES,
            cinder_shader::emit::SLOT_SHIFTS,
        ] {
            assert_eq!(
                root_descriptor_flags(D3D12_ROOT_PARAMETER_TYPE_SRV, slot),
                D3D12_ROOT_DESCRIPTOR_FLAG_DATA_STATIC_WHILE_SET_AT_EXECUTE
            );
        }
        // Title root CBVs stay DATA_VOLATILE (256B-aligned CBVs can bind GPU-owned
        // mutable `shadow.buffer` memory across cached `Sent` bindings).
        for slot in [0u8, 1, 7, 15] {
            assert_eq!(
                root_descriptor_flags(D3D12_ROOT_PARAMETER_TYPE_CBV, slot),
                D3D12_ROOT_DESCRIPTOR_FLAG_DATA_VOLATILE
            );
        }
        // `SLOT_MEMORY` (concurrently mutated shared CPU directory), title root SRVs,
        // and RTAS root SRVs stay DATA_VOLATILE.
        for slot in [
            0u8,
            3,
            cinder_shader::emit::SLOT_MEMORY,
            cinder_shader::emit::sites::SLOT_RTAS,
            cinder_shader::emit::sites::SLOT_RTAS + 1,
        ] {
            assert_eq!(
                root_descriptor_flags(D3D12_ROOT_PARAMETER_TYPE_SRV, slot),
                D3D12_ROOT_DESCRIPTOR_FLAG_DATA_VOLATILE
            );
        }
        // All UAVs stay DATA_VOLATILE (never static), even if a UAV ever shared a
        // numeric slot with `SLOT_STRIDES` or `SLOT_SHIFTS`.
        for slot in [
            0u8,
            cinder_shader::emit::SLOT_STRIDES,
            cinder_shader::emit::SLOT_SHIFTS,
            cinder_shader::emit::SLOT_FAULTS,
            cinder_shader::emit::sites::SLOT_RT_COUNTS,
            crate::rt::SLOT_POOL,
        ] {
            assert_eq!(
                root_descriptor_flags(D3D12_ROOT_PARAMETER_TYPE_UAV, slot),
                D3D12_ROOT_DESCRIPTOR_FLAG_DATA_VOLATILE
            );
        }

        // Verify D3D12SerializeVersionedRootSignature accepts a combined root signature
        // containing static layer SRVs, volatile CBV, volatile title/memory SRV, and volatile UAV.
        let params = [
            (D3D12_ROOT_PARAMETER_TYPE_CBV, 0u8),
            (D3D12_ROOT_PARAMETER_TYPE_SRV, cinder_shader::emit::SLOT_STRIDES),
            (D3D12_ROOT_PARAMETER_TYPE_SRV, cinder_shader::emit::SLOT_SHIFTS),
            (D3D12_ROOT_PARAMETER_TYPE_SRV, cinder_shader::emit::SLOT_MEMORY),
            (D3D12_ROOT_PARAMETER_TYPE_SRV, 1u8),
            (D3D12_ROOT_PARAMETER_TYPE_UAV, cinder_shader::emit::SLOT_FAULTS),
        ]
        .map(|(kind, slot)| D3D12_ROOT_PARAMETER1 {
            ParameterType: kind,
            Anonymous: D3D12_ROOT_PARAMETER1_0 {
                Descriptor: D3D12_ROOT_DESCRIPTOR1 {
                    ShaderRegister: u32::from(slot),
                    RegisterSpace: ROOT_CBV_SPACE,
                    Flags: root_descriptor_flags(kind, slot),
                },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        });
        let desc = D3D12_VERSIONED_ROOT_SIGNATURE_DESC {
            Version: D3D_ROOT_SIGNATURE_VERSION_1_1,
            Anonymous: D3D12_VERSIONED_ROOT_SIGNATURE_DESC_0 {
                Desc_1_1: D3D12_ROOT_SIGNATURE_DESC1 {
                    NumParameters: params.len() as u32,
                    pParameters: params.as_ptr(),
                    Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
                    ..Default::default()
                },
            },
        };
        let mut blob = None;
        let mut err = None;
        // SAFETY: valid versioned root signature description on stack.
        let res = unsafe { D3D12SerializeVersionedRootSignature(&desc, &mut blob, Some(&mut err)) };
        assert!(res.is_ok(), "root signature serialization failed: {res:?}");
        assert!(blob.is_some());
    }
}

#[cfg(test)]
mod mesh_link_tests {
    use super::*;
    use cinder_shader::emit::HostShader;

    fn host_shader(stage: cinder_shader::HwStage, dxil: &[u8], user_data_slot: u8) -> HostShader {
        HostShader {
            stage,
            dxil: dxil.to_vec(),
            user_data: Vec::new(),
            samplers: Vec::new(),
            static_samplers: Vec::new(),
            root_cbvs: vec![user_data_slot],
            root_srvs: Vec::new(),
            root_uavs: Vec::new(),
            root_indexed_views: Vec::new(),
            half_views: Vec::new(),
            half_accesses: 0,
            lds_meetings: [0; 2],
            constant_reads: Vec::new(),
            slot_views: Vec::new(),
        }
    }

    #[test]
    fn hit_plan_bounds_only_paint_srvs_and_preserves_valid_second_record() {
        use cinder_shader::ResourceType::{Srv, Uav};
        let view = |kind, slot, entry: u32, stride| cinder_shader::UsedResource {
            kind, root: cinder_shader::RootType::Table, table_offset_dwords: entry * 8,
            lower_bound: entry, stride, dwords: 8, user_data: 0, slot,
        };
        let mut t = Translated {
            host: host_shader(cinder_shader::HwStage::Cs, &[], 0),
            used: vec![view(Srv, 1, 70, 64), view(Uav, 1, 8, 64), view(Srv, 1, 9, 68)],
            stores: false, stores_by_address: false, stores_images: false, threads: None,
            replaced: false, dispatch_x_divisor: 1,
        };
        t.host.slot_views.push((1, 3));
        assert!(!Plan::of(&t).tables[0].needs_slot(70));
        t.used.push(view(Srv, 2, 1, 116));
        let plan = Plan::of(&t);
        let table = &plan.tables[0];
        assert!(table.needs_slot(3) && table.needs_slot(70));
        assert!(!table.needs_slot(8) && !table.needs_slot(9) && !plan.tables[1].needs_slot(1));
        // Model D3D's SRV bounds against nonzero adjacent bytes.
        let heap = [[1u8; 64], [2; 64]];
        let read_second = |count| {
            let visible = if table.needs_slot(70) { &heap[..count] } else { &heap[..] };
            visible.get(1).copied().unwrap_or([0; 64])
        };
        assert_eq!(read_second(1), [0; 64]);
        assert_eq!(read_second(2), [2; 64]);
    }

    fn cached() -> (HostShader, HostShader) {
        (
            host_shader(cinder_shader::HwStage::Ms, b"ms cached", 1),
            host_shader(cinder_shader::HwStage::Ps, b"ps cached", 2),
        )
    }

    fn stage<'a>(container: &'a [u8], host: &'a HostShader, replaced: bool) -> LinkStage<'a> {
        LinkStage { container, host, replaced }
    }

    #[test]
    fn mesh_link_switch_and_eligibility() {
        assert!(mesh_link_wanted(true, 2, false, None));
        assert!(mesh_link_wanted(true, 2, false, Some("1")));
        assert!(!mesh_link_wanted(false, 2, false, None), "no mesh stage");
        assert!(!mesh_link_wanted(true, 1, false, None), "no pixel stage");
        assert!(!mesh_link_wanted(true, 2, true, None), "synthetic quad mask pixel stage");
        for off in ["0", "off", "FALSE", " 0 "] {
            assert!(!mesh_link_wanted(true, 2, false, Some(off)), "CINDER_MESH_LINK={off}");
        }
    }

    #[test]
    fn a_depth_only_mesh_form_is_relinked_with_its_pixel_stage() {
        let (ms, ps) = cached();
        let link = link_mesh_stages(
            stage(b"ms console", &ms, false),
            b"ms depth only",
            stage(b"ps console", &ps, false),
            b"ps cached",
            true,
            |original, cached, pixel| {
                assert_eq!((original, cached, pixel), (&b"ms console"[..], &b"ms depth only"[..], &b"ps cached"[..]));
                Ok(Some(host_shader(cinder_shader::HwStage::Ms, b"ms linked", 1)))
            },
            |original, masked| {
                assert_eq!((original, masked), (&b"ps console"[..], true));
                Ok(host_shader(cinder_shader::HwStage::Ps, b"ps linked", 2))
            },
        );
        assert_eq!(link, MeshLink::Linked(Arc::from(&b"ms linked"[..]), Some(Arc::from(&b"ps linked"[..]))));
    }

    #[test]
    fn a_mesh_form_that_already_links_is_kept_and_the_pixel_stage_untouched() {
        let (ms, ps) = cached();
        let link = link_mesh_stages(
            stage(b"ms", &ms, false), b"ms", stage(b"ps", &ps, false), b"ps", false,
            |_, _, _| Ok(None),
            |_, _| panic!("the pixel stage is relinked only with a relinked mesh stage"),
        );
        assert_eq!(link, MeshLink::Unchanged);
    }

    #[test]
    fn replaced_or_containerless_mesh_stages_are_not_relinked() {
        let (ms, ps) = cached();
        for (container, replaced) in [(&b"ms"[..], true), (&b""[..], false)] {
            let link = link_mesh_stages(
                stage(container, &ms, replaced), b"ms", stage(b"ps", &ps, false), b"ps", false,
                |_, _, _| panic!("not relinked"),
                |_, _| panic!("not relinked"),
            );
            assert_eq!(link, MeshLink::Unchanged);
        }
    }

    #[test]
    fn a_replaced_pixel_stage_keeps_its_code() {
        let (ms, ps) = cached();
        let link = link_mesh_stages(
            stage(b"ms", &ms, false), b"ms", stage(b"ps", &ps, true), b"ps", false,
            |_, _, _| Ok(Some(host_shader(cinder_shader::HwStage::Ms, b"ms linked", 1))),
            |_, _| panic!("a replacement is not relinked"),
        );
        assert_eq!(link, MeshLink::Linked(Arc::from(&b"ms linked"[..]), None));
    }

    #[test]
    fn a_relink_that_changes_bindings_or_fails_gives_no_pipeline() {
        let (ms, ps) = cached();
        let other_bindings = link_mesh_stages(
            stage(b"ms", &ms, false), b"ms", stage(b"ps", &ps, false), b"ps", false,
            |_, _, _| Ok(Some(host_shader(cinder_shader::HwStage::Ms, b"ms linked", 7))),
            |_, _| panic!("not reached"),
        );
        assert_eq!(other_bindings, MeshLink::Refused("linked mesh binding ABI changed"));
        let other_pixel_bindings = link_mesh_stages(
            stage(b"ms", &ms, false), b"ms", stage(b"ps", &ps, false), b"ps", false,
            |_, _, _| Ok(Some(host_shader(cinder_shader::HwStage::Ms, b"ms linked", 1))),
            |_, _| Ok(host_shader(cinder_shader::HwStage::Ps, b"ps linked", 7)),
        );
        assert_eq!(other_pixel_bindings, MeshLink::Refused("linked pixel binding ABI changed"));
        let failed = link_mesh_stages(
            stage(b"ms", &ms, false), b"ms", stage(b"ps", &ps, false), b"ps", false,
            |_, _, _| Err("linked mesh outputs exceed the host's 32 KiB limit".to_owned()),
            |_, _| panic!("not reached"),
        );
        assert_eq!(failed, MeshLink::Failed);
    }

    #[test]
    fn wire_shadows_follow_the_existing_rdna3_policy() {
        let shadow = Some("32c5e0e62380b489");
        let auto = parse_wire_no_conservative(Some("auto"));
        assert_eq!(wire_no_conservative_active_for(auto, true, shadow, None), !crate::host::on_wine());
        assert!(!wire_no_conservative_active_for(auto, false, shadow, None));
        assert!(!wire_no_conservative_active_for(WireConservativeMode::Off, true, shadow, None));
        assert!(!wire_no_conservative_active_for(auto, true, Some("b09233175cb86373"), None));
    }

    #[test]
    fn rdna3_wire_no_conservative_scopes_to_wire_pair_and_changes_state_key() {
        assert_eq!(parse_wire_no_conservative(None), WireConservativeMode::Off);
        assert_eq!(parse_wire_no_conservative(Some("0")), WireConservativeMode::Off);
        assert_eq!(parse_wire_no_conservative(Some("1")), WireConservativeMode::Rdna3Only);
        assert_eq!(parse_wire_no_conservative(Some("rdna3")), WireConservativeMode::Rdna3Only);
        assert_eq!(parse_wire_no_conservative(Some("AUTO")), WireConservativeMode::Rdna3Only);
        assert_eq!(parse_wire_no_conservative(Some("invalid")), WireConservativeMode::Off);

        assert!(!wire_no_conservative_active_for(
            WireConservativeMode::Off,
            true,
            Some(WIRE_MESH_HASH),
            Some(WIRE_PIXEL_HASH),
        ));
        assert!(!wire_no_conservative_active_for(
            parse_wire_no_conservative(Some("1")),
            false,
            Some(WIRE_MESH_HASH),
            Some(WIRE_PIXEL_HASH),
        ));
        assert!(wire_no_conservative_active_for(
            WireConservativeMode::Rdna3Only,
            true,
            Some(WIRE_MESH_HASH),
            Some(WIRE_PIXEL_HASH),
        ));
        assert!(!wire_no_conservative_active_for(
            WireConservativeMode::Rdna3Only,
            false,
            Some(WIRE_MESH_HASH),
            Some(WIRE_PIXEL_HASH),
        ));
        assert!(!wire_no_conservative_active_for(
            WireConservativeMode::Rdna3Only,
            true,
            Some(WIRE_MESH_HASH),
            Some("0000000000000000"),
        ));

        let mut g = GraphicsState::default();
        g.rasterizer.ConservativeRaster = D3D12_CONSERVATIVE_RASTERIZATION_MODE_ON;
        let mut off_raster = g.rasterizer;
        off_raster.ConservativeRaster = D3D12_CONSERVATIVE_RASTERIZATION_MODE_OFF;
        assert_ne!(g.describe(), g.describe_with_rasterizer(&off_raster));
    }
}
