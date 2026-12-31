use std::cell::{Cell, RefCell};

use windows::Win32::Foundation::{E_ABORT, E_INVALIDARG};

use super::{Fallback, GraphicsState, with_rect_fallback};

/// A state with one input element per record: `[semantic_index, format,
/// input_slot, aligned_byte_offset, input_slot_class, instance_data_step_rate]`.
fn state_with(fields: &[[u32; 6]]) -> GraphicsState {
    let names: Vec<_> = fields
        .iter()
        .map(|f| std::ffi::CString::new(format!("SEM{}", f[0])).unwrap())
        .collect();
    let mut graphics = GraphicsState::default();
    graphics.set_input_layout(names, fields.iter().copied());
    graphics
}

const PER_VERTEX: u32 = 0;

#[test]
fn elements_keeps_the_offsets_of_valid_records() {
    // A 4-byte format at offset 16, then an appended 4-byte element: the
    // offsets the pre-fix code produced must be the ones it still produces.
    let graphics = state_with(&[
        [0, 41, 0, 16, PER_VERTEX, 0],
        [1, 41, 0, u32::MAX, PER_VERTEX, 0],
    ]);
    let elements = graphics.elements();
    assert_eq!(elements.len(), 2);
    assert_eq!(elements[0].offset, 16);
    assert_eq!(elements[1].offset, 20);
    assert_eq!(elements[0].slot, 0);
    assert_eq!(elements[1].slot, 0);
}

#[test]
fn elements_saturates_the_running_offset_near_u32_max() {
    // A record with AlignedByteOffset = u32::MAX - 1 and a 4-byte format,
    // then an appended element: pre-fix the running offset panicked in
    // debug and wrapped to 2 in release, so the appended element read
    // offset 2; it must now saturate at u32::MAX.
    let graphics = state_with(&[
        [0, 41, 0, u32::MAX - 1, PER_VERTEX, 0],
        [1, 41, 0, u32::MAX, PER_VERTEX, 0],
    ]);
    let elements = graphics.elements();
    assert_eq!(elements.len(), 2);
    assert_eq!(elements[0].offset, u32::MAX - 1);
    assert_eq!(elements[1].offset, u32::MAX);
}

/// What a creation does: made, refused by the host, or passed over
/// because its blob is on disk (`super::super::blobs::unless_on_disk`).
#[derive(Clone, Copy)]
enum Outcome {
    Made,
    Refused,
    PassedOver,
}

/// Runs [`with_rect_fallback`] with creations that end as `outcomes`, in
/// order; returns how it ended, the stages asked for, and the retries.
fn run(gs: bool, outcomes: &[Outcome]) -> (Fallback<u32>, Vec<bool>, u32) {
    // Like `super::super::blobs::passed_over`: about the last creation.
    let passed = Cell::new(false);
    let asked = RefCell::new(Vec::new());
    let retries = Cell::new(0);
    let made = with_rect_fallback(
        gs,
        |with_gs| {
            let mut asked = asked.borrow_mut();
            let outcome = outcomes[asked.len()];
            asked.push(with_gs);
            passed.set(matches!(outcome, Outcome::PassedOver));
            match outcome {
                Outcome::Made => Ok(7),
                Outcome::Refused => Err(E_INVALIDARG.into()),
                Outcome::PassedOver => Err(E_ABORT.into()),
            }
        },
        || passed.get(),
        || retries.set(retries.get() + 1),
    );
    (made, asked.into_inner(), retries.get())
}

#[test]
fn the_fallback_without_the_geometry_stage_passed_over_is_not_refused() {
    // The geometry stage refused, the pipeline without it on disk: a warm
    // start, nothing for the host to refuse.
    let (made, asked, retries) = run(true, &[Outcome::Refused, Outcome::PassedOver]);
    assert!(matches!(made, Fallback::PassedOver), "{made:?}");
    assert_eq!(asked, [true, false]);
    assert_eq!(retries, 1);
}

#[test]
fn a_pipeline_passed_over_with_the_geometry_stage_is_not_tried_without_it() {
    let (made, asked, retries) = run(true, &[Outcome::PassedOver]);
    assert!(matches!(made, Fallback::PassedOver), "{made:?}");
    assert_eq!(asked, [true]);
    assert_eq!(retries, 0);
}

#[test]
fn a_geometry_stage_the_host_refuses_falls_back_without_it() {
    let (made, asked, retries) = run(true, &[Outcome::Refused, Outcome::Made]);
    assert!(matches!(made, Fallback::Made(7, false)), "{made:?}");
    assert_eq!(asked, [true, false]);
    assert_eq!(retries, 1);
}

#[test]
fn refused_with_and_without_the_geometry_stage_is_refused() {
    let (made, asked, _) = run(true, &[Outcome::Refused, Outcome::Refused]);
    assert!(
        matches!(made, Fallback::Refused(ref e) if e.code() == E_INVALIDARG),
        "{made:?}"
    );
    assert_eq!(asked, [true, false]);
}

#[test]
fn a_pipeline_made_with_the_geometry_stage_keeps_it() {
    let (made, asked, retries) = run(true, &[Outcome::Made]);
    assert!(matches!(made, Fallback::Made(7, true)), "{made:?}");
    assert_eq!(asked, [true]);
    assert_eq!(retries, 0);
}

#[test]
fn without_a_geometry_stage_a_refusal_is_not_retried() {
    let (made, asked, retries) = run(false, &[Outcome::Refused]);
    assert!(matches!(made, Fallback::Refused(_)), "{made:?}");
    assert_eq!(asked, [false]);
    assert_eq!(retries, 0);
    let (made, ..) = run(false, &[Outcome::PassedOver]);
    assert!(matches!(made, Fallback::PassedOver), "{made:?}");
}

#[test]
fn amd_root_optimizations_stay_off_for_non_amd() {
    assert!(!super::constants_first(false));
    assert!(!super::deny_unused_stages(false));
}

#[test]
fn denied_stages_deny_absent_graphics_stages_and_keep_geometry() {
    use windows::Win32::Graphics::Direct3D12::*;

    let always_denied = D3D12_ROOT_SIGNATURE_FLAG_DENY_HULL_SHADER_ROOT_ACCESS
        | D3D12_ROOT_SIGNATURE_FLAG_DENY_DOMAIN_SHADER_ROOT_ACCESS
        | D3D12_ROOT_SIGNATURE_FLAG_DENY_AMPLIFICATION_SHADER_ROOT_ACCESS;

    let vs_ps = super::denied_stages(&[D3D12_SHADER_VISIBILITY_VERTEX, D3D12_SHADER_VISIBILITY_PIXEL]);
    assert_eq!(
        vs_ps,
        always_denied | D3D12_ROOT_SIGNATURE_FLAG_DENY_MESH_SHADER_ROOT_ACCESS
    );
    assert_eq!(vs_ps & D3D12_ROOT_SIGNATURE_FLAG_DENY_GEOMETRY_SHADER_ROOT_ACCESS, D3D12_ROOT_SIGNATURE_FLAG_NONE);

    let ms_ps = super::denied_stages(&[D3D12_SHADER_VISIBILITY_MESH, D3D12_SHADER_VISIBILITY_PIXEL]);
    assert_eq!(
        ms_ps,
        always_denied | D3D12_ROOT_SIGNATURE_FLAG_DENY_VERTEX_SHADER_ROOT_ACCESS
    );

    let vs_only = super::denied_stages(&[D3D12_SHADER_VISIBILITY_VERTEX]);
    assert_eq!(
        vs_only,
        always_denied
            | D3D12_ROOT_SIGNATURE_FLAG_DENY_MESH_SHADER_ROOT_ACCESS
            | D3D12_ROOT_SIGNATURE_FLAG_DENY_PIXEL_SHADER_ROOT_ACCESS
    );

    let ms_only = super::denied_stages(&[D3D12_SHADER_VISIBILITY_MESH]);
    assert_eq!(
        ms_only,
        always_denied
            | D3D12_ROOT_SIGNATURE_FLAG_DENY_VERTEX_SHADER_ROOT_ACCESS
            | D3D12_ROOT_SIGNATURE_FLAG_DENY_PIXEL_SHADER_ROOT_ACCESS
    );
}

#[test]
fn root_cost_counts_constants_tables_and_views_per_stage() {
    use windows::Win32::Graphics::Direct3D12::*;

    let range = D3D12_DESCRIPTOR_RANGE1 {
        RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_UAV,
        NumDescriptors: 1,
        BaseShaderRegister: 0,
        RegisterSpace: 0,
        Flags: D3D12_DESCRIPTOR_RANGE_FLAG_NONE,
        OffsetInDescriptorsFromTableStart: 0,
    };
    let params = [
        // 4 dwords for VS
        super::user_data_param(4, D3D12_SHADER_VISIBILITY_VERTEX),
        // 2 dwords (root SRV) for VS
        D3D12_ROOT_PARAMETER1 {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_SRV,
            Anonymous: D3D12_ROOT_PARAMETER1_0 {
                Descriptor: D3D12_ROOT_DESCRIPTOR1 {
                    ShaderRegister: 0,
                    RegisterSpace: 0,
                    Flags: D3D12_ROOT_DESCRIPTOR_FLAG_NONE,
                },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_VERTEX,
        },
        // 6 dwords for PS
        super::user_data_param(6, D3D12_SHADER_VISIBILITY_PIXEL),
        // 1 dword (descriptor table) for PS
        D3D12_ROOT_PARAMETER1 {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
            Anonymous: D3D12_ROOT_PARAMETER1_0 {
                DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE1 {
                    NumDescriptorRanges: 1,
                    pDescriptorRanges: &range,
                },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
        },
        // 2 dwords (root CBV) visible to ALL
        D3D12_ROOT_PARAMETER1 {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_CBV,
            Anonymous: D3D12_ROOT_PARAMETER1_0 {
                Descriptor: D3D12_ROOT_DESCRIPTOR1 {
                    ShaderRegister: 1,
                    RegisterSpace: 0,
                    Flags: D3D12_ROOT_DESCRIPTOR_FLAG_NONE,
                },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        },
    ];
    // Total = 4 + 2 + 6 + 1 + 2 = 15.
    // Max stage = ALL (2) + max(VS=6, PS=7) = 9.
    assert_eq!(super::root_cost(&params), (15, 9));
}

#[test]
fn user_data_param_targets_user_data_space_b0_with_stage_visibility() {
    use windows::Win32::Graphics::Direct3D12::*;

    let p = super::user_data_param(8, D3D12_SHADER_VISIBILITY_PIXEL);
    assert_eq!(p.ParameterType, D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS);
    assert_eq!(p.ShaderVisibility, D3D12_SHADER_VISIBILITY_PIXEL);
    // SAFETY: `ParameterType` is `32BIT_CONSTANTS`.
    let c = unsafe { p.Anonymous.Constants };
    assert_eq!(c.ShaderRegister, 0);
    assert_eq!(c.RegisterSpace, cinder_shader::emit::USER_DATA_SPACE);
    assert_eq!(c.Num32BitValues, 8);
}

#[test]
fn hoisted_user_data_takes_the_first_root_indices_in_stage_order() {
    use windows::Win32::Graphics::Direct3D12::*;

    let mut params = Vec::new();
    let at = super::hoist_user_data(
        &mut params,
        &[(4, D3D12_SHADER_VISIBILITY_VERTEX), (0, D3D12_SHADER_VISIBILITY_PIXEL), (6, D3D12_SHADER_VISIBILITY_PIXEL)],
    );
    assert_eq!(at, [Some((0, 4)), None, Some((1, 6))]);
    assert_eq!(params.len(), 2);
    for (p, (dwords, visibility)) in params.iter().zip([(4, D3D12_SHADER_VISIBILITY_VERTEX), (6, D3D12_SHADER_VISIBILITY_PIXEL)]) {
        assert_eq!(p.ParameterType, D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS);
        assert_eq!(p.ShaderVisibility, visibility);
        // SAFETY: `ParameterType` is `32BIT_CONSTANTS`.
        assert_eq!(unsafe { p.Anonymous.Constants.Num32BitValues }, dwords);
    }
}

/// A translation of `stage` in the dense layout whose user data take places 0 to
/// `n - 1`, in an order a program might first read them: a root constant, the
/// base of the table at root parameter 1, then (`n` past 2) list words of that
/// table (`USER_TABLE_WORD`) and a host word last.
fn dense(stage: cinder_shader::HwStage, n: u32) -> cinder_shader::emit::HostShader {
    use cinder_shader::RootType;
    use cinder_shader::emit::{USER_GROUP_BASE, USER_TABLE_WORD, USER_ZERO, UserData};
    let host_word = if stage == cinder_shader::HwStage::Cs { USER_GROUP_BASE } else { USER_ZERO };
    let user_data = (0..n)
        .map(|index| {
            let (root, slot, dword) = match index {
                0 => (RootType::Constants, 0, 6),
                1 => (RootType::Table, 1, 0),
                i if i + 1 == n => (RootType::Other(host_word), 0, 0),
                i => (RootType::Other(USER_TABLE_WORD), 1, i - 2),
            };
            UserData { index, slot, root, dword }
        })
        .collect();
    cinder_shader::emit::HostShader {
        stage,
        dxil: Vec::new(),
        user_data,
        samplers: Vec::new(),
        static_samplers: Vec::new(),
        root_cbvs: Vec::new(),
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

/// The stages a pipeline is made of, with their root parameters' visibility: a
/// graphics pipeline has two at most, vertex or mesh and pixel.
const STAGES: [(cinder_shader::HwStage, windows::Win32::Graphics::Direct3D12::D3D12_SHADER_VISIBILITY); 4] = {
    use windows::Win32::Graphics::Direct3D12::*;
    [
        (cinder_shader::HwStage::Vs, D3D12_SHADER_VISIBILITY_VERTEX),
        (cinder_shader::HwStage::Ms, D3D12_SHADER_VISIBILITY_MESH),
        (cinder_shader::HwStage::Ps, D3D12_SHADER_VISIBILITY_PIXEL),
        (cinder_shader::HwStage::Cs, D3D12_SHADER_VISIBILITY_ALL),
    ]
};

#[test]
fn guard_rechecks_an_unknown_translation_only_after_waiting() {
    use super::super::{IndirectGuard, Translated};
    use cinder_shader::{HwStage, ResourceType, RootType, UsedResource};

    let check = |t: Option<&Translated>, expected| {
        let guard = IndirectGuard::new();
        let key = "abcdef0123456789";
        let waiting = guard.begin();
        assert!(guard.needed(10));
        guard.after_wait(10, key, "pipeline_pending", t);
        drop(waiting);
        assert_eq!(guard.needed(10), expected);
        assert_eq!(guard.needed(70), expected);
        assert!(!guard.needed(71));
        guard.after_wait(12, key, "pipeline_unavailable", t);
        assert_eq!(guard.needed(72), expected);
        assert!(!guard.needed(73));
        let ([activations, renewals, ..], _) = guard.take();
        assert_eq!([activations, renewals], [u64::from(expected); 2]);
    };
    check(None, true);
    let mut t = Translated {
        host: dense(HwStage::Cs, 1), used: Vec::new(), stores: false, stores_by_address: false,
        stores_images: false, threads: Some([8, 8, 1]), replaced: false, dispatch_x_divisor: 1,
    };
    check(Some(&t), false);
    t.host.root_uavs.push(3);
    check(Some(&t), true);
    t.host.root_uavs.clear();
    t.used.push(UsedResource {
        kind: ResourceType::Uav, root: RootType::Table, table_offset_dwords: 0, lower_bound: 0,
        stride: 4, dwords: 4, user_data: 0, slot: 0,
    });
    check(Some(&t), true);
    t.used.clear();
    t.stores_by_address = true;
    check(Some(&t), true);
    t.stores_by_address = false;
    t.replaced = true;
    check(Some(&t), true);
}

#[test]
fn dense_user_data_at_the_cap_fit_their_root_constants() {
    // Draws, mesh draws and dispatches set a stage's user data at their places
    // (`UserData::index`) in root constants of `user_data_dwords()` dwords, which also
    // size the buffer the shader declares. A program with list words stops at its
    // stage's cap, regardless of where the host puts that stage's constants.
    for (stage, visibility) in STAGES {
        let cap = cinder_shader::emit::user_words_cap(stage);
        let host = dense(stage, cap);
        assert_eq!(host.user_data_dwords(), cap, "{stage:?}");
        let mut params = Vec::new();
        let placed = super::hoist_user_data(&mut params, &[(host.user_data_dwords(), visibility)]);
        let (param, dwords) = placed[0].expect("user data");
        // SAFETY: `hoist_user_data` makes root constants.
        assert_eq!(unsafe { params[param as usize].Anonymous.Constants.Num32BitValues }, dwords);
        assert!(host.user_data.iter().all(|u| u.index < dwords), "{stage:?}");
        let inline = super::user_data_param(host.user_data_dwords(), visibility);
        // SAFETY: user_data_param constructs a constants parameter.
        assert_eq!(unsafe { inline.Anonymous.Constants.Num32BitValues }, cap);
    }
}

#[test]
fn the_largest_root_signatures_stay_within_their_budget() {
    use windows::Win32::Graphics::Direct3D12::*;
    use cinder_shader::emit::{
        SLOT_FAULTS, SLOT_MEMORY, SLOT_SHIFTS, SLOT_STRIDES, SLOT_TABLES,
        sites::{SLOT_RT_COUNTS, SLOT_RTAS},
    };
    use crate::rt::{SLOT_INSTANCES, SLOT_POOL};

    // Reference view sets from larpcity/larp c47e03de, shared_layout.
    // Cinder places these individually, with the same table/root cost rules.
    let range = D3D12_DESCRIPTOR_RANGE1::default();
    let most = |stage, visibility| {
        let (words, srvs, uavs): (u32, &[u8], &[u8]) = match visibility {
            D3D12_SHADER_VISIBILITY_ALL => (
                24,
                &[SLOT_TABLES, SLOT_SHIFTS, SLOT_STRIDES, SLOT_MEMORY, 3, SLOT_RTAS, SLOT_RTAS + 1, SLOT_RTAS + 2],
                &[SLOT_FAULTS, SLOT_INSTANCES, SLOT_INSTANCES + 1, SLOT_RT_COUNTS, SLOT_POOL],
            ),
            D3D12_SHADER_VISIBILITY_VERTEX => (20, &[SLOT_TABLES, SLOT_SHIFTS, SLOT_STRIDES, 2, 3, 0], &[]),
            D3D12_SHADER_VISIBILITY_MESH => (20, &[SLOT_TABLES, SLOT_SHIFTS, SLOT_STRIDES, 2, 3], &[]),
            D3D12_SHADER_VISIBILITY_PIXEL => (20, &[SLOT_TABLES, SLOT_SHIFTS, SLOT_STRIDES], &[]),
            _ => unreachable!(),
        };
        let cap = cinder_shader::emit::user_words_cap(stage);
        let mut params = vec![super::user_data_param(words.max(cap), visibility)];
        for (slots, kind) in [(srvs, D3D12_ROOT_PARAMETER_TYPE_SRV), (uavs, D3D12_ROOT_PARAMETER_TYPE_UAV)] {
            for &slot in slots {
                params.push(if super::tabled(kind, slot) {
                    D3D12_ROOT_PARAMETER1 {
                        ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                        Anonymous: D3D12_ROOT_PARAMETER1_0 {
                            DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE1 {
                                NumDescriptorRanges: 1,
                                pDescriptorRanges: &range,
                            },
                        },
                        ShaderVisibility: visibility,
                    }
                } else {
                    D3D12_ROOT_PARAMETER1 {
                        ParameterType: kind,
                        Anonymous: D3D12_ROOT_PARAMETER1_0 {
                            Descriptor: D3D12_ROOT_DESCRIPTOR1 {
                                ShaderRegister: u32::from(slot),
                                RegisterSpace: cinder_shader::emit::ROOT_CBV_SPACE,
                                Flags: D3D12_ROOT_DESCRIPTOR_FLAG_NONE,
                            },
                        },
                        ShaderVisibility: visibility,
                    }
                });
            }
        }
        params
    };
    let [vs, ms, ps, cs] = STAGES.map(|(stage, visibility)| most(stage, visibility));
    let mut largest = 0;
    for first in [&vs, &ms] {
        let pair: Vec<_> = first.iter().chain(&ps).copied().collect();
        let (total, _) = super::root_cost(&pair);
        assert!(total <= 56, "a graphics pair takes {total} root dwords, past its budget of 56");
        largest = largest.max(total);
    }
    let (compute, _) = super::root_cost(&cs);
    assert!(compute <= 49, "compute takes {compute} root dwords, past its budget of 49");
    assert!(largest.max(compute) <= D3D12_MAX_ROOT_COST);
    // The vertex and pixel pair is the largest: 20 + 20 constants, two tables, seven
    // descriptors.
    assert_eq!((largest, compute), (56, 49));
}

#[test]
fn a_program_with_list_words_has_the_lists_built_that_they_come_from() {
    use cinder_shader::emit::SLOT_TABLES;

    // A bind fills list words (`USER_TABLE_WORD`) from the lists it builds for the
    // program's tables (`State::bind`): a program that reads its list words alone,
    // without `t<SLOT_TABLES>`, still has them built.
    let translated = |host: cinder_shader::emit::HostShader| super::super::Translated {
        host,
        used: Vec::new(),
        stores: false,
        stores_by_address: false,
        stores_images: false,
        threads: None,
        replaced: false,
        dispatch_x_divisor: 1,
    };
    for (stage, _) in STAGES {
        let words = super::Plan::of(&translated(dense(stage, 8)));
        assert!(words.words && words.lists, "{stage:?}");
        let mut only = dense(stage, 8);
        only.user_data.retain(|u| u.root == cinder_shader::RootType::Other(cinder_shader::emit::USER_TABLE_WORD));
        let only = super::Plan::of(&translated(only));
        assert!(only.words && only.lists && only.tables.iter().any(|t| t.slot == 1));
        let mut listed = dense(stage, 2);
        listed.root_srvs.push(SLOT_TABLES);
        let listed = super::Plan::of(&translated(listed));
        assert!(!listed.words && listed.lists, "{stage:?}");
        let neither = super::Plan::of(&translated(dense(stage, 2)));
        assert!(!neither.words && !neither.lists, "{stage:?}");
    }
}
