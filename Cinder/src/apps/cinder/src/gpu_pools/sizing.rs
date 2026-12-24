// SPDX-License-Identifier: GPL-3.0-or-later
//! PengVIn 789ee140fe5e85ee299466309e2036eb356c01b4, crates/pengvin-game/src/
//! graphics_settings.rs and pool_sizes.rs, adapted to Cinder's settings keys,
//! 16-pixel render grid, WC allocator and reserved alias sections.

use cinder_game::console_preset::{PS5, PS5_PRO, SERIES_X};

// Series S and Series X values, in the order used by graphics_settings.rs.
// Boolean switches in this table are off in both presets unless noted.
// sharpen_enabled is already on in both, so neither choice exceeds stock.
const LIMITS: &[(&str, f64, f64)] = &[
    ("ambient_lighting_quality", 1., 1.),
    ("directional_shadow_quality", 1., 2.), // Cinder uses the native Series X High value.
    ("global_illumination_quality", 1., 1.),
    ("hair_quality", 1., 2.),
    ("lighting_quality", 1., 1.),
    ("local_shadow_quality", 0., 2.),
    ("mirror_quality", 2., 2.),
    ("particle_quality", 1., 1.),
    ("reflection_quality", 0., 0.),
    ("subsurface_scatter_quality", 1., 1.),
    ("tessellation", 0., 2.),
    ("texture_quality", 1., 2.),
    ("alpha_transmission", 2., 2.),
    ("bvh_quality", 0., 2.),
    ("decal_quality", 2., 2.),
    ("deepsurface_quality", 2., 2.),
    ("directional_screen_space_shadow_quality", 0., 0.),
    ("fur_display_quality", 1., 1.),
    ("grass_lod", 0.8, 1.),
    ("hair_gpu_memory_budget", 0., 2.),
    ("hair_simulation_quality", 0., 2.),
    ("object_detail_distance", 1., 1.),
    ("texture_streaming_quality", 0., 1.),
    ("particle_lighting_quality", 0., 2.),
    ("pom_quality", 1., 1.),
    ("rt_directional_shadows", 0., 0.),
    ("rt_local_shadows", 0., 0.),
    ("rt_lod_light_shadows", 0., 0.),
    ("scattering_volume_quality", 1., 1.),
    ("shadow_alpha_shadow_quality", 0., 1.),
    ("shadow_alpha_tinted_shadows", 0., 1.),
    ("shadow_grass_shadows", 0., 1.),
    ("shadow_long_shadows", 0., 0.),
    ("shadow_soft_shadows", 2., 2.),
    ("terrain_quality", 0., 1.),
    ("terrain_shadow_quality", 1., 1.),
    ("tree_quality", 0., 1.),
    ("tree_tessellation_enabled", 0., 0.),
    ("imposter_quality", 0., 1.),
    ("vehicle_lod_bias", 0., 0.),
    ("vehicle_texture_limit", 1., 3.),
    ("vehicle_hd_count", 0., 2.),
    ("volumetrics_lighting_quality", 0., 1.),
    ("volumetrics_raymarch_quality", 1., 1.),
    ("volumetrics_raymarch_resolution_unclamped", 0., 0.),
    ("water_lighting_quality", 2., 2.),
    ("water_reflection_res_x", 512., 512.),
    ("water_reflection_res_y", 256., 256.),
    ("water_simulation_quality", 1., 2.),
    ("water_surface_wave_sim_quality", 1., 2.),
    ("water_tessellation_quality", 0., 0.),
    ("weapon_texture_limit", 0., 1.),
    ("world_height_shadow_quality", 0., 0.),
    ("timecycle_quality", 0., 1.),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Quality {
    SeriesS,
    SeriesX,
    AboveX,
}

pub(super) fn quality(preset: Option<u32>, value: impl Fn(&str) -> Option<f64>) -> Quality {
    if preset == Some(PS5_PRO) {
        return Quality::AboveX;
    }
    let mut above_s =
        matches!(preset, Some(SERIES_X | PS5)) || value("decoration_texture_shift") == Some(0.);
    for &(key, s, x) in LIMITS {
        if let Some(v) = value(key) {
            if v > x {
                return Quality::AboveX;
            }
            above_s |= v > s;
        }
    }
    if above_s {
        Quality::SeriesX
    } else {
        Quality::SeriesS
    }
}

const QHD: u64 = 2560 * 1440;
const UHD: u64 = 3840 * 2160;
const X_HEAP: u64 = 2199;
const X_TRANSIENT: u64 = 710;
const PRO_HEAP: u64 = 3840;
const PRO_TRANSIENT: u64 = 896;
// wcdemand commits pages but retains the title's u32 offsets. Rounding
// PengVIn's 4095 MiB up to a 2 MiB heap page would wrap the allocator.
const MAX_HEAP: u64 = 4094;
// PengVIn apps/pengvin/src/shadows.rs and d3d12x::SHADOW_TILE: two vertical
// four-cascade atlases, 2048 and 1024 -> 4096. Estimate 4 B/texel and a
// complete mip chain (4/3) for both. This is headroom, not measured use.
const ATLAS_DELTA_MB: u64 = (2 * 4096 * 4096 - 2048 * 2048 - 1024 * 1024) * 4 * 4 * 4 / 3 >> 20;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Plan {
    pub heap_mb: u64,
    pub pages: u32,
    pub limited: bool,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Boot {
    pub series_s: bool,
    pub quality: Quality,
    pub output: (u32, u32),
    pub scale: Option<f64>,
    pub sun_atlas: bool,
}

impl Boot {
    // At this point DLSS/FSR may still fail to load. Calling dlss::render_size
    // here would freeze that decision and also change the mip bias. Reserve
    // enough for the title's 2/3 fallback as well as the requested grid.
    fn pixels(self) -> Option<(u64, u64)> {
        let (w, h) = self.output;
        if !(16..=16384).contains(&w) || !(16..=16384).contains(&h) {
            return None;
        }
        let scale = self.scale.unwrap_or(0.);
        if self.scale.is_some() && !(0.33..=1.).contains(&scale) {
            return None;
        }
        let side = |n: u32| {
            let grid = (f64::from(n) * f64::from(scale as f32) / 16.).round() as u32;
            u64::from((grid.min(n / 16) * 16).max(n * 2 / 3))
        };
        Some((u64::from(w) * u64::from(h), side(w) * side(h)))
    }

    // Cinder can change quality and render scale without restarting. Never
    // shrink its existing address reservations to the smaller Linux minima.
    // Alias pages are virtual and Cinder already uses the largest legal count.
    // Spend at most the remaining WC address space on one additional full
    // output surface group (4 x RGBA8), rounded to 2 MiB.
    pub fn windows_plan(self, vram_mb: u64, ram_gb: u64) -> Option<Plan> {
        let mut plan = self.plan(vram_mb, ram_gb)?;
        let (output, _) = self.pixels()?;
        let extra = if self.sun_atlas {
            ATLAS_DELTA_MB
        } else if self.quality == Quality::AboveX {
            (output * 16).div_ceil(1 << 20)
        } else {
            0
        };
        let target = (PRO_HEAP + extra).next_multiple_of(2);
        plan.heap_mb = plan.heap_mb.max(target.min(Self::cap(vram_mb, ram_gb)));
        plan.pages = u16::MAX as u32;
        plan.limited |= plan.heap_mb < target;
        Some(plan)
    }

    fn cap(vram_mb: u64, ram_gb: u64) -> u64 {
        (vram_mb.saturating_mul(2) / 3)
            .min(ram_gb.saturating_mul(512))
            .clamp(PRO_HEAP, MAX_HEAP)
            & !1
    }

    pub fn plan(self, vram_mb: u64, ram_gb: u64) -> Option<Plan> {
        let (output, render) = self.pixels()?;
        let heavy = self.quality == Quality::AboveX || self.sun_atlas;
        let above_s =
            self.quality != Quality::SeriesS || output > 1920 * 1080 || render > 1280 * 720;
        if !heavy && render <= QHD && output <= UHD && !(self.series_s && above_s) {
            return None;
        }

        let (mut heap, mut transient) = if render > QHD {
            let extra = (1024 * (render - QHD) / (UHD - QHD)).max(1024);
            let need = 183 + 135 * render / 1_000_000;
            (X_HEAP + extra, (need * 115).div_ceil(100))
        } else {
            (X_HEAP, X_TRANSIENT)
        };
        if heavy {
            heap = if render > QHD {
                (heap + PRO_HEAP - X_HEAP + 1024).next_multiple_of(64)
            } else {
                PRO_HEAP
            };
            transient = transient.max(PRO_TRANSIENT);
        }
        // Wider native outputs also grow the output-dependent render targets.
        if output > UHD {
            heap = heap.max((X_HEAP * output).div_ceil(UHD));
            transient = transient.max((X_TRANSIENT * output).div_ceil(UHD));
        }

        // Cinder #4585 reached 0x975d pages at 4K Ultra. Allow a live F10
        // reset to native at this output, with the same 15% margin as above.
        // The HLE identifies its reserved section by *count* alone. Keep an
        // odd, non-MiB count as in hooks::capacities instead of a common
        // power of two shared by other physical allocations.
        let live_pages = (0x975d * output * 115).div_ceil(UHD * 100);
        let atlas_pages = if self.sun_atlas {
            (ATLAS_DELTA_MB * 16 * 115).div_ceil(100)
        } else {
            0
        };
        let pages = ((transient * 16).max(live_pages) + atlas_pages) | 1;
        // More than Cinder's normal 3840 MiB is opt-in headroom only on a
        // known adapter. Leave the streamer's third of VRAM and at least
        // half of host RAM outside the WC reservation.
        let cap = Self::cap(vram_mb, ram_gb);
        let heap_mb = heap.next_multiple_of(2).min(cap);
        Some(Plan {
            heap_mb,
            pages: pages.min(u16::MAX as u64) as u32,
            limited: heap_mb < heap || pages > u16::MAX as u64,
        })
    }
}
