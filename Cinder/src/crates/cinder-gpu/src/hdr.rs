//! HDR10 presentation (`CINDER_HDR=1`): queries the host display holding the
//! game window via `IDXGIOutput6::GetDesc1` for `XDisplayTryEnableHdrMode` and
//! configures the swap chain color space (`DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020`).
//!
//! The settings' `hdr`, `hdr_paper_white` and `hdr_peak_nits` rows (F10 and
//! `settings.ini`) ask for the same things as the variables. A variable
//! wins over its row, and that is decided in one place for all three:
//! `cinder_hle::settings` gives the `ask_*` functions here the variable's
//! value where one is set, else the row's. What was asked is then taken
//! first for all three ([`hdr_wanted`], [`nits_wanted`]); the variable is
//! read here only with nothing asked (a value the settings do not take,
//! the old `DARNER_*` names).
//!
//! Ported from Darner (`host/hdr.rs`, PR #952 `0b0e37e0`, GPL-3.0-or-later).

use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8, AtomicU32, AtomicU64, Ordering};

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
    DXGI_FORMAT, DXGI_FORMAT_R10G10B10A2_UNORM,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_OUTPUT_DESC1, IDXGIFactory1, IDXGIOutput6, IDXGISwapChain3,
};
use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
use windows::core::Interface;

static HDR_ACTIVE: AtomicBool = AtomicBool::new(false);
/// The game window, set when the swap chain is configured (`HWND` as an integer); 0 until then.
static WINDOW: AtomicIsize = AtomicIsize::new(0);
/// Cached output luminance from the last query (invalidated on window move or display change).
static LAST: Mutex<Option<(isize, u64, Option<[f32; 3]>)>> = Mutex::new(None);
static REVISION: AtomicU64 = AtomicU64::new(0);

/// What the settings ask of HDR10 output: 0 nothing, 1 off, 2 on.
static HDR_ASKED: AtomicU8 = AtomicU8::new(0);
/// The paper white the settings ask for, as an `f32`'s bits; 0 nothing.
static PAPER_WHITE_ASKED: AtomicU32 = AtomicU32::new(0);
/// The peak luminance the settings ask for, as an `f32`'s bits; 0 nothing
/// (the display's own).
static MAX_NITS_ASKED: AtomicU32 = AtomicU32::new(0);

/// The settings' `hdr` row: on, off, or `None` for the layer's default
/// (the variable, else off).
pub fn ask_hdr(on: Option<bool>) {
    HDR_ASKED.store(
        match on {
            None => 0,
            Some(false) => 1,
            Some(true) => 2,
        },
        Ordering::Relaxed,
    );
    REVISION.fetch_add(1, Ordering::Relaxed);
}

/// The settings' `hdr_paper_white` row, in nits; `None` for the default
/// (the variable, else 150). Live: the composer reads it at every present.
pub fn ask_paper_white(nits: Option<f32>) {
    PAPER_WHITE_ASKED.store(asked_bits(nits, PAPER_WHITE_RANGE), Ordering::Relaxed);
}

/// The settings' `hdr_peak_nits` row: the peak luminance the title is told
/// the display has, which its own tone mapping aims at; `None` for the
/// display's own (the variable, else what DXGI reports).
pub fn ask_max_nits(nits: Option<f32>) {
    MAX_NITS_ASKED.store(asked_bits(nits, MAX_NITS_RANGE), Ordering::Relaxed);
    REVISION.fetch_add(1, Ordering::Relaxed);
}

/// Records the swap chain window handle so HDR queries follow the monitor it sits on.
pub(crate) fn set_window(hwnd: HWND) {
    let raw = hwnd.0 as isize;
    if WINDOW.swap(raw, Ordering::Relaxed) != raw {
        REVISION.fetch_add(1, Ordering::Relaxed);
    }
}

/// Invalidates the cached monitor HDR description after `WM_WINDOWPOSCHANGED` or `WM_DISPLAYCHANGE`.
pub(crate) fn display_changed() {
    REVISION.fetch_add(1, Ordering::Relaxed);
}

/// A desktop rectangle (`left, top, right, bottom`), as `RECT` and
/// `DXGI_OUTPUT_DESC::DesktopCoordinates` give it.
pub(crate) type Rc = [i32; 4];

fn overlap(a: Rc, b: Rc) -> i64 {
    let w = i64::from(a[2].min(b[2])) - i64::from(a[0].max(b[0]));
    let h = i64::from(a[3].min(b[3])) - i64::from(a[1].max(b[1]));
    if w > 0 && h > 0 { w * h } else { 0 }
}

/// Which output holds the window: the one the window overlaps most (the
/// D3D12HDR sample's rule), the first on a tie; a window on none of them
/// takes the output whose centre is nearest. `None` when there are no outputs.
pub(crate) fn pick_output(window: Rc, outputs: &[Rc]) -> Option<usize> {
    let best = outputs
        .iter()
        .enumerate()
        .map(|(i, &o)| (i, overlap(window, o)))
        .fold(None::<(usize, i64)>, |best, (i, a)| match best {
            Some((_, ba)) if ba >= a => best,
            _ => Some((i, a)),
        })?;
    if best.1 > 0 {
        return Some(best.0);
    }
    let centre = |r: Rc| ((i64::from(r[0]) + i64::from(r[2])) / 2, (i64::from(r[1]) + i64::from(r[3])) / 2);
    let (wx, wy) = centre(window);
    outputs
        .iter()
        .enumerate()
        .min_by_key(|&(_, &o)| {
            let (x, y) = centre(o);
            (x - wx).pow(2) + (y - wy).pow(2)
        })
        .map(|(i, _)| i)
}

const DEFAULT_MAX_NITS: f32 = 1000.0;
const DEFAULT_MIN_NITS: f32 = 0.001;

/// The window's luminance values `[min, max, max_full]` after fallback defaults
/// and user overrides.
pub(crate) fn resolve(desc: (f32, f32, f32), min_o: Option<f32>, max_o: Option<f32>, full_o: Option<f32>) -> [f32; 3] {
    let usable = |v: f32| v.is_finite() && v > 100.0;
    let mut max = if usable(desc.1) { desc.1 } else { DEFAULT_MAX_NITS };
    let mut full = if usable(desc.2) { desc.2 } else { max };
    let mut min = if desc.0.is_finite() && desc.0 > 0.0 { desc.0 } else { DEFAULT_MIN_NITS };
    if let Some(m) = max_o {
        max = m;
        full = full.min(m);
    }
    if let Some(f) = full_o {
        full = f;
    }
    if let Some(m) = min_o {
        min = m;
    }
    [min, max, full.min(max)]
}

fn override_nits(names: &[&str], lo: f32, hi: f32) -> Option<f32> {
    names
        .iter()
        .find_map(|name| std::env::var(name).ok())
        .and_then(|v| v.trim().parse::<f32>().ok())
        .filter(|n| n.is_finite())
        .map(|n| n.clamp(lo, hi))
}

fn window_rect() -> Rc {
    let hwnd = HWND(WINDOW.load(Ordering::Relaxed) as *mut core::ffi::c_void);
    let mut r = RECT::default();
    // SAFETY: plain query; a stale or null handle falls back to primary origin.
    if !hwnd.0.is_null() && unsafe { GetWindowRect(hwnd, &mut r) }.is_ok() {
        [r.left, r.top, r.right, r.bottom]
    } else {
        [0, 0, 1, 1]
    }
}

const PAPER_WHITE_RANGE: (f32, f32) = (80.0, 500.0);
const MAX_NITS_RANGE: (f32, f32) = (200.0, 10_000.0);

fn asked_bits(nits: Option<f32>, range: (f32, f32)) -> u32 {
    match nits {
        Some(v) if v.is_finite() => v.clamp(range.0, range.1).to_bits(),
        _ => 0,
    }
}

fn asked_nits(bits: u32) -> Option<f32> {
    (bits != 0).then(|| f32::from_bits(bits))
}

fn nits_wanted(asked: Option<f32>, env: Option<f32>) -> Option<f32> {
    asked.or(env)
}

fn env_max_nits(value: Option<&str>) -> Option<f32> {
    value
        .and_then(|s| s.trim().parse::<f32>().ok())
        .filter(|v| v.is_finite())
        .map(|n| n.clamp(MAX_NITS_RANGE.0, MAX_NITS_RANGE.1))
}

fn hdr_wanted(asked: u8, env_on: bool) -> bool {
    match asked {
        1 => false,
        2 => true,
        _ => env_on,
    }
}

/// Whether HDR10 output was opted in, by `CINDER_HDR=1` or the settings' `hdr` row.
pub fn hdr_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    let env_on = *ON.get_or_init(|| {
        std::env::var("CINDER_HDR").is_ok_and(|v| asked_on(&v))
            || std::env::var("LARP_HDR").is_ok_and(|v| asked_on(&v))
            || std::env::var("DARNER_HDR").is_ok_and(|v| asked_on(&v))
    });
    hdr_wanted(HDR_ASKED.load(Ordering::Relaxed), env_on)
}

fn asked_on(value: &str) -> bool {
    value.trim() == "1"
}

#[cfg(test)]
mod tests {
    use super::{
        HDR_ASKED, MAX_NITS_RANGE, PAPER_WHITE_RANGE, ask_hdr, asked_bits, asked_nits, asked_on,
        env_max_nits, env_paper_white, hdr_wanted, nits_wanted, pick_output, resolve,
    };
    use std::sync::atomic::Ordering;

    #[test]
    fn the_settings_row_has_the_last_word_on_hdr_and_nothing_asked_leaves_the_variable() {
        assert!(!hdr_wanted(0, false), "off by default");
        assert!(hdr_wanted(0, true));
        assert!(!hdr_wanted(1, true));
        assert!(hdr_wanted(2, false));
    }

    #[test]
    fn on_off_paper_white_and_peak_are_decided_the_same_way() {
        assert_eq!(nits_wanted(Some(203.0), Some(150.0)), Some(203.0));
        assert_eq!(nits_wanted(None, Some(150.0)), Some(150.0));
        assert_eq!(nits_wanted(None, None), None);
        for (asked, env) in [(Some(true), false), (Some(false), true), (None, true), (None, false)] {
            let code = match asked {
                None => 0,
                Some(false) => 1,
                Some(true) => 2,
            };
            let nits = nits_wanted(asked.map(|on| if on { 1.0 } else { 0.0 }), Some(if env { 1.0 } else { 0.0 }));
            assert_eq!(hdr_wanted(code, env), nits == Some(1.0), "asked {asked:?}, variable {env}");
        }
    }

    #[test]
    fn the_peak_variable_is_a_number_within_its_range_or_nothing() {
        assert_eq!(env_max_nits(None), None);
        assert_eq!(env_max_nits(Some("bright")), None);
        assert_eq!(env_max_nits(Some("NaN")), None);
        assert_eq!(env_max_nits(Some(" 1450 ")), Some(1450.0));
        assert_eq!(env_max_nits(Some("50")), Some(200.0));
        assert_eq!(env_max_nits(Some("99999")), Some(10_000.0));
    }

    #[test]
    fn the_hdr_row_is_kept_as_asked_for_the_one_read_at_the_titles_question() {
        ask_hdr(Some(true));
        assert_eq!(HDR_ASKED.load(Ordering::Relaxed), 2);
        ask_hdr(Some(false));
        assert_eq!(HDR_ASKED.load(Ordering::Relaxed), 1);
        ask_hdr(None);
        assert_eq!(HDR_ASKED.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn a_value_asked_for_is_kept_within_its_range_and_none_is_none() {
        assert_eq!(asked_nits(asked_bits(None, PAPER_WHITE_RANGE)), None);
        assert_eq!(asked_nits(asked_bits(Some(f32::NAN), PAPER_WHITE_RANGE)), None);
        assert_eq!(asked_nits(asked_bits(Some(203.0), PAPER_WHITE_RANGE)), Some(203.0));
        assert_eq!(asked_nits(asked_bits(Some(20.0), PAPER_WHITE_RANGE)), Some(80.0));
        assert_eq!(asked_nits(asked_bits(Some(900.0), PAPER_WHITE_RANGE)), Some(500.0));
        assert_eq!(asked_nits(asked_bits(Some(1500.0), MAX_NITS_RANGE)), Some(1500.0));
        assert_eq!(asked_nits(asked_bits(Some(50.0), MAX_NITS_RANGE)), Some(200.0));
        assert_eq!(asked_nits(asked_bits(Some(1e9), MAX_NITS_RANGE)), Some(10_000.0));
    }

    #[test]
    fn the_paper_white_is_150_unless_the_variable_says_a_number() {
        assert_eq!(env_paper_white(None), 150.0);
        assert_eq!(env_paper_white(Some("abc")), 150.0);
        assert_eq!(env_paper_white(Some("NaN")), 150.0);
        assert_eq!(env_paper_white(Some(" 203 ")), 203.0);
        assert_eq!(env_paper_white(Some("50")), 80.0);
        assert_eq!(env_paper_white(Some("2000")), 500.0);
    }

    #[test]
    fn hdr_is_asked_for_by_1_with_spaces_around_it() {
        for v in ["1", "1 ", " 1", "\t1\r\n"] {
            assert!(asked_on(v), "{v:?} asks for HDR");
        }
        for v in ["", "0", " 0 ", "10", "on"] {
            assert!(!asked_on(v), "{v:?} does not");
        }
    }

    #[test]
    fn picks_most_overlapping_or_nearest_output() {
        let outputs = [[0, 0, 1920, 1080], [1920, 0, 4480, 1440]];
        assert_eq!(pick_output([2000, 100, 3800, 1200], &outputs), Some(1));
        assert_eq!(pick_output([100, 100, 1800, 1000], &outputs), Some(0));
        assert_eq!(pick_output([5000, 100, 5200, 300], &outputs), Some(1));
        assert_eq!(pick_output([0, 0, 10, 10], &[]), None);
    }

    #[test]
    fn resolve_applies_fallbacks_and_overrides() {
        assert_eq!(resolve((0.0, 0.0, 0.0), None, None, None), [0.001, 1000.0, 1000.0]);
        assert_eq!(resolve((0.05, 800.0, 600.0), None, Some(1200.0), None), [0.05, 1200.0, 600.0]);
        assert_eq!(resolve((0.05, 800.0, 600.0), Some(0.005), Some(500.0), Some(700.0)), [0.005, 500.0, 500.0]);
    }
}

/// Whether the swap chain is currently presenting in HDR10 (PQ / BT.2020).
pub fn hdr_active() -> bool {
    HDR_ACTIVE.load(Ordering::Relaxed)
}

fn env_paper_white(value: Option<&str>) -> f32 {
    value
        .and_then(|s| s.trim().parse::<f32>().ok())
        .filter(|v| v.is_finite())
        .unwrap_or(150.0)
        .clamp(PAPER_WHITE_RANGE.0, PAPER_WHITE_RANGE.1)
}

/// SDR UI paper white brightness in nits on an HDR10 output: the settings'
/// `hdr_paper_white` row, else `CINDER_HDR_PAPER_WHITE` (80..=500), else 150.
pub fn paper_white() -> f32 {
    static NITS: OnceLock<f32> = OnceLock::new();
    let env = || {
        *NITS.get_or_init(|| {
            let value = std::env::var("CINDER_HDR_PAPER_WHITE")
                .or_else(|_| std::env::var("LARP_HDR_PAPER_WHITE"))
                .or_else(|_| std::env::var("DARNER_HDR_PAPER_WHITE"))
                .ok();
            env_paper_white(value.as_deref())
        })
    };
    asked_nits(PAPER_WHITE_ASKED.load(Ordering::Relaxed)).unwrap_or_else(env)
}

fn output_desc() -> Option<DXGI_OUTPUT_DESC1> {
    let window = window_rect();
    // SAFETY: DXGI enumeration; every interface is owned and released here.
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        let mut descs = Vec::new();
        let mut i = 0;
        while let Ok(adapter) = factory.EnumAdapters1(i) {
            let mut o = 0;
            while let Ok(output) = adapter.EnumOutputs(o) {
                if let Some(d) = output.cast::<IDXGIOutput6>().ok().and_then(|o6| o6.GetDesc1().ok()) {
                    descs.push(d);
                }
                o += 1;
            }
            i += 1;
        }
        let rects: Vec<Rc> = descs
            .iter()
            .map(|d| {
                let r = d.DesktopCoordinates;
                [r.left, r.top, r.right, r.bottom]
            })
            .collect();
        pick_output(window, &rects).map(|idx| descs[idx])
    }
}

/// Host display HDR luminance `[min, max, max_full_frame]` in nits for the
/// display holding the game window when HDR is enabled and Windows reports HDR mode.
pub fn display_info() -> Option<[f32; 3]> {
    if !hdr_enabled() {
        return None;
    }
    let hwnd = WINDOW.load(Ordering::Relaxed);
    let rev = REVISION.load(Ordering::Relaxed);
    {
        let cache = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((cached_hwnd, cached_rev, info)) = *cache
            && cached_hwnd == hwnd
            && cached_rev == rev
        {
            return info;
        }
    }
    let info = query_display_info();
    let mut cache = LAST.lock().unwrap_or_else(|e| e.into_inner());
    *cache = Some((hwnd, rev, info));
    info
}

fn query_display_info() -> Option<[f32; 3]> {
    let Some(d) = output_desc() else {
        tracing::warn!("HDR: could not query DXGI output for game window; falling back to SDR");
        return None;
    };
    tracing::info!(
        asked_by = if HDR_ASKED.load(Ordering::Relaxed) == 2 {
            "the settings (the hdr row, or CINDER_HDR through it)"
        } else {
            "the variable"
        },
        color_space = d.ColorSpace.0,
        min_nits = d.MinLuminance,
        max_nits = d.MaxLuminance,
        max_full_nits = d.MaxFullFrameLuminance,
        "HDR display output queried via DXGI for game window"
    );
    if d.ColorSpace != DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020 {
        tracing::warn!(
            color_space = d.ColorSpace.0,
            "HDR: Windows display holding game window is not in HDR mode; falling back to SDR"
        );
        return None;
    }
    let env_max = std::env::var("CINDER_HDR_MAX_NITS")
        .or_else(|_| std::env::var("LARP_HDR_MAX_NITS"))
        .or_else(|_| std::env::var("DARNER_HDR_MAX_NITS"))
        .ok();
    let override_max = nits_wanted(
        asked_nits(MAX_NITS_ASKED.load(Ordering::Relaxed)),
        env_max_nits(env_max.as_deref()),
    );
    let override_min = override_nits(&["CINDER_HDR_MIN_NITS", "LARP_HDR_MIN_NITS", "DARNER_HDR_MIN_NITS"], 0.0001, 10.0);
    let override_full = override_nits(
        &["CINDER_HDR_MAX_FULL_NITS", "LARP_HDR_MAX_FULL_NITS", "DARNER_HDR_MAX_FULL_NITS"],
        100.0,
        10_000.0,
    );
    Some(resolve(
        (d.MinLuminance, d.MaxLuminance, d.MaxFullFrameLuminance),
        override_min,
        override_max,
        override_full,
    ))
}

/// Configures the swap chain color space for HDR10 when `CINDER_HDR=1` is active
/// and the back buffer is 10-bit (`DXGI_FORMAT_R10G10B10A2_UNORM`).
pub(crate) fn apply_swap_chain(swap_chain: &IDXGISwapChain3, format: DXGI_FORMAT) {
    let want_hdr = display_info().is_some() && format == DXGI_FORMAT_R10G10B10A2_UNORM;
    let cs = if want_hdr {
        DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020
    } else {
        DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709
    };
    let ok = unsafe { swap_chain.SetColorSpace1(cs) }.is_ok();
    HDR_ACTIVE.store(want_hdr && ok, Ordering::Relaxed);
    if want_hdr {
        if ok {
            tracing::info!("swap chain: HDR10 (DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020) active");
        } else {
            tracing::warn!("swap chain: SetColorSpace1(HDR10) failed; presenting SDR");
        }
    }
}
