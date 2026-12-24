use super::*;
use cinder_game::console_preset::{PS5, PS5_PRO, SERIES_S, SERIES_X};
use cinder_loader::DetourError;
use sizing::Quality::{AboveX, SeriesS, SeriesX};

fn sites() -> &'static Capacities {
    cinder_game::hooks::hooks(RETAIL)
        .unwrap()
        .capacities
        .as_ref()
        .unwrap()
}

const STOCK: Boot = Boot {
    series_s: false,
    quality: SeriesX,
    output: (3840, 2160),
    scale: None,
    sun_atlas: false,
};

#[test]
fn only_retail_auto_opts_in() {
    for mode in [
        None,
        Some("off"),
        Some("1"),
        Some("on"),
        Some(""),
        Some("invalid"),
    ] {
        assert!(!requested(RETAIL, mode));
    }
    assert!(!requested("unknown", Some("auto")));
    assert!(requested(RETAIL, Some(" Auto ")));
    assert!(!installed(0));
    assert!(install("unknown", usize::MAX, IMAGE_SIZE).is_ok());
}

#[test]
fn console_and_explicit_graphics_thresholds() {
    for (preset, expected) in [
        (SERIES_S, SeriesS),
        (PS5, SeriesX),
        (SERIES_X, SeriesX),
        (PS5_PRO, AboveX),
    ] {
        assert_eq!(sizing::quality(Some(preset), |_| None), expected);
    }
    for (key, raw, expected) in [
        ("decoration_texture_shift", "0", SeriesX),
        ("grass_lod", "1", SeriesX),
        ("bvh_quality", "high", SeriesX),
        ("vehicle_texture_limit", "ultra", SeriesX),
        ("vehicle_hd_count", "3", AboveX),
        ("rt_local_shadows", "medium", AboveX),
        ("water_reflection_res_x", "512", SeriesS),
        ("water_reflection_res_y", "512", AboveX),
        ("object_detail_distance", "2", AboveX),
        ("ambient_lighting_quality", "high", AboveX),
        ("hair_quality", "high", SeriesX),
        ("particle_lighting_quality", "ultra", AboveX),
        ("scattering_volume_quality", "high", AboveX),
        ("terrain_quality", "medium", SeriesX),
        ("terrain_shadow_quality", "high", AboveX),
        ("volumetrics_raymarch_quality", "ultra", AboveX),
        ("sharpen_enabled", "on", SeriesS),
    ] {
        let v = value(key, raw, None).unwrap_or_else(|| panic!("{key}={raw}"));
        assert_eq!(
            sizing::quality(None, |k| (k == key).then_some(v)),
            expected,
            "{key}"
        );
    }
    assert_eq!(
        value("upscaler_mode", "performance", Some("0.78")),
        Some(0.78)
    );
    assert_eq!(value("upscaler_mode", "native", Some("NaN")), Some(1.));
    assert_eq!(value("bvh_quality", "4", None), None);
}

#[test]
fn stock_is_left_to_existing_hooks_and_promotions_cover_both_pools() {
    let s = Boot {
        series_s: true,
        quality: SeriesS,
        output: (1920, 1080),
        ..STOCK
    };
    for boot in [
        s,
        STOCK,
        Boot {
            scale: Some(2. / 3.),
            ..s
        },
        Boot {
            scale: Some(2. / 3.),
            ..STOCK
        },
    ] {
        assert_eq!(boot.plan(8192, 16), None);
    }
    for boot in [
        Boot {
            scale: Some(0.77),
            ..s
        },
        Boot {
            quality: SeriesX,
            ..s
        },
        Boot {
            output: (1920, 1200),
            ..s
        },
    ] {
        let p = boot.plan(8192, 16).unwrap();
        assert_eq!(p.heap_mb, 2200);
        assert!(p.pages >= 710 * 16);
    }
    let pro = Boot {
        quality: AboveX,
        output: (2560, 1440),
        ..STOCK
    }
    .plan(8192, 16)
    .unwrap();
    assert_eq!(pro.heap_mb, 3840);
    assert!(pro.pages >= 896 * 16);
}

#[test]
fn native_4k_ultra_and_sun_atlas_stay_in_windows_limits() {
    let native = Boot {
        scale: Some(1.),
        ..STOCK
    };
    let ultra = Boot {
        quality: AboveX,
        ..native
    };
    let atlas = Boot {
        sun_atlas: true,
        ..ultra
    };
    assert_eq!(native.plan(8192, 16).unwrap().heap_mb, 3224);
    let p = ultra.plan(8192, 16).unwrap();
    assert_eq!(p.heap_mb, 4094);
    assert!(p.limited);
    assert!(p.pages > 0x975d);
    assert!(atlas.plan(8192, 16).unwrap().pages >= p.pages + 576 * 16);
    assert!(
        Boot {
            sun_atlas: true,
            ..STOCK
        }
        .plan(8192, 16)
        .is_some()
    );
    for (vram, ram) in [(0, 0), (4096, 32), (8192, 4)] {
        assert_eq!(ultra.plan(vram, ram).unwrap().heap_mb, 3840);
    }
    for output in [(5120, 2160), (16384, 16384)] {
        let p = Boot { output, ..atlas }.plan(u64::MAX, u64::MAX).unwrap();
        assert_eq!(p.pages, 0xffff);
        assert!(p.pages.checked_mul(65536).is_some());
        assert!(p.heap_mb << 20 < u32::MAX as u64);
    }
    assert!(
        Boot {
            output: (u32::MAX, 0),
            ..atlas
        }
        .plan(8192, 32)
        .is_none()
    );
    for scale in [f64::NAN, f64::INFINITY, 0.32, 1.1] {
        assert!(
            Boot {
                scale: Some(scale),
                ..atlas
            }
            .plan(8192, 32)
            .is_none()
        );
    }
}

#[test]
fn every_consumer_moves_before_counts_and_failure_rolls_back() {
    let base = 0x1_4000_0000;
    let table = base + 0x7000_0000;
    let p = Boot {
        quality: AboveX,
        ..STOCK
    }
    .plan(8192, 32)
    .unwrap();
    let group = writes(sites(), base, table, &p).unwrap();
    for w in &group[..4] {
        let delta = i32::from_le_bytes(w.new[3..].try_into().unwrap());
        assert_eq!((w.at + 7).checked_add_signed(delta as isize), Some(table));
        assert_eq!(w.new[..3], w.old[..3]);
    }
    for w in &group[4..6] {
        assert_eq!(w.new, (p.heap_mb << 20).to_le_bytes());
    }
    assert_eq!(group[6].new[1..5], p.pages.to_le_bytes());
    assert_eq!(group[6].new[6..10], p.pages.to_le_bytes());
    assert!(writes(sites(), base, usize::MAX, &p).is_err());
    assert!(writes(sites(), base, table, &Plan { pages: 65536, ..p }).is_err());
    assert!(writes(sites(), base, table, &Plan { heap_mb: 4095, ..p }).is_err());
    for fail in 0..group.len() {
        for finalize in [false, true] {
            let mut changed = Vec::new();
            let result = commit(&group, |at, old, new| {
                if at == group[fail].at && new == group[fail].new {
                    if finalize {
                        changed.push(at);
                        return Err(DetourError::Finalize {
                            address: at,
                            restored: true,
                            flushed: false,
                        });
                    }
                    return Err(DetourError::Protect(at));
                }
                if changed.last() == Some(&at) {
                    changed.pop();
                    assert_eq!(old, group[changed.len()].new);
                    assert_eq!(new, group[changed.len()].old);
                } else {
                    changed.push(at);
                }
                Ok(())
            });
            assert!(result.is_err() && changed.is_empty());
        }
    }
}

#[test]
fn rejects_each_mismatched_signature_before_writing() {
    let mut count = 0;
    verify(sites(), |_, _| {
        count += 1;
        true
    })
    .unwrap();
    assert_eq!(count, 9);
    for reject in 0..count {
        let mut i = 0;
        assert!(
            verify(sites(), |_, _| {
                i += 1;
                i != reject + 1
            })
            .is_err()
        );
    }
}

#[test]
#[ignore = "needs CINDER_RETAIL_IMAGE"]
fn retail_image_matches_all_pool_sites() {
    let file = std::fs::read(std::env::var_os("CINDER_RETAIL_IMAGE").unwrap()).unwrap();
    assert_eq!(blake3::hash(&file).to_hex().as_str(), RETAIL);
    let info = cinder_pe::ImageInfo::parse(&file).unwrap();
    assert_eq!(info.size_of_image as usize, IMAGE_SIZE);
    verify(sites(), |at, bytes| {
        let off = info.rva_to_file_offset(at as u32).unwrap() as usize;
        file[off..off + bytes.len()] == *bytes
    })
    .unwrap();
}

#[test]
fn windows_preserves_f10_headroom_and_scales_only_within_limits() {
    let high = Boot {
        quality: AboveX,
        scale: Some(2. / 3.),
        ..STOCK
    };
    let plan = high.windows_plan(20420, 48).unwrap();
    assert_eq!((plan.heap_mb, plan.pages), (3968, 65535));
    assert_eq!(high.windows_plan(0, 0).unwrap().heap_mb, 3840);
    assert_eq!(
        Boot {
            sun_atlas: true,
            ..high
        }
        .windows_plan(20420, 48)
        .unwrap()
        .heap_mb,
        4094
    );
    assert_eq!(
        Boot {
            scale: Some(1.),
            ..STOCK
        }
        .windows_plan(20420, 48)
        .unwrap()
        .heap_mb,
        3840
    );
    assert!(STOCK.windows_plan(20420, 48).is_none());
}
