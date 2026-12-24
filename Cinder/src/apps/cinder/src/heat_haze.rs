//! Atmospheric heat-haze distortion toggle (`CINDER_HEAT_HAZE`, default on).
//!
//! Hooks the title's single predicate checked both when building shader constants
//! and when deciding whether to render HeatHaze (retail build 1.0.2.1 `+0xAA1290`,
//! verified from PengVIn). Returning `0` selects the title's own fallback texture,
//! safe to toggle live mid-scene.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static ENABLED: AtomicBool = AtomicBool::new(true);

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

extern "system" fn active(view: *const u8) -> u8 {
    if !enabled() {
        return 0;
    }
    // SAFETY: detour publishes ORIGINAL before redirecting the entry point.
    let original: extern "system" fn(*const u8) -> u8 =
        unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Acquire)) };
    original(view)
}

/// Installs the HeatHaze predicate detour when the image matches retail 1.0.2.1.
pub fn install(blake3_hex: &str, base: usize) {
    let Some(f) = cinder_game::hooks::hooks(blake3_hex).and_then(|h| h.heat_haze) else {
        return;
    };
    // SAFETY: verified table entry for this image hash; no title threads running yet.
    match unsafe {
        cinder_loader::detour(
            base + f.rva,
            f.entry,
            f.rip_relative,
            active as *const () as usize,
            &ORIGINAL,
        )
    } {
        Ok(()) => {
            cinder_hle::settings::on_heat_haze(set_enabled);
            tracing::info!(
                rva = format_args!("{:#x}", f.rva),
                enabled = enabled(),
                "heat haze: hook installed (CINDER_HEAT_HAZE)"
            );
        }
        Err(e) => {
            tracing::warn!(rva = format_args!("{:#x}", f.rva), "heat haze: hook not placed ({e})");
        }
    }
}

#[cfg(test)]
#[test]
fn disabling_heat_haze_bypasses_the_original_predicate() {
    extern "system" fn visible(_: *const u8) -> u8 {
        1
    }
    let was = enabled();
    let original = ORIGINAL.swap(visible as *const () as usize, Ordering::AcqRel);
    set_enabled(false);
    let disabled = active(std::ptr::null());
    set_enabled(true);
    let restored = active(std::ptr::null());
    set_enabled(was);
    ORIGINAL.store(original, Ordering::Release);
    assert_eq!((disabled, restored), (0, 1));
    assert!(was);
}
