//! Canonical translator settings shared by the GPU cache and warm manifest.
use std::ffi::OsStr;

/// Reserved for the effective decision. An explicit SHADER_OPT bitmap
/// cannot turn on placement without a separate opt-in.
pub const OPT_PLACE_VALUES: u32 = 1 << 25;

pub fn placement_requested(value: Option<&OsStr>) -> bool {
    cinder_core::switch::asked_in("CINDER_PLACE_VALUES", value) == Some(true)
}

pub(super) fn with_placement(bits: u32, amd: bool, requested: bool) -> u32 {
    let base = bits & !OPT_PLACE_VALUES;
    if amd && requested && base & super::bitcode::opt::REUSE != 0 {
        base | OPT_PLACE_VALUES
    } else {
        base
    }
}

#[test]
fn placement_is_a_separate_amd_opt_in_requiring_reuse() {
    let all = super::bitcode::opt::ALL;
    for setting in [None, Some("off"), Some("0"), Some(""), Some("invalid")] {
        assert!(!placement_requested(setting.map(OsStr::new)));
    }
    assert_eq!(with_placement(u32::MAX, true, false) & OPT_PLACE_VALUES, 0);
    assert_eq!(with_placement(all, false, true), all);
    assert_eq!(with_placement(0, true, true), 0);
    assert_eq!(with_placement(all, true, true), all | OPT_PLACE_VALUES);
}

/// Experimental AMD translations are opt-in. The cache and warm manifest
/// consume these effective decisions as well as the registered switches.
pub fn mesh_outputs_once() -> bool {
    static ASKED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    super::host_is_amd() && *ASKED.get_or_init(|| cinder_core::switch::asked("CINDER_MESH_ONCE") == Some(true))
}

pub fn row_groups() -> bool {
    static ASKED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    super::host_is_amd() && *ASKED.get_or_init(|| cinder_core::switch::asked("CINDER_ROW_GROUPS") == Some(true))
}

pub fn coalesce_raw_stores() -> bool {
    static ASKED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ASKED.get_or_init(|| cinder_core::switch::asked("CINDER_COALESCE_RAW_STORES") == Some(true))
}

/// Both forms are on by default. An invalid setting preserves the default,
/// including in the cache and warm manifest.
pub fn default_on_translation(name: &str, value: Option<&OsStr>) -> bool {
    cinder_core::switch::asked_in(name, value).unwrap_or(true)
}

#[cfg(test)]
thread_local! {
    pub(super) static TEST_GATHER_ADDRESS: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

pub fn gather_address() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_GATHER_ADDRESS.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    const NAME: &str = "CINDER_GATHER_ADDRESS";
    *ON.get_or_init(|| default_on_translation(NAME, std::env::var_os(NAME).as_deref()))
}

pub fn chromatic_aberration() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    const NAME: &str = "CINDER_CHROMATIC_ABERRATION";
    *ON.get_or_init(|| default_on_translation(NAME, std::env::var_os(NAME).as_deref()))
}
