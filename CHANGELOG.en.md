# Changelog

[简体中文](CHANGELOG.md) · **English** · [English README](README.en.md)

## Unreleased (PR 2: P1 AF, HDR, Input & Launcher · Cache Impact: NONE)

- Added anisotropic filtering override (`default / 4× / 8× / 16×`, `CINDER_ANISOTROPY`) protecting comparison and min/max reduction samplers via `Filter` reduction bits (Darner `1a78403b`, VODKA `#4160`).
- Switched HDR10 output queries to follow the monitor holding the game window on `WM_WINDOWPOSCHANGED` / `WM_DISPLAYCHANGE` (Darner `#952` `0b0e37e0`); added FSR-FG HDR10 metadata (LarpCity `#508`) and fixed premultiplied HDR UI weighting (LarpCity `#240`).
- Added independent DualSense L2/R2 trigger strength (Darner `5bdcf8c5`), Sony VID `0x054C` gating for automatic haptics, and exact `128` stick centering (VODKA `b9378de`).
- Added native 16:10 SDR resolutions (`1920x1200`, `2560x1600`, `2880x1800`) and full-width 16:10 interface fitting (LarpCity `49c7eef5`, `#253`); fixed ultrawide & letterboxed map cursor projection (Darner `a2e04ea4`, `5957ddc2`, `5f99013f`), keyboard reclaiming map cursor (`vodka-rdna #323`), hitch mouse-motion grace (LarpCity `#441`), and reversing wheel FIFO (LarpCity `#501`).
- Added one-time RTSS + DLSS FG runtime warning (VODKA `#4897`), Cinder-safe shader-replace `BUILD.txt`/foreign-marker check, and unreplaced-translation PSO fallback (VODKA `490597c`).
- Upgraded WinForms launcher with `SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32)` (VODKA `b6eba2c`), maximized taskbar clamping (VODKA `#4972`/`#4980`), 24 resolutions with aspect-ratio filter, one-click `Setup-Dependencies.ps1 -Download` prompt for missing external DLLs / Win10 `D3D12Core.dll`, ANSI-stripping searchable log viewer (VODKA `656819d`), and a pure Win32/Registry System Health dialog.
- **Shader cache impact**: `NONE` (`cinder-shader/`, `shader_cache.rs`, and `external-dlls.json` are untouched).

## [1.0.0](https://github.com/ABCD2100/cinder-launcher/releases/tag/v1.0.0) · 2026-12-21

First stable release for Windows x64.

- Added a Chinese and English launcher with F10 picture settings, advanced graphics, control mapping, DualSense options, and diagnostics.
- Added Performance and Quality presets for 1080p, 2K, and 4K, plus **PS5 Pro Style (Experimental)** and **Stock Default**. Switching presets preserves the frame cap and other launch settings. Removed duplicate frame cap labels.
- Updated AMD GPU barrier synchronization, memory reclamation, pipeline caching, streaming, and tree transitions based on upstream work. Added [setup guidance for Radeon RX 6000, 7000, and 9000 cards](README.en.md#hardware-guidance).
- Aligned version numbers across the executables and build manifests. Separated default settings from personal data.
- Documented [upstream contributions](CREDITS.en.md) and [third-party licenses](THIRD_PARTY.en.md) separately. Added checks, official downloads, and offline import for [eight external DLLs](DEPENDENCIES.en.md) while retaining full package verification.
