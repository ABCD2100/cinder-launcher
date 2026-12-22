//! Anisotropic filtering override (`CINDER_ANISOTROPY`, compat `CINDER_ANISO`,
//! `LARP_ANISOTROPY`, `DARNER_ANISO`).
//!
//! Adapted from Darner `1a78403b` (GPL-3.0-or-later), with VODKA `#4160`
//! comparison-sampler protection: `Filter` reduction bits `(filter >> 7) & 3`
//! distinguish comparison (`1`) and min/max reduction (`2`/`3`) samplers; those
//! are always left untouched so shadow PCF and depth comparisons never change.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::{D3D12_FILTER, D3D12_SAMPLER_DESC, D3D12_STATIC_SAMPLER_DESC};

/// Parses a switch value to `0` (off/default), `2`, `4`, `8`, or `16`.
pub fn parse(value: &str) -> u32 {
    match value.trim().trim_end_matches(['x', 'X']).parse::<u32>() {
        Ok(n) if n >= 16 => 16,
        Ok(n) if n >= 8 => 8,
        Ok(n) if n >= 4 => 4,
        Ok(n) if n >= 2 => 2,
        _ => 0,
    }
}

fn cell() -> &'static AtomicU32 {
    static CELL: OnceLock<AtomicU32> = OnceLock::new();
    CELL.get_or_init(|| {
        let raw = std::env::var("CINDER_ANISOTROPY")
            .or_else(|_| std::env::var("CINDER_ANISO"))
            .or_else(|_| std::env::var("LARP_ANISOTROPY"))
            .or_else(|_| std::env::var("DARNER_ANISO"))
            .ok();
        AtomicU32::new(raw.as_deref().map_or(0, parse))
    })
}

/// Current minimum anisotropic filtering strength (`0` = title default).
pub(crate) fn strength() -> u32 {
    cell().load(Relaxed)
}

/// Updates the override strength live for samplers created from now on.
pub fn set(value: &str) {
    let new = parse(value);
    if cell().swap(new, Relaxed) != new {
        tracing::info!(
            strength = new,
            "CINDER_ANISOTROPY: anisotropic filtering override updated for new samplers (0 = off)"
        );
    }
}

fn eligible(filter: i32, min_lod: f32, max_lod: f32, strength: u32) -> bool {
    let reduction = (filter >> 7) & 3;
    let point = filter & 0x40 == 0 && filter & 0x14 == 0;
    // VODKA #4160: D3D12 selects comparison mode via Filter reduction bits, not ComparisonFunc.
    // Leave comparison (1) and min/max reduction (2/3) samplers untouched.
    strength != 0 && reduction == 0 && min_lod < max_lod && !point
}

/// Upgrades a non-comparison filtering sampler to anisotropic filtering at least
/// `strength` strong, keeping any higher anisotropy requested by the title.
pub(crate) fn apply(mut desc: D3D12_SAMPLER_DESC, strength: u32) -> D3D12_SAMPLER_DESC {
    if !eligible(desc.Filter.0, desc.MinLOD, desc.MaxLOD, strength) {
        return desc;
    }
    desc.Filter = D3D12_FILTER(0x55);
    desc.MaxAnisotropy = desc.MaxAnisotropy.max(strength.clamp(1, 16));
    desc
}

/// Same non-comparison anisotropic upgrade for root-signature static samplers.
pub(crate) fn apply_static(mut desc: D3D12_STATIC_SAMPLER_DESC, strength: u32) -> D3D12_STATIC_SAMPLER_DESC {
    if !eligible(desc.Filter.0, desc.MinLOD, desc.MaxLOD, strength) {
        return desc;
    }
    desc.Filter = D3D12_FILTER(0x55);
    desc.MaxAnisotropy = desc.MaxAnisotropy.max(strength.clamp(1, 16));
    desc
}

/// Applies the active anisotropic override to a dynamic sampler descriptor.
pub(crate) fn adjust(desc: D3D12_SAMPLER_DESC) -> D3D12_SAMPLER_DESC {
    let s = strength();
    if s == 0 {
        return desc;
    }
    static ANNOUNCED: std::sync::Once = std::sync::Once::new();
    ANNOUNCED.call_once(|| tracing::info!(strength = s, "CINDER_ANISOTROPY: overriding non-comparison samplers"));
    apply(desc, s)
}

/// Applies the active anisotropic override to a static sampler descriptor.
pub(crate) fn adjust_static(desc: D3D12_STATIC_SAMPLER_DESC) -> D3D12_STATIC_SAMPLER_DESC {
    let s = strength();
    if s == 0 {
        return desc;
    }
    apply_static(desc, s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Direct3D12::D3D12_COMPARISON_FUNC;

    fn desc(filter: i32, min_lod: f32, max_lod: f32) -> D3D12_SAMPLER_DESC {
        D3D12_SAMPLER_DESC {
            Filter: D3D12_FILTER(filter),
            MaxAnisotropy: 1,
            MinLOD: min_lod,
            MaxLOD: max_lod,
            ..Default::default()
        }
    }

    #[test]
    fn parses_expected_steps() {
        assert_eq!(parse("default"), 0);
        assert_eq!(parse("off"), 0);
        assert_eq!(parse(""), 0);
        assert_eq!(parse("1"), 0);
        assert_eq!(parse("2"), 2);
        assert_eq!(parse("4x"), 4);
        assert_eq!(parse("6"), 4);
        assert_eq!(parse("8"), 8);
        assert_eq!(parse("16x"), 16);
        assert_eq!(parse("32"), 16);
    }

    #[test]
    fn upgrades_non_comparison_filters_and_preserves_higher_title_strength() {
        let mut trilinear = desc(0x15, 0.0, 15.0);
        // Unused ComparisonFunc on an ordinary filter must NOT block upgrade (VODKA #4160).
        trilinear.ComparisonFunc = D3D12_COMPARISON_FUNC(8);
        let out = apply(trilinear, 16);
        assert_eq!((out.Filter.0, out.MaxAnisotropy), (0x55, 16));

        let mut own = desc(0x55, 0.0, 15.0);
        own.MaxAnisotropy = 16;
        assert_eq!(apply(own, 4).MaxAnisotropy, 16);
    }

    #[test]
    fn comparison_reduction_point_flat_and_off_stay_untouched() {
        for (d, s) in [
            (desc(0x95, 0.0, 15.0), 16),  // comparison linear (reduction == 1)
            (desc(0xd5, 0.0, 15.0), 16),  // comparison aniso (reduction == 1)
            (desc(0x115, 0.0, 15.0), 16), // minimum reduction (reduction == 2)
            (desc(0x195, 0.0, 15.0), 16), // maximum reduction (reduction == 3)
            (desc(0x00, 0.0, 15.0), 16),  // point
            (desc(0x15, 0.0, 0.0), 16),   // flat LOD
            (desc(0x15, 0.0, 15.0), 0),   // off
        ] {
            let out = apply(d, s);
            assert_eq!((out.Filter.0, out.MaxAnisotropy), (d.Filter.0, d.MaxAnisotropy));
        }
    }
}
