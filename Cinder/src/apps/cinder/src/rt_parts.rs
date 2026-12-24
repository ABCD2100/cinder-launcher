// SPDX-License-Identifier: GPL-3.0-or-later
// Adapted from PengVIn contributors, rad:z2K8fticzSEZb5PF9YDFk2GHY3V3b
// 789ee140fe5e85ee299466309e2036eb356c01b4, apps/pengvin/src/settings.rs
// (parts_off), crates/pengvin-gpu/src/{host_rt/parts,d3d12x/rq_null_tlas}.rs
// and crates/pengvin-game/src/graphics_settings.rs (retail parser metadata).
//! Independent, launch-only ray misses. Keep the title's presets, targets,
//! scene builds, dispatches and denoisers, including when all parts are off.
//! In particular, lowering GI quality alone cannot implement this switch.

const RETAIL: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
const IMAGE_SIZE: usize = 0xb06_d000;

// fwGraphicsSettings and fwAdvancedGraphicsSettings: descriptor name/size,
// member name/type and corresponding offset-table entries. Read only.
const SITES: &[(usize, &[u8])] = &[
    (0x6c3_7020, &[0xbe, 0x3e, 0x9f, 0x29, 0x80, 0, 0, 0]),
    (0x6c3_6d31, &[0xfa, 0x16, 0x8b, 0x08, 0x0e]), // globalIlluminationQuality
    (0x6c3_7060, &[0, 0, 0x48, 0]),
    (0x6c3_6ea7, &[0x16, 0x5f, 0xed, 0xe8, 0x0e]), // reflectionQuality
    (0x6c3_707c, &[0, 0, 0x64, 0]),
    (0x6c3_8590, &[0x53, 0x37, 0xdc, 0x66, 0x48, 1, 0, 0]),
    (0x6c3_7d67, &[0xe2, 0xa3, 0x05, 0x87, 0x0e]), // rtDirectionalShadows
    (0x6c3_7d9e, &[0x10, 0xd0, 0xfc, 0xdb, 0x0e]), // rtLocalShadows
    (0x6c3_8630, &[0, 0, 0xa8, 0, 0, 0, 0xac, 0]),
];

// PengVIn uses FNV-1a of the program code (IDs below). Cinder keys both
// translated and replaced compute programs by the container's BLAKE3 prefix.
// Matched by shipped program name in shaders/replace/*.compute.hlsl.
const REFLECTIONS: [&str; 7] = [
    "be59cd593738e557", // 0xe9c1c1e0 PPR_Raytrace
    "6d7fe7745ab9c6d8", // 0xf5ac780e RaytraceVBuffer_RayBinning_ShaderBinning_Mixed_WithFar
    "41d9434155880e8a", // 0x75305ff8 RaytraceVBuffer_RayBinning_ShaderBinning_Mixed
    "08e50a381bf0a55d", // 0x7aeb02d1 RaytraceVBuffer_RayBinning_ShaderBinning_Shared
    "8e5d070d8d4793ea", // 0x865495e4 RaytraceVBuffer_RayBinning_ShaderBinning_Shared_WithFar
    "381ef16494cc782d", // 0xa5500c72 RaytraceVBuffer_ShaderBinning_WithFar
    "0fa0a1fcb90a8d21", // 0xc1c10d9b RaytraceVBuffer_ShaderBinning
];

const LIGHTING: [&str; 14] = [
    "b58eb3ca6ee46427", // 0xc778b5f2 IrradianceCache_GatherVBuffer_WithFar
    "a74a0746279f960d", // 0xc4ec295b IrradianceCache_GatherVBuffer
    "f607780aa8e502d0", // 0x1793168f IrradianceCache_ShadowTrace_WithFar
    "5f13c9550dc4ab39", // 0x8f007738 IrradianceCache_ShadowTrace
    "3592426e3e9142d8", // 0xcfd143c2 Primary_GatherVBuffer_WithFar
    "aeb93e0888250bd3", // 0x48e74237 Primary_GatherVBuffer
    "f76abe011ea678b3", // 0x0fd6e973 ScreenProbes_TraceRays_BVH_Mixed_ShaderBinning
    "d5f6125b52723fc9", // 0xebd6852d ScreenProbes_TraceRays_BVH_Mixed_ShaderBinning_WithFar
    "0f9382de73901605", // 0xec00f895 ScreenProbes_TraceRays_BVH_Shared_ShaderBinning
    "ca91c1392fd098a4", // 0x106be9ce ScreenProbes_TraceRays_BVH_Shared_ShaderBinning_WithFar
    "9ac4b1d124bf5473", // 0x49feac3c ScreenProbes_TraceRays_RayBinning_BVH_Mixed_ShaderBinning
    "f22a76fcb967ee59", // 0x7092fb0d ScreenProbes_TraceRays_RayBinning_BVH_Mixed_ShaderBinning_WithFar
    "306e8053bb5c7b83", // 0x62142fc4 ScreenProbes_TraceRays_RayBinning_BVH_Shared_ShaderBinning_WithFar
    "3adb6fc86da11a5b", // 0x07a72baf ScreenProbes_TraceRays_RayBinning_BVH_Shared_ShaderBinning
];

const SHADOWS: [&str; 33] = [
    "32ed072b9f845048", // 0xb4ced3ec LaserLightShadowRaytracing
    "b0f711280e298008", // 0xc5b209ab RTDistantLODLightShadow
    "a1b20bc47e3c9597", // 0x6fcc4cb0 RTDistantShadowTrace32_Tiled
    "e8c962358d862e3f", // 0xc7dcd663 RTDistantShadowTraceLeakPlug32_Tiled
    "afeea48bbb9913ad", // 0x3a87e43f RTDistantShadowTraceLeakPlugTemporalUpsample4X32_Tiled
    "17829ac71aab4e8d", // 0xddbcf64c RTDistantShadowTraceTemporalUpsample4X32_Tiled
    "881646f629ed5b13", // 0x0dd28ca6 RTShadowTrace32HQFarOnly
    "e9c39e7efe3c508d", // 0x9f5efd21 RTShadowTrace32HQ
    "534b3645dd344ab2", // 0x423ad4fb RTShadowTrace32HQ_TiledFarOnly
    "fb515ca95d694c18", // 0x44d51a6b RTShadowTrace32HQ_Tiled
    "b1e1f8b58b12a8bb", // 0x19b0078c RTShadowTrace32TemporalHQFarOnly
    "43ce3255529b200a", // 0x87406d32 RTShadowTrace32TemporalHQ
    "a96bb7e19625fc8d", // 0xddabdcda RTShadowTrace32TemporalHQ_OneOver2RPPFarOnly
    "c2d3fdeffa839418", // 0x1ecc6bdc RTShadowTrace32TemporalHQ_OneOver2RPP
    "a41f0b553a07e79d", // 0x9471e6d4 RTShadowTrace32TemporalHQ_OneOver2RPP_TiledFarOnly
    "ffd9788ba9fec033", // 0xcb27e24b RTShadowTrace32TemporalHQ_OneOver2RPP_Tiled
    "9701445db7a7e2f9", // 0x3bdca31b RTShadowTrace32TemporalHQ_OneOver4RPPFarOnly
    "9ad3577822ed8af2", // 0xed16b197 RTShadowTrace32TemporalHQ_OneOver4RPP
    "22f3f0f74693bff9", // 0x596b22d4 RTShadowTrace32TemporalHQ_OneOver4RPP_TiledFarOnly
    "693d1d787d4a22eb", // 0xf3824cb5 RTShadowTrace32TemporalHQ_OneOver4RPP_Tiled
    "f656e96a62bb116b", // 0x6044bf76 RTShadowTrace32TemporalHQ_OneOver8RPPFarOnly
    "d50c03da6d935d87", // 0x4625ca4e RTShadowTrace32TemporalHQ_OneOver8RPP
    "221925bf9ed4e06e", // 0xb5209f3b RTShadowTrace32TemporalHQ_OneOver8RPP_TiledFarOnly
    "7ec122fc9eedf367", // 0xc62f8300 RTShadowTrace32TemporalHQ_OneOver8RPP_Tiled
    "813783478ebb80e6", // 0xf080b0cf RTShadowTrace32TemporalHQ_TiledFarOnly
    "1250dc0656b3c091", // 0x76bc4f8e RTShadowTrace32TemporalHQ_Tiled
    "559d9f0184e15fe3", // 0x4c3d2e6c TraceShadowRays_Checkerboard
    "96ccb14ef981fd85", // 0x41bffdc1 TraceShadowRays_Eighth
    "dbdbf36298727135", // 0xeed669c8 TraceShadowRays_FullAdaptive
    "07c93bfb77fecebb", // 0x0b6e913a TraceShadowRays_Full
    "4e816e1ef600ddcf", // 0x6f69776b TraceShadowRays_Fullres
    "002e93a6cc2aa355", // 0x7e3aa9c3 TraceShadowRays_Half
    "0e64f14fae060d04", // 0xfa2d6699 TraceShadowRays_Quarter
];

// Same order as Part::ALL. Only explicit zero opts out, even for malformed
// values or a launcher that sets "1" to inherit.
const PARTS: [(&str, &[&str]); 3] = [
    ("CINDER_RT_REFLECTIONS", &REFLECTIONS),
    ("CINDER_RT_LIGHTING", &LIGHTING),
    ("CINDER_RT_SHADOWS", &SHADOWS),
];

fn disabled(values: [Option<&str>; 3]) -> Vec<&'static str> {
    PARTS
        .into_iter()
        .zip(values)
        .filter(|(_, value)| value.map(str::trim) == Some("0"))
        .flat_map(|((_, programs), _)| programs.iter().copied())
        .collect()
}

fn compatible(hash: &str, size: usize, matches: impl Fn(usize, &[u8]) -> bool) -> bool {
    hash.eq_ignore_ascii_case(RETAIL)
        && size == IMAGE_SIZE
        && SITES
            .iter()
            .all(|&(rva, bytes)| rva + bytes.len() <= size && matches(rva, bytes))
}

/// Called by run after shader_replace::open and before title threads run.
pub(crate) fn install(hash: &str, base: usize, size: usize) -> anyhow::Result<()> {
    let values = PARTS.map(|(name, _)| std::env::var(name).ok());
    let programs = disabled(values.each_ref().map(|s| s.as_deref()));
    if programs.is_empty() {
        return Ok(());
    }
    if base == 0
        || base.checked_add(size).is_none()
        || !compatible(hash, size, |rva, bytes| {
            // SAFETY: run supplies the mapped image. Only fixed, bounds-checked
            // parser metadata is read, before the title can modify it.
            unsafe { std::slice::from_raw_parts((base + rva) as *const u8, bytes.len()) == bytes }
        })
    {
        tracing::warn!("RT parts: unrecognized retail image, retaining original bindings");
        return Ok(());
    }
    cinder_gpu::shader_replace::force_ray_misses(&programs).map_err(anyhow::Error::msg)?;
    tracing::info!(
        reflections_off = programs.contains(&REFLECTIONS[0]),
        lighting_off = programs.contains(&LIGHTING[0]),
        shadows_off = programs.contains(&SHADOWS[0]),
        "RT parts: forced ray misses for {} compute programs",
        programs.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_zero_forces_misses_and_each_part_is_independent() {
        for value in [
            None,
            Some(""),
            Some("1"),
            Some("off"),
            Some("-1"),
            Some("00"),
        ] {
            assert!(disabled([value; 3]).is_empty());
        }
        for mask in 0..8 {
            let programs = disabled(std::array::from_fn(|i| {
                (mask & (1 << i) != 0).then_some(" 0 ")
            }));
            for (i, (_, part)) in PARTS.iter().enumerate() {
                for hash in *part {
                    assert_eq!(programs.contains(hash), mask & (1 << i) != 0);
                }
            }
        }
    }

    #[test]
    fn all_programs_have_structure_views_and_only_shadows_read_heap_tlas() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/replace");
        let mut seen = std::collections::HashSet::new();
        let mut heap = 0;
        for hash in disabled([Some("0"); 3]) {
            assert!(seen.insert(hash), "{hash}");
            let views = std::fs::read_to_string(dir.join(format!("{hash}.compute.views"))).unwrap();
            let mut entries = views.lines().map(str::trim);
            assert!(entries.clone().any(|l| l.starts_with("0 ")), "{hash}");
            if entries.any(|l| l == "heap") {
                assert!(SHADOWS.contains(&hash));
                heap += 1;
            }
        }
        assert_eq!((seen.len(), heap), (54, 5));
        // DeferredGather, RaytraceShadows, GatherAlphaVBuffer and non-lighting queries.
        for hash in [
            "be1e7049f0bd75d0",
            "0873f80dd84a3c5c",
            "36f04a4ed0ad1d9b",
            "caf96a3229145fa6",
            "02737aba304c298a",
        ] {
            assert!(!seen.contains(hash));
        }
    }

    #[test]
    fn reject_other_builds_short_images_and_each_changed_site() {
        assert!(!compatible("unknown", IMAGE_SIZE, |_, _| unreachable!()));
        assert!(!compatible(RETAIL, IMAGE_SIZE - 1, |_, _| unreachable!()));
        for &(bad, _) in SITES {
            assert!(!compatible(RETAIL, IMAGE_SIZE, |rva, _| rva != bad));
        }
    }

    #[test]
    #[ignore = "needs CINDER_RETAIL_IMAGE"]
    fn retail_image_matches_hash_and_all_parser_records() {
        let file = std::fs::read(std::env::var_os("CINDER_RETAIL_IMAGE").unwrap()).unwrap();
        let info = cinder_pe::ImageInfo::parse(&file).unwrap();
        let hash = blake3::hash(&file).to_hex();
        assert!(compatible(
            &hash,
            info.size_of_image as usize,
            |rva, bytes| {
                let at = info.rva_to_file_offset(rva as u32).unwrap() as usize;
                assert_eq!(&file[at..at + bytes.len()], bytes, "{rva:#x}");
                true
            }
        ));
    }
}
