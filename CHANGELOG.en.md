# Changelog

[简体中文](CHANGELOG.md) · **English** · [English README](README.en.md)

## Unreleased (PR 1: P0 Zero-Cache-Rebuild)

- Frame pacing & swap chain: added adaptive blocking flip pacing (`frame_pacing = adaptive|even|off`), upgraded native swap chain default to 3 buffers (`swapchain_buffers = 3`), and aligned retirement depth and in-flight limits.
- AMD ray tracing stability: strictly scoped RDNA 2 post-build VRAM staging, position-copy ordering, and concurrency cap (4) to `Rdna2` so RX 7900 / 9070 XT (RDNA 3/4) are unaffected; restricted RT hold re-arming to loading screens to fix post-menu blocks and missing sun shadows.
- VRAM & streaming anti-degradation: capped placed alias-pool heaps at ≤512 MiB, added `CINDER_PLACED_UNMAP_EVICT`, kept complete mip chains over partial upgrades, added quiet-interval pressure backoff expiry, D3D12MA retiring-block refill avoidance, unbuffered DirectStorage ZLIB retry, commit-pressure background pipeline throttling, default-on 40,000 draw-record pool, and 65,535-group direct dispatch clamping.
- Zero-cache flicker hotfixes: recording-time hair LUT snapshotting, Fed Frame-Heap CBV write guard, `D16_S8` -> `D24_S8` ×256 constant depth-bias preservation, distant-window indirect barrier, and default-off experimental `MVFG` interface.
- XeSS FG & FSR: unlocked XeSS-FG 3×/4× (experimental 6×) and independent slot pacing; default RX 9000 (RDNA 4) to FSR 4 and older AMD GPUs to FSR 3.1.
- Stability & crashes: added out-of-process crash dumps, clean-room 250 ms idle SDL polling backoff, clean-room >5 s wake-gap watchdog reset, off-thread F9 overlay rasterization, and NVIDIA multi-file DXCache startup probing.

## [1.0.0](https://github.com/ABCD2100/cinder-launcher/releases/tag/v1.0.0) · 2026-12-21

First stable release for Windows x64.

- Added a Chinese and English launcher with F10 picture settings, advanced graphics, control mapping, DualSense options, and diagnostics.
- Added Performance and Quality presets for 1080p, 2K, and 4K, plus **PS5 Pro Style (Experimental)** and **Stock Default**. Switching presets preserves the frame cap and other launch settings. Removed duplicate frame cap labels.
- Updated AMD GPU barrier synchronization, memory reclamation, pipeline caching, streaming, and tree transitions based on upstream work. Added [setup guidance for Radeon RX 6000, 7000, and 9000 cards](README.en.md#hardware-guidance).
- Aligned version numbers across the executables and build manifests. Separated default settings from personal data.
- Documented [upstream contributions](CREDITS.en.md) and [third-party licenses](THIRD_PARTY.en.md) separately. Added checks, official downloads, and offline import for [eight external DLLs](DEPENDENCIES.en.md) while retaining full package verification.
