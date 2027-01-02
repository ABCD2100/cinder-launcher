//! The car's mark each frame and the distortion field made of it (`mask.hlsl`),
//! from our copies of the frame's depth, stencil and motion vectors.

use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use crate::host::transition;

const SOURCE: &str = include_str!("mask.hlsl");

// Compile out the additional depth and motion reads unless explicitly
// requested. Only the two seed passes and the existing field can change.
fn pass_source(pass: usize, posts: bool, bob: bool) -> String {
    let posts = u8::from(posts && pass == FIELD);
    let bob = u8::from(bob && matches!(pass, NEAREST | MARK));
    format!("#define PASS {pass}\n#define CAR_POSTS {posts}\n#define CAR_BOB {bob}\n{SOURCE}")
}

/// The shader's PASS numbers.
const NEAREST: usize = 0;
const MARK: usize = 1;
const ROWS: usize = 2;
const COLUMNS: usize = 3;
const FIELD: usize = 4;
const LINES: usize = 5;
const UNDER: usize = 6;
const CLEAR: usize = 7;
const PASSES: usize = 8;

/// Rounds of spreading the mark along rows, then columns, at most: the shader ends them when nothing is added.
const SPREADS: usize = 4;
/// The longest line a spread takes (256 threads of 16 pixels).
const LONGEST: u32 = 4096;

/// The arguments of ROWS', COLUMNS' and UNDER's dispatch, one behind the other, as LINES writes them.
const ARGUMENTS: u64 = size_of::<D3D12_DISPATCH_ARGUMENTS>() as u64;
const LINES_BYTES: u64 = 3 * ARGUMENTS;

/// t0-t3: stencil, motion, depth, previous mark; u0-u3: mark, field, nearest seed, box.
/// (u4, the lines, is a root descriptor.)
const TABLE: u32 = 8;
const SRVS: u32 = 4;
/// The tables of the heap. A frame takes a free one; it is free again once the
/// list that names it has run ([`Table`]).
const TABLES: u32 = 32;

/// Stencil: any vehicle part, and a vehicle's body (`stencil & BODY_MASK == BODY`).
const VEHICLE_STENCIL: u32 = 0x40;
const BODY_MASK: u32 = 0x43;
const BODY: u32 = 0x42;

const REST: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;

#[repr(C)]
#[derive(Clone, Copy)]
struct Settings {
    render: [u32; 2],
    vectors_size: [u32; 2],
    motion_scale: [f32; 2],
    stencil_bits: u32,
    seed_mask: u32,
    seed_value: u32,
    depth_inverted: u32,
    before_valid: u32,
    unit: f32,
    zone_unit: f32,
    shadow_zone: u32,
    zoom: f32,
}
const SETTINGS: u32 = (size_of::<Settings>() / 4) as u32;
const _: () = assert!(size_of::<Settings>() == 60);

/// The binary marks alternate between SRV loads and typed UAV reads and writes.
/// Nearest and Box use 32-bit atomics and never take this narrower format.
fn mark_format(support: Option<D3D12_FEATURE_DATA_FORMAT_SUPPORT>) -> DXGI_FORMAT {
    if support.is_some_and(|s| {
        s.Support1.contains(
            D3D12_FORMAT_SUPPORT1_TEXTURE2D
                | D3D12_FORMAT_SUPPORT1_SHADER_LOAD
                | D3D12_FORMAT_SUPPORT1_TYPED_UNORDERED_ACCESS_VIEW,
        ) && s.Support2.contains(D3D12_FORMAT_SUPPORT2_UAV_TYPED_LOAD | D3D12_FORMAT_SUPPORT2_UAV_TYPED_STORE)
    }) {
        DXGI_FORMAT_R8_UINT
    } else {
        DXGI_FORMAT_R32_UINT
    }
}

struct Shared {
    mark_format: DXGI_FORMAT,
    root: ID3D12RootSignature,
    pipelines: Vec<ID3D12PipelineState>,
    /// Of one dispatch.
    indirect: ID3D12CommandSignature,
    views: ID3D12DescriptorHeap,
    cpu: usize,
    gpu: u64,
    step: u32,
    tables: Tables,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Shared {}
// SAFETY: as above.
unsafe impl Sync for Shared {}

fn shared(device: &ID3D12Device) -> Result<&'static Shared, String> {
    static SHARED: OnceLock<Result<Shared, String>> = OnceLock::new();
    SHARED.get_or_init(|| Shared::new(device)).as_ref().map_err(Clone::clone)
}

impl Shared {
    fn new(device: &ID3D12Device) -> Result<Shared, String> {
        let range = |kind, count, at| D3D12_DESCRIPTOR_RANGE {
            RangeType: kind,
            NumDescriptors: count,
            BaseShaderRegister: 0,
            RegisterSpace: 0,
            OffsetInDescriptorsFromTableStart: at,
        };
        let ranges = [
            range(D3D12_DESCRIPTOR_RANGE_TYPE_SRV, SRVS, 0),
            range(D3D12_DESCRIPTOR_RANGE_TYPE_UAV, TABLE - SRVS, SRVS),
        ];
        let params = [
            crate::host::root_param_constants(0, SETTINGS),
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                        NumDescriptorRanges: ranges.len() as u32,
                        pDescriptorRanges: ranges.as_ptr(),
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
            crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, TABLE - SRVS),
        ];
        let root = crate::host::root_signature_from_params(device, &params)
            .map_err(|e| format!("its root signature ({e})"))?;
        let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
        // SAFETY: plain creation.
        let views: ID3D12DescriptorHeap = unsafe {
            device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: kind,
                NumDescriptors: TABLE * TABLES,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })
        }
        .map_err(|e| format!("its heap ({e})"))?;
        let mut pipelines = Vec::with_capacity(PASSES);
        let posts = cinder_core::switch::asked("CINDER_FG_CAR_POSTS") == Some(true);
        let bob = cinder_core::switch::asked("CINDER_FG_CAR_BOB") == Some(true);
        for pass in 0..PASSES {
            let source = pass_source(pass, posts, bob);
            let code = crate::host::compile(&source, windows::core::s!("main"), windows::core::s!("cs_5_1"))
                .map_err(|e| format!("its pass {pass} did not compile ({e})"))?;
            // SAFETY: the description points at the live code and root signature through the call.
            let pso = unsafe {
                device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                    ..Default::default()
                })
            }
            .map_err(|e| format!("its pass {pass}'s pipeline ({e})"))?;
            pipelines.push(pso);
        }
        let dispatch =
            D3D12_INDIRECT_ARGUMENT_DESC { Type: D3D12_INDIRECT_ARGUMENT_TYPE_DISPATCH, ..Default::default() };
        let indirect = D3D12_COMMAND_SIGNATURE_DESC {
            ByteStride: size_of::<D3D12_DISPATCH_ARGUMENTS>() as u32,
            NumArgumentDescs: 1,
            pArgumentDescs: &dispatch,
            NodeMask: 0,
        };
        let mut signature: Option<ID3D12CommandSignature> = None;
        // SAFETY: the description points at a live argument through the call; an out pointer of ours.
        unsafe { device.CreateCommandSignature(&indirect, None, &mut signature) }
            .map_err(|e| format!("its indirect dispatch ({e})"))?;
        let indirect = signature.ok_or("its indirect dispatch (none was made)")?;
        let mut support = D3D12_FEATURE_DATA_FORMAT_SUPPORT { Format: DXGI_FORMAT_R8_UINT, ..Default::default() };
        // SAFETY: the output has the exact size and type of the format query.
        let queried = unsafe {
            device.CheckFeatureSupport(D3D12_FEATURE_FORMAT_SUPPORT, (&raw mut support).cast(), size_of_val(&support) as u32)
        };
        // SAFETY: plain queries of a live heap and device.
        unsafe {
            Ok(Shared {
                mark_format: mark_format(queried.is_ok().then_some(support)),
                cpu: views.GetCPUDescriptorHandleForHeapStart().ptr,
                gpu: views.GetGPUDescriptorHandleForHeapStart().ptr,
                step: device.GetDescriptorHandleIncrementSize(kind),
                views,
                root,
                pipelines,
                indirect,
                tables: Tables::new(TABLES, TABLE),
            })
        }
    }
}

/// The heap's tables that no list in flight names, by their first descriptor.
/// Nothing here needs a device, so the bookkeeping is tested on its own.
struct Tables {
    free: Mutex<Vec<u32>>,
}

impl Tables {
    /// `count` tables of `size` descriptors each, all free.
    fn new(count: u32, size: u32) -> Tables {
        Tables { free: Mutex::new((0..count).rev().map(|t| t * size).collect()) }
    }

    /// A free table, or `None` while every one is named by a list in flight.
    fn take(&'static self) -> Option<Table> {
        let mut free = self.free.lock().unwrap_or_else(|e| e.into_inner());
        free.pop().map(|slot| Table { slot, home: self })
    }
}

/// A table of the heap, taken from the free ones and given back when dropped.
/// The caller keeps it until the list it was recorded into has run: in
/// `dlssfg`, with the rest of what that list names, until our fence passes it.
pub(crate) struct Table {
    slot: u32,
    home: &'static Tables,
}

impl Drop for Table {
    fn drop(&mut self) {
        self.home.free.lock().unwrap_or_else(|e| e.into_inner()).push(self.slot);
    }
}

/// The depth and stencil plane formats of a depth texture with a stencil.
fn plane_views(format: DXGI_FORMAT) -> Option<(DXGI_FORMAT, DXGI_FORMAT)> {
    match format {
        DXGI_FORMAT_R32G8X24_TYPELESS | DXGI_FORMAT_D32_FLOAT_S8X24_UINT => {
            Some((DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS, DXGI_FORMAT_X32_TYPELESS_G8X24_UINT))
        }
        DXGI_FORMAT_R24G8_TYPELESS | DXGI_FORMAT_D24_UNORM_S8_UINT => {
            Some((DXGI_FORMAT_R24_UNORM_X8_TYPELESS, DXGI_FORMAT_X24_TYPELESS_G8_UINT))
        }
        _ => None,
    }
}

fn motion_view(format: DXGI_FORMAT) -> Option<DXGI_FORMAT> {
    match format {
        DXGI_FORMAT_R16G16_TYPELESS | DXGI_FORMAT_R16G16_FLOAT => Some(DXGI_FORMAT_R16G16_FLOAT),
        DXGI_FORMAT_R32G32_TYPELESS | DXGI_FORMAT_R32G32_FLOAT => Some(DXGI_FORMAT_R32G32_FLOAT),
        _ => None,
    }
}

/// One frame's inputs, in [`REST`].
pub(crate) struct Inputs<'a> {
    pub depth: &'a ID3D12Resource,
    pub vectors: &'a ID3D12Resource,
    pub render: [u32; 2],
    pub vectors_size: [u32; 2],
    pub vectors_scale: [f32; 2],
    pub depth_inverted: bool,
    pub reset: bool,
    /// Also mark the zone where the car's shadow can fall.
    pub shadow: bool,
    /// Vertical field of view, in radians.
    pub fov: f32,
}

/// The groups of 8 pixels, each way, that hold every place a seed can be: 0.15 of the height around the anchor
/// (`AnchorReach`), with the rounding of both ends.
fn seed_groups(height: u32) -> u32 {
    (height * 3).div_ceil(10).saturating_add(4).div_ceil(8)
}

fn sane_fov(fov: f32) -> bool {
    fov > 0.01 && fov < 3.1
}

/// The screen-space scale of things still against the camera when the field
/// of view goes from `before` (sane) to `now`, within 10%.
fn zoom(before: f32, now: f32) -> f32 {
    if !sane_fov(now) {
        return 1.0;
    }
    ((before / 2.0).tan() / (now / 2.0).tan()).clamp(0.9, 1.1)
}

pub(crate) struct Mask {
    size: [u32; 2],
    /// This frame's and the previous frame's, by turns; `next` is written next.
    marks: [ID3D12Resource; 2],
    next: usize,
    before_valid: bool,
    fov_before: Option<f32>,
    /// 1x1 and 9x1, resting in unordered access: the nearest seed, and the mark's box with the one before it.
    nearest: ID3D12Resource,
    bounds: ID3D12Resource,
    /// How much of the picture the mark's box has ([`LINES`]): common between lists.
    lines: ID3D12Resource,
    field: ID3D12Resource,
}

// SAFETY: D3D12 resources are free-threaded.
unsafe impl Send for Mask {}

fn texture(size: [u32; 2], format: DXGI_FORMAT, state: D3D12_RESOURCE_STATES, what: &str) -> Result<ID3D12Resource, String> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: u64::from(size[0].max(1)),
        Height: size[1].max(1),
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    };
    // Committed, so zeroed.
    crate::dlssfg::texture(&desc, state).ok_or_else(|| format!("{what} could not be made"))
}

fn lines() -> Result<ID3D12Resource, String> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: LINES_BYTES,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    };
    crate::dlssfg::texture(&desc, D3D12_RESOURCE_STATE_COMMON).ok_or_else(|| "the box's lines could not be made".to_owned())
}

impl Mask {
    pub(crate) fn new(size: [u32; 2]) -> Result<Mask, String> {
        let host = crate::host::host().ok_or("no host device")?;
        let format = shared(&host.device)?.mark_format;
        if size[0] > LONGEST || size[1] > LONGEST {
            return Err(format!("render size {}x{} is past the spread's {LONGEST}", size[0], size[1]));
        }
        Ok(Mask {
            size,
            marks: [
                texture(size, format, REST, "a mark")?,
                texture(size, format, REST, "a mark")?,
            ],
            next: 0,
            before_valid: false,
            fov_before: None,
            nearest: texture([1, 1], DXGI_FORMAT_R32_UINT, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, "the nearest seed")?,
            bounds: texture([9, 1], DXGI_FORMAT_R32_UINT, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, "the mark's box")?,
            lines: lines()?,
            field: texture(size, DXGI_FORMAT_R16G16_FLOAT, REST, "the distortion field")?,
        })
    }

    pub(crate) fn size(&self) -> [u32; 2] {
        self.size
    }

    /// Records this frame's mark into `list`; returns the field, left in [`REST`],
    /// and the table the list names, to be kept until the list has run.
    pub(crate) fn record(&mut self, list: &ID3D12GraphicsCommandList, f: &Inputs) -> Result<(&ID3D12Resource, Table), String> {
        let host = crate::host::host().ok_or("no host device")?;
        let device = &host.device;
        let shared = shared(device)?;
        if f.render != self.size {
            return Err(format!("the frame's render size {:?} is not the mark's {:?}", f.render, self.size));
        }
        // SAFETY: live resources.
        let (depth_desc, vectors_desc) = unsafe { (f.depth.GetDesc(), f.vectors.GetDesc()) };
        let (depth_format, stencil_format) = plane_views(depth_desc.Format)
            .ok_or_else(|| format!("the depth (format {}) has no stencil", depth_desc.Format.0))?;
        let motion_format =
            motion_view(vectors_desc.Format).ok_or_else(|| format!("motion vectors of format {}", vectors_desc.Format.0))?;
        if depth_desc.Width < u64::from(f.render[0]) || depth_desc.Height < f.render[1] {
            return Err("the depth is smaller than the render size".to_owned());
        }
        if vectors_desc.Width < u64::from(f.vectors_size[0]) || vectors_desc.Height < f.vectors_size[1] {
            return Err("the motion vectors are smaller than their size in use".to_owned());
        }
        if f.reset {
            self.before_valid = false;
            self.fov_before = None;
        }
        let zoom = self.fov_before.map_or(1.0, |before| zoom(before, f.fov));
        self.fov_before = sane_fov(f.fov).then_some(f.fov);
        let write = self.next;
        let before = 1 - write;
        let settings = Settings {
            render: f.render,
            vectors_size: [f.vectors_size[0].max(1), f.vectors_size[1].max(1)],
            motion_scale: f.vectors_scale.map(|v| if v == 0.0 { 1.0 } else { v }),
            stencil_bits: VEHICLE_STENCIL,
            seed_mask: BODY_MASK,
            seed_value: BODY,
            depth_inverted: u32::from(f.depth_inverted),
            before_valid: u32::from(self.before_valid),
            unit: super::field_unit(f.render),
            zone_unit: super::zone_unit(f.render),
            shadow_zone: u32::from(f.shadow),
            zoom,
        };

        let held = shared.tables.take().ok_or("every descriptor table is still named by a list in flight")?;
        let slot = held.slot;
        let cpu = |at: u32| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: shared.cpu + ((slot + at) * shared.step) as usize };
        let table = D3D12_GPU_DESCRIPTOR_HANDLE { ptr: shared.gpu + u64::from(slot * shared.step) };
        let srv = |resource: &ID3D12Resource, format: DXGI_FORMAT, plane: u32, at: u32| {
            let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: format,
                ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Texture2D: D3D12_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1, PlaneSlice: plane, ..Default::default() },
                },
            };
            // SAFETY: a live resource and a slot of our heap.
            unsafe { device.CreateShaderResourceView(resource, Some(&desc), cpu(at)) };
        };
        let uav = |resource: &ID3D12Resource, format: DXGI_FORMAT, at: u32| {
            let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: format,
                ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_UAV { MipSlice: 0, PlaneSlice: 0 } },
            };
            // SAFETY: a live resource and a slot of our heap.
            unsafe { device.CreateUnorderedAccessView(resource, None::<&ID3D12Resource>, Some(&desc), cpu(at)) };
        };
        srv(f.depth, stencil_format, 1, 0);
        srv(f.vectors, motion_format, 0, 1);
        srv(f.depth, depth_format, 0, 2);
        srv(&self.marks[before], shared.mark_format, 0, 3);
        uav(&self.marks[write], shared.mark_format, 4);
        uav(&self.field, DXGI_FORMAT_R16G16_FLOAT, 5);
        uav(&self.nearest, DXGI_FORMAT_R32_UINT, 6);
        uav(&self.bounds, DXGI_FORMAT_R32_UINT, 7);

        let all_uav = D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() };
        let groups = [self.size[0].div_ceil(8), self.size[1].div_ceil(8)];
        // SAFETY: an open list; every resource is in its resting state, left
        // there, and kept by the caller until the list has run.
        unsafe {
            list.ResourceBarrier(&[
                transition(&self.marks[write], REST, D3D12_RESOURCE_STATE_UNORDERED_ACCESS),
                transition(&self.field, REST, D3D12_RESOURCE_STATE_UNORDERED_ACCESS),
                transition(&self.lines, D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_UNORDERED_ACCESS),
            ]);
            list.SetDescriptorHeaps(&[Some(shared.views.clone())]);
            list.SetComputeRootSignature(&shared.root);
            list.SetComputeRoot32BitConstants(0, SETTINGS, (&raw const settings).cast(), 0);
            list.SetComputeRootDescriptorTable(1, table);
            list.SetComputeRootUnorderedAccessView(2, self.lines.GetGPUVirtualAddress());
            let dispatch = |pass: usize, x: u32, y: u32| {
                list.SetPipelineState(&shared.pipelines[pass]);
                list.Dispatch(x, y, 1);
                list.ResourceBarrier(std::slice::from_ref(&all_uav));
            };
            // ROWS, COLUMNS or UNDER over the mark's box as it is by now.
            let in_box = |pass: usize, at: u64| {
                dispatch(LINES, 1, 1);
                let (written, read) = (D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_INDIRECT_ARGUMENT);
                list.ResourceBarrier(&[transition(&self.lines, written, read)]);
                list.SetPipelineState(&shared.pipelines[pass]);
                list.ExecuteIndirect(&shared.indirect, 1, &self.lines, at, None::<&ID3D12Resource>, 0);
                list.ResourceBarrier(&[all_uav.clone(), transition(&self.lines, read, written)]);
            };
            let seeds = seed_groups(self.size[1]);
            dispatch(CLEAR, groups[0], groups[1]);
            dispatch(NEAREST, seeds, seeds);
            dispatch(MARK, seeds, seeds);
            for _ in 0..SPREADS {
                in_box(ROWS, 0);
                in_box(COLUMNS, ARGUMENTS);
            }
            in_box(UNDER, 2 * ARGUMENTS);
            dispatch(FIELD, groups[0], groups[1]);
            list.ResourceBarrier(&[
                transition(&self.marks[write], D3D12_RESOURCE_STATE_UNORDERED_ACCESS, REST),
                transition(&self.field, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, REST),
                transition(&self.lines, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COMMON),
            ]);
        }
        self.next = before;
        self.before_valid = true;
        Ok((&self.field, held))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrow_marks_require_every_view_operation() {
        let full = D3D12_FEATURE_DATA_FORMAT_SUPPORT {
            Format: DXGI_FORMAT_R8_UINT,
            Support1: D3D12_FORMAT_SUPPORT1_TEXTURE2D
                | D3D12_FORMAT_SUPPORT1_SHADER_LOAD
                | D3D12_FORMAT_SUPPORT1_TYPED_UNORDERED_ACCESS_VIEW,
            Support2: D3D12_FORMAT_SUPPORT2_UAV_TYPED_LOAD | D3D12_FORMAT_SUPPORT2_UAV_TYPED_STORE,
        };
        assert_eq!(mark_format(Some(full)), DXGI_FORMAT_R8_UINT);
        assert_eq!(mark_format(None), DXGI_FORMAT_R32_UINT);
        for missing in [
            D3D12_FORMAT_SUPPORT1_TEXTURE2D,
            D3D12_FORMAT_SUPPORT1_SHADER_LOAD,
            D3D12_FORMAT_SUPPORT1_TYPED_UNORDERED_ACCESS_VIEW,
        ] {
            let partial = D3D12_FEATURE_DATA_FORMAT_SUPPORT { Support1: full.Support1 & !missing, ..full };
            assert_eq!(mark_format(Some(partial)), DXGI_FORMAT_R32_UINT);
        }
        for missing in [D3D12_FORMAT_SUPPORT2_UAV_TYPED_LOAD, D3D12_FORMAT_SUPPORT2_UAV_TYPED_STORE] {
            let partial = D3D12_FEATURE_DATA_FORMAT_SUPPORT { Support2: full.Support2 & !missing, ..full };
            assert_eq!(mark_format(Some(partial)), DXGI_FORMAT_R32_UINT);
        }
    }

    fn tables() -> &'static Tables {
        Box::leak(Box::new(Tables::new(TABLES, TABLE)))
    }

    fn take_all(tables: &'static Tables) -> Vec<Table> {
        (0..TABLES).map(|_| tables.take().expect("a free table")).collect()
    }

    /// Every table can be taken, each once, and then none is left.
    #[test]
    fn every_table_is_taken_once_then_none() {
        let tables = tables();
        let held = take_all(tables);
        let mut slots: Vec<u32> = held.iter().map(|t| t.slot).collect();
        slots.sort_unstable();
        assert_eq!(slots, (0..TABLES).map(|t| t * TABLE).collect::<Vec<_>>());
        assert!(tables.take().is_none());
    }

    /// Dropping a table frees exactly that one.
    #[test]
    fn a_dropped_table_is_the_one_freed() {
        let tables = tables();
        let mut held = take_all(tables);
        let dropped = held.remove(5);
        let slot = dropped.slot;
        drop(dropped);
        let again = tables.take().expect("the dropped table");
        assert_eq!(again.slot, slot);
        assert!(tables.take().is_none());
    }

    /// A table kept with a list in flight is not free until our fence passes
    /// that list and `dlssfg` lets go of what it named.
    #[test]
    fn a_table_in_flight_is_freed_only_when_its_fence_passes() {
        let tables = tables();
        let mut held = take_all(tables);
        let in_flight = held.pop().expect("a table");
        let slot = in_flight.slot;
        let mut retiring = crate::dlssfg::RetireQueue::new();
        retiring.push(7, Box::new(in_flight));
        retiring.reclaim(6);
        assert!(tables.take().is_none());
        retiring.reclaim(7);
        assert_eq!(tables.take().map(|t| t.slot), Some(slot));
    }

    #[test]
    fn vehicle_guards_compile_only_into_the_three_existing_passes() {
        let compile = |source: &str| {
            crate::host::compile(source, windows::core::s!("main"), windows::core::s!("cs_5_1")).unwrap()
        };
        for pass in 0..PASSES {
            let baseline = pass_source(pass, false, false);
            let protected = pass_source(pass, true, true);
            match pass {
                NEAREST | MARK => assert_eq!(protected, pass_source(pass, false, true)),
                FIELD => assert_eq!(protected, pass_source(pass, true, false)),
                _ => { assert_eq!(baseline, protected); continue; }
            }
            assert_ne!(compile(&baseline), compile(&protected));
        }
    }

    /// Every pass of the mask compiles as `Shared::new` builds it, including
    /// the seeds held from the previous frame. D3DCompile needs no device, so
    /// this runs without a GPU.
    #[test]
    fn every_mask_pass_compiles() {
        assert_eq!((PASSES, ARGUMENTS, LINES_BYTES), (8, 12, 36));
        assert_eq!(seed_groups(2160), 82);
        assert!(SOURCE.contains("PerThread = 16") && SOURCE.contains("Box[Left]"));
        assert!(SOURCE.contains("LoadBoxBefore()") && SOURCE.contains("Mark[p] = 0u"));
        assert!(SOURCE.contains("HeldPx"), "the shader holds the previous frame's seeds");
        for pass in 0..PASSES {
            let source = pass_source(pass, false, false);
            let code = crate::host::compile(&source, windows::core::s!("main"), windows::core::s!("cs_5_1"))
                .unwrap_or_else(|e| panic!("mask pass {pass} did not compile: {e}"));
            assert!(!code.is_empty(), "mask pass {pass} compiled to nothing");
        }
    }
}
