// SPDX-License-Identifier: GPL-3.0-or-later
//! Adapted from PengVIn 789ee140fe5e85ee299466309e2036eb356c01b4,
//! apps/pengvin/src/shadows.rs and game/hooks/table.rs. Startup only.
//! Use the game's own allocation, viewport, projection and resolve paths.
//! Cinder does not have PengVIn's Vulkan depth reconstruction or split C2
//! caster pass. Keep C3 and depth normalization unchanged, and extend the
//! middle splits less than the increase in texel density.

use anyhow::{Result, ensure};
use std::sync::atomic::{AtomicUsize, Ordering};

const RETAIL: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
const IMAGE_SIZE: usize = 0xb06_d000;
const SIDE: u32 = 4096;
const _: () = assert!(SIDE * 4 <= 16384);
const EXTEND: f32 = 1.5;
static BASE: AtomicUsize = AtomicUsize::new(0);
std::thread_local! {
    // Consumed once at publication, never applied to another render thread.
    static EXTENDED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

// Original call RVA and callee. The four size sites must agree on both
// allocations, companion textures and the reported shadow render scale.
const SIZE: usize = 0x1ce_8bb0;
const MIPS: usize = 0x328_f680;
const RESOLUTION: usize = 0x98_05c0;
const DISABLED: usize = 0x53d_0280;
const CALLS: [(usize, usize); 7] = [
    (0xcc_38e6, SIZE),
    (0xcc_39e2, SIZE),
    (0x5a4_0f85, SIZE),
    (0x5ad_0aae, SIZE),
    (0x97_e023, RESOLUTION),
    (0x97_f542, DISABLED),
    (0x1ce_8c0b, MIPS),
];

fn call(site: usize, target: usize) -> [u8; 5] {
    let [a, b, c, d] = (target as i32 - site as i32 - 5).to_le_bytes();
    [0xe8, a, b, c, d]
}

fn requested(preset: u32, alternate: u32, slot: u8, size: [u32; 2]) -> bool {
    preset == 2 && alternate == 0 && slot == 0 && size == [2048, 8192]
}

type Size = unsafe extern "win64" fn(*mut [u32; 2], u32, u32, u8, *mut u32);
unsafe extern "win64" fn sizing(
    out: *mut [u32; 2],
    preset: u32,
    alt: u32,
    slot: u8,
    aux: *mut u32,
) {
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: the original callee and ABI are verified at installation.
    unsafe {
        let orig = std::mem::transmute::<usize, Size>(base + SIZE);
        size_with(orig, out, preset, alt, slot, aux);
    }
}

// The secondary atlas and its mip count belong to the title. Enlarging
// that atlas can remove nearby grass shadows on AMD.
unsafe fn size_with(orig: Size, out: *mut [u32; 2], preset: u32, alt: u32, slot: u8, aux: *mut u32) {
    // SAFETY: same contract as sizing. The original initializes the size.
    unsafe {
        orig(out, preset, alt, slot, aux);
        if slot == 0 && !out.is_null() && requested(preset, alt, slot, *out) {
            *out = [SIDE, SIDE * 4];
        }
    }
}

fn extend(split: &mut [[f32; 4]; 4], resolution: u32) -> bool {
    let dist = split.map(|v| v[0]);
    if resolution != SIDE
        || !dist.iter().all(|v| v.is_finite() && *v > 0.)
        || *split != dist.map(|d| [d; 4])
        || !dist.windows(2).all(|w| w[0] < w[1])
        || dist[2] * EXTEND >= dist[3]
    {
        return false;
    }
    split[1] = [dist[1] * 1.25; 4];
    split[2] = [dist[2] * EXTEND; 4];
    true
}

fn fit_splits(planes: &mut [[f32; 4]; 4], resolution: u32) {
    let active = extend(planes, resolution);
    EXTENDED.with(|v| v.set(active));
}

fn take_extension() -> bool {
    EXTENDED.with(|v| v.replace(false))
}

// Retail Win64 stack positions include the extra eight-byte return address.
#[unsafe(naked)]
unsafe extern "win64" fn before_fit() -> u32 {
    core::arch::naked_asm!("lea rcx, [rsp + 0x188]", "jmp {}", sym fit);
}
unsafe extern "win64" fn fit(planes: *mut [[f32; 4]; 4]) -> u32 {
    // SAFETY: verified retail no-argument resolution call. The caller holds
    // the four broadcast split distances at +0x180 through +0x1bf.
    let resolution = unsafe {
        std::mem::transmute::<usize, extern "win64" fn() -> u32>(
            BASE.load(Ordering::Acquire) + RESOLUTION,
        )()
    };
    // SAFETY: the same verified frame is live throughout this synchronous call.
    unsafe { fit_splits(&mut *planes, resolution); }
    resolution
}

#[unsafe(naked)]
unsafe extern "win64" fn before_publish(_mode: u32) -> u8 {
    core::arch::naked_asm!("mov rdx, rsi", "lea r8, [rsp + 0xe8]", "jmp {}", sym publish);
}
unsafe extern "win64" fn publish(mode: u32, record: *mut u8, selector: *const i32) -> u8 {
    // SAFETY: the verified predicate consumes ECX and returns AL. The
    // active camera record in RSI contains the squared caster-size limit.
    unsafe {
        let disabled = std::mem::transmute::<usize, extern "win64" fn(u32) -> u8>(
            BASE.load(Ordering::Acquire) + DISABLED,
        )(mode);
        if take_extension()
            && disabled == 0
            && !record.is_null()
            && matches!(*selector, 3 | 4)
        {
            let limit = record.add(0x2eb0).cast::<f32>();
            if (*limit).is_finite() && *limit > 0. {
                *limit /= EXTEND * EXTEND;
            }
        }
        disabled
    }
}

pub(crate) fn supported(vram_mb: u64, ram_gb: u64) -> bool {
    // Windows may report a few MiB less than the marketed 16 GiB.
    vram_mb >= 16000 && ram_gb >= 24
}

pub(crate) fn install(hash: &str, base: usize, size: usize) -> Result<()> {
    if std::env::var("CINDER_SUN_ATLAS").as_deref() != Ok("1") || hash != RETAIL {
        return Ok(());
    }
    let hw = cinder_hle::settings::recommend::hardware();
    if !supported(hw.vram_mb, hw.ram_gb) {
        tracing::warn!("sun atlas: keeping native maps (requires 16 GiB VRAM and 24 GiB RAM)");
        return Ok(());
    }
    ensure!(
        base != 0 && size == IMAGE_SIZE && base.checked_add(size).is_some(),
        "sun atlas: unexpected image size"
    );
    for (site, target) in CALLS {
        // SAFETY: the fixed sites are in the known retail executable's text section.
        let found = unsafe { ((base + site) as *const [u8; 5]).read_unaligned() };
        if found != call(site, target) {
            tracing::warn!(site, "sun atlas: signature mismatch, retaining native maps");
            return Ok(());
        }
    }
    BASE.store(base, Ordering::Release);
    for (site, target) in CALLS {
        let hook = match target {
            SIZE => sizing as *const () as usize,
            RESOLUTION => before_fit as *const () as usize,
            DISABLED => before_publish as *const () as usize,
            _ => continue,
        };
        // SAFETY: all seven sites checked above, before any title thread.
        // A failed write aborts startup, so a partial set can never execute.
        unsafe {
            cinder_loader::call_site(base + site, &call(site, target), hook)?;
        }
    }
    tracing::info!("sun atlas: high preset primary 4096 x 16384, native secondary and adaptive middle splits armed");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_expected_atlases() {
        assert!(supported(16340, 24));
        assert!(!supported(15999, 48));
        assert!(!supported(20420, 16));
        assert!(requested(2, 0, 0, [2048, 8192]));
        assert!(!requested(2, 0, 1, [1024, 4096]));
        assert!(!requested(2, 0, 0, [2048, 4096]));
        for (preset, alt, slot) in [(1, 0, 0), (2, 1, 0), (3, 0, 0), (2, 0, 200), (2, 0, 1)] {
            assert!(!requested(preset, alt, slot, [2048, 8192]));
        }
    }

    #[test]
    fn mixed_atlases_preserve_secondary_mips_and_camera() {
        unsafe extern "win64" fn original(out: *mut [u32; 2], _: u32, _: u32, slot: u8, aux: *mut u32) {
            // SAFETY: the test passes initialized, disjoint outputs.
            unsafe {
                *out = [2048 >> slot, 8192 >> slot];
                *aux = 0xfeed_beef;
            }
        }
        for (slot, expected) in [(0, [4096, 16384]), (1, [1024, 4096])] {
            let (mut size, mut aux) = ([0; 2], 0);
            // SAFETY: both pointers live through the synchronous call.
            unsafe { size_with(original, &mut size, 2, 0, slot, &mut aux) };
            assert_eq!((size, aux), (expected, 0xfeed_beef));
            let mut planes = [5., 20., 50., 100.].map(|d| [d; 4]);
            let before = planes;
            fit_splits(&mut planes, size[0]);
            assert_eq!(take_extension(), slot == 0);
            assert!(!take_extension(), "a second publication must never reuse the previous fit");
            if slot == 1 {
                assert_eq!(planes, before);
            }
        }
    }

    #[test]
    fn native_fit_cancels_an_unpublished_primary_extension() {
        let original = [5., 20., 50., 100.].map(|d| [d; 4]);
        let mut primary = original;
        let mut secondary = original;
        fit_splits(&mut primary, SIDE);
        fit_splits(&mut secondary, 1024);
        assert_eq!(secondary, original);
        assert!(!take_extension());
    }

    #[test]
    fn native_or_unusual_camera_remains_intact() {
        let original = [5., 20., 50., 100.].map(|d| [d; 4]);
        let mut p = original;
        assert!(!extend(&mut p, 2048));
        assert_eq!(p, original);
        assert!(extend(&mut p, SIDE));
        assert_eq!(p, [5., 25., 75., 100.].map(|d| [d; 4]));
        let before = p;
        assert!(!extend(&mut p, SIDE));
        assert_eq!(before, p);
        p[1][2] = f32::NAN;
        assert!(!extend(&mut p, SIDE));
    }

    #[test]
    #[ignore = "needs CINDER_RETAIL_IMAGE"]
    fn retail_calls_and_graphics_descriptors() {
        let file = std::fs::read(std::env::var_os("CINDER_RETAIL_IMAGE").unwrap()).unwrap();
        assert_eq!(blake3::hash(&file).to_hex().as_str(), RETAIL);
        let info = cinder_pe::ImageInfo::parse(&file).unwrap();
        assert_eq!(info.size_of_image as usize, IMAGE_SIZE);
        let at = |rva: usize, len: usize| {
            let o = info.rva_to_file_offset(rva as u32).unwrap() as usize;
            &file[o..o + len]
        };
        for (site, target) in CALLS {
            assert_eq!(at(site, 5), call(site, target));
        }
        use cinder_game::settings::{Kind, SETTINGS, Target};
        for (key, desc, index, record, name_hash, kind) in [
            (
                "ambient_lighting_quality",
                0x6c37010,
                8,
                0x6c36_c3f,
                0x1d63b691,
                14,
            ),
            ("hair_quality", 0x6c37010, 15, 0x6c36_d94, 0xa00c8e0e, 14),
            (
                "particle_lighting_quality",
                0x6c38580,
                33,
                0x6c37_c8b,
                0xc42d85ef,
                14,
            ),
            (
                "scattering_volume_quality",
                0x6c38580,
                42,
                0x6c37_e64,
                0x909d3a13,
                14,
            ),
            ("sharpen_enabled", 0x6c38580, 49, 0x6c37_fc4, 0x9f9065ee, 0),
            ("terrain_quality", 0x6c38580, 52, 0x6c38_048, 0xdcfd7006, 14),
            (
                "terrain_shadow_quality",
                0x6c38580,
                53,
                0x6c38_07f,
                0xe807892f,
                14,
            ),
            (
                "volumetrics_raymarch_quality",
                0x6c38580,
                62,
                0x6c38_242,
                0xa7b422a1,
                14,
            ),
        ] {
            let offset = usize::from(u16::from_le_bytes(
                at(desc + 30 + 4 * index, 2).try_into().unwrap(),
            ));
            let origin = if desc == 0x6c37010 { 0x460 } else { 0x4e0 };
            assert_eq!(at(record, 4), u32::to_le_bytes(name_hash));
            assert_eq!(at(record + 4, 1), [kind]);
            let def = SETTINGS.iter().find(|s| s.key == key).unwrap();
            let Target::Field { at, kind: ty } = def.target else {
                panic!("expected field")
            };
            assert_eq!(at, origin + offset);
            assert_eq!(ty, if kind == 0 { Kind::Bool } else { Kind::I32 });
        }
    }
}
