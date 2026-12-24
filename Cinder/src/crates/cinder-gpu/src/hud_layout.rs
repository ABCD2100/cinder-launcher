//! Experimental minimap placement and scale, applied before HUD composition.
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};

static PLACEMENT: AtomicU8 = AtomicU8::new(0);
static NATIVE_5K: AtomicBool = AtomicBool::new(false);
static SCALE: AtomicU32 = AtomicU32::new(1.0f32.to_bits());
static LIVE: AtomicBool = AtomicBool::new(false);
static ACTIVE_STAGE: AtomicU64 = AtomicU64::new(0);

pub fn enable_live(stage: (u32, u32)) {
    set_active_virtual_size(stage);
    LIVE.store(true, Ordering::Release);
}

pub fn live() -> bool {
    LIVE.load(Ordering::Acquire)
}

pub fn set_active_virtual_size(stage: (u32, u32)) {
    ACTIVE_STAGE.store(u64::from(stage.0) | u64::from(stage.1) << 32, Ordering::Release);
}

pub fn active_virtual_size() -> Option<(u32, u32)> {
    let value = ACTIVE_STAGE.load(Ordering::Acquire);
    (value != 0).then_some((value as u32, (value >> 32) as u32))
}

pub fn ask_placement(value: Option<f64>) {
    let choice = match value {
        None => 0,
        Some(1.0) => 2,
        Some(_) => 1,
    };
    PLACEMENT.store(choice, Ordering::Relaxed);
}

/// Called only for the supported retail Series X 5120x2160 output, before
/// allocating its UI. Other resolutions retain their existing opt-in behavior.
pub fn enable_native_5k_ui() {
    NATIVE_5K.store(true, Ordering::Release);
}

pub fn ask_scale(value: f64) {
    let value = if value.is_finite() { value.clamp(0.5, 1.5) as f32 } else { 1.0 };
    SCALE.store(value.to_bits(), Ordering::Relaxed);
}

/// The supported native 5K path uses the virtual UI by default. The existing
/// `CINDER_EXPERIMENTAL_VIRTUAL_HUD` override can explicitly enable or disable it.
/// Cache only the override: native output is selected after settings load.
pub fn virtual_hud() -> bool {
    // The runner publishes NATIVE_OUTPUT after installing the optional stage.
    // A wide-screen override must not disable legacy HUD controls on 16:9 or 16:10.
    if cinder_core::NATIVE_OUTPUT.get().is_some() {
        return active_virtual_size().is_some();
    }
    static OVERRIDE: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    let value = OVERRIDE.get_or_init(|| std::env::var("CINDER_EXPERIMENTAL_VIRTUAL_HUD").ok());
    virtual_hud_for(value.as_deref(), NATIVE_5K.load(Ordering::Acquire))
}

#[cfg(test)]
fn virtual_hud_said(value: Option<&str>) -> bool {
    virtual_hud_for(value, false)
}

fn virtual_hud_for(value: Option<&str>, native_5k: bool) -> bool {
    value.map_or(native_5k, |v| v.trim() == "1")
}

pub(crate) fn active() -> bool {
    !virtual_hud()
        && cinder_core::NATIVE_OUTPUT.get().is_some()
        && (selected_edges() || f32::from_bits(SCALE.load(Ordering::Relaxed)) != 1.0)
}

/// Output containing a fitted 16:9 world map. The legacy viewport fits the
/// map even when the radar moves. Otherwise mirror the plane compositor:
/// a wide virtual surface or a stretched plane already fills the output.
pub fn centered_map_output() -> Option<(u32, u32)> {
    let &output = cinder_core::NATIVE_OUTPUT.get()?;
    static STRETCH: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let stretch = *STRETCH.get_or_init(|| std::env::var("CINDER_STRETCH").is_ok_and(|v| v.trim() == "1"));
    map_is_centered(active_virtual_size(), active(), stretch).then_some(output)
}

fn map_is_centered(stage: Option<(u32, u32)>, legacy_viewport: bool, stretch: bool) -> bool {
    legacy_viewport || (!stretch && stage.is_none_or(|(w, h)| u64::from(w) * 9 == u64::from(h) * 16))
}

/// Virtual dimensions used for layout. A larger virtual surface makes the
/// authored UI proportionally smaller when the title maps it to the output.
/// The centered mode uses the 16:9 authored stage, while the edge mode
/// spans the actual output aspect ratio.
pub(crate) fn virtual_size(output: (u32, u32), edges: bool, scale: f32) -> Option<(u32, u32)> {
    let (width, height) = output;
    if width == 0 || height == 0 || !scale.is_finite() || !(0.5..=1.5).contains(&scale) {
        return None;
    }
    let base_height = 2160.0_f64 / f64::from(scale);
    let base_width = if edges {
        base_height * f64::from(width) / f64::from(height)
    } else {
        base_height * 16.0 / 9.0
    };
    if base_width > 16384.0 || base_height > 16384.0 {
        return None;
    }
    Some((base_width.round() as u32, base_height.round() as u32))
}

/// Whether the screen-edge layout was selected for this run.
pub fn selected_edges() -> bool {
    placement_edges(
        PLACEMENT.load(Ordering::Relaxed),
        NATIVE_5K.load(Ordering::Acquire) && virtual_hud(),
    )
}

fn placement_edges(choice: u8, native_5k: bool) -> bool {
    match choice {
        0 => native_5k,
        2 => true,
        _ => false,
    }
}

/// Read the choices fixed for this run before title initialization.
pub fn selected_virtual_size(output: (u32, u32)) -> Option<(u32, u32)> {
    virtual_size(
        output,
        selected_edges(),
        f32::from_bits(SCALE.load(Ordering::Relaxed)),
    )
}

fn viewport_rect(
    output: (u32, u32),
    minimap: bool,
    selected_edges: bool,
    selected_scale: f32,
) -> Option<(f32, f32, f32, f32)> {
    let scale = if minimap { selected_scale } else { 1.0 };
    let edges = minimap && selected_edges;
    // Edge placement moves the radar to the left on wide outputs; keep
    // its authored aspect instead of stretching it across the whole width.
    let (stage_width, stage_height) = virtual_size(output, false, 1.0)?;
    virtual_size(output, edges, scale)?;
    let (width, height) = output;
    if u64::from(width) * 10 == u64::from(height) * 16 {
        let inv_ratio = if edges {
            1.0
        } else {
            (width as f32 * stage_height as f32) / (height as f32 * stage_width as f32)
        };
        let top = if edges {
            2160.0 * (1.0 - inv_ratio * scale)
        } else {
            1080.0 * (1.0 - inv_ratio) + 2160.0 * inv_ratio * (1.0 - scale)
        };
        return Some((0.0, top, 3840.0 * scale, 2160.0 * inv_ratio * scale));
    }
    let ratio = (height as f32 * stage_width as f32) / (width as f32 * stage_height as f32);
    let left = if edges { 0.0 } else { 1920.0 * (1.0 - ratio) };
    Some((left, 2160.0 * (1.0 - scale), 3840.0 * ratio * scale, 2160.0 * scale))
}

pub(crate) fn viewport(
    original: windows::Win32::Graphics::Direct3D12::D3D12_VIEWPORT,
    minimap: bool,
) -> Option<windows::Win32::Graphics::Direct3D12::D3D12_VIEWPORT> {
    if !active() { return None; }
    let &output = cinder_core::NATIVE_OUTPUT.get()?;
    let (left, top, width, height) = viewport_rect(
        output,
        minimap,
        selected_edges(),
        f32::from_bits(SCALE.load(Ordering::Relaxed)),
    )?;
    Some(windows::Win32::Graphics::Direct3D12::D3D12_VIEWPORT {
        TopLeftX: left,
        TopLeftY: top,
        Width: width,
        Height: height,
        ..original
    })
}


#[cfg(test)]
mod tests {
    use super::{viewport_rect, virtual_hud_said, virtual_size};

    #[test]
    fn native_5k_defaults_respect_explicit_opt_out_and_centered_layout() {
        assert!(super::virtual_hud_for(None, true));
        assert!(!super::virtual_hud_for(Some("0"), true));
        assert!(super::virtual_hud_for(Some("1"), false));
        assert!(!super::virtual_hud_for(None, false));
        assert!(super::placement_edges(0, true));
        assert!(!super::placement_edges(1, true));
        assert!(!super::placement_edges(0, false));
        assert!(super::placement_edges(2, false));
        assert_eq!(virtual_size((5120, 2160), true, 1.0), Some((5120, 2160)));
        assert_eq!(virtual_size((5120, 2160), true, 0.75), Some((6827, 2880)));
    }

    /// cmd keeps the space in `set CINDER_EXPERIMENTAL_VIRTUAL_HUD=1 && cinder ...`.
    #[test]
    fn the_virtual_hud_switch_ignores_surrounding_whitespace() {
        for on in ["1", "1 ", " 1", "1\r\n"] {
            assert!(virtual_hud_said(Some(on)), "{on:?} turns it on");
        }
        for off in ["0", "", " ", "10", "on"] {
            assert!(!virtual_hud_said(Some(off)), "{off:?} leaves it off");
        }
        assert!(!virtual_hud_said(None));
    }

    #[test]
    fn virtual_dimensions_preserve_layout_across_aspects_and_scales() {
        assert_eq!(virtual_size((3440, 1440), false, 1.0), Some((3840, 2160)));
        assert_eq!(virtual_size((3440, 1440), true, 1.0), Some((5160, 2160)));
        assert_eq!(virtual_size((3440, 1440), true, 0.75), Some((6880, 2880)));
        assert_eq!(virtual_size((5120, 1440), true, 1.0), Some((7680, 2160)));
        assert_eq!(virtual_size((2560, 1440), true, 1.0), Some((3840, 2160)));
        assert_eq!(virtual_size((0, 1440), true, 1.0), None);
        assert_eq!(virtual_size((3440, 1440), true, f32::NAN), None);
        assert_eq!(virtual_size((16384, 360), true, 0.5), None);
    }

    #[test]
    fn map_fit_follows_the_installed_stage_not_the_pending_radar_choice() {
        use super::map_is_centered;
        assert!(map_is_centered(None, false, false));
        assert!(map_is_centered(Some((3840, 2160)), false, false));
        assert!(!map_is_centered(Some((5120, 2160)), false, false));
        assert!(!map_is_centered(Some((6827, 2880)), false, false));
        assert!(!map_is_centered(None, false, true));
        assert!(map_is_centered(None, true, true));
    }

    #[test]
    fn edge_radar_keeps_its_width_and_does_not_move_the_world_map() {
        assert_eq!(viewport_rect((5120, 2160), true, true, 0.75), Some((0.0, 540.0, 2160.0, 1620.0)));
        assert_eq!(viewport_rect((5120, 2160), false, true, 0.75), Some((480.0, 0.0, 2880.0, 2160.0)));
        for output in [
            (1280, 800), (1440, 900), (1680, 1050), (1920, 1200),
            (2560, 1600), (2880, 1800), (3200, 2000),
        ] {
            let (left, top, w, h) = viewport_rect(output, false, true, 0.75).unwrap();
            assert_eq!((left, w), (0.0, 3840.0));
            assert!((top - 108.0).abs() < 0.02 && (h - 1944.0).abs() < 0.02);
        }
    }

    #[test]
    fn extended_outputs_keep_the_authored_stage_or_fit_the_wide_radar() {
        for output in [(3200, 1800), (2880, 1620), (2304, 1296), (2048, 1152), (1600, 900)] {
            assert_eq!(viewport_rect(output, false, true, 0.75), Some((0.0, 0.0, 3840.0, 2160.0)));
        }
        for (output, width) in [((2560, 1080), 5120), ((3840, 1600), 5184), ((3840, 1080), 7680)] {
            assert_eq!(virtual_size(output, true, 1.0), Some((width, 2160)));
            assert_eq!(virtual_size(output, true, 0.5), Some((width * 2, 4320)));
            let (left, _, w, h) = viewport_rect(output, false, true, 1.0).unwrap();
            assert!((left * 2.0 + w - 3840.0).abs() < 0.01);
            assert_eq!(h, 2160.0);
            assert_eq!(viewport_rect(output, true, true, 1.0), Some((0.0, 0.0, w, h)));
        }
    }

    #[test]
    fn viewport_rect_fits_16_10_full_width_and_keeps_ultrawide() {
        let (pillarbox_left, _, pillarbox_width, _) =
            viewport_rect((2560, 1080), true, false, 1.0).unwrap();
        assert!((pillarbox_left - 480.0).abs() < 0.02);
        assert!((pillarbox_width - 2880.0).abs() < 0.02);
        let (letterbox_left, letterbox_top, letterbox_width, letterbox_height) =
            viewport_rect((2560, 1600), true, false, 1.0).unwrap();
        assert!(letterbox_left.abs() < 0.02);
        assert!((letterbox_top - 108.0).abs() < 0.02);
        assert!((letterbox_width - 3840.0).abs() < 0.02);
        assert!((letterbox_height - 1944.0).abs() < 0.02);

        let (edge_left, edge_top, edge_width, edge_height) =
            viewport_rect((2560, 1600), true, true, 0.75).unwrap();
        assert!(edge_left.abs() < 0.02);
        assert!((edge_top - 540.0).abs() < 0.02);
        assert!((edge_width - 2880.0).abs() < 0.02);
        assert!((edge_height - 1620.0).abs() < 0.02);

        let (centered_left, centered_top, centered_width, centered_height) =
            viewport_rect((2560, 1600), true, false, 0.75).unwrap();
        assert!(centered_left.abs() < 0.02);
        assert!((centered_top - 594.0).abs() < 0.02);
        assert!((centered_width - 2880.0).abs() < 0.02);
        assert!((centered_height - 1458.0).abs() < 0.02);
    }
}
