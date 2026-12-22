# Changelog

[简体中文](CHANGELOG.md) · **English** · [English README](README.en.md)

## Unreleased (PR #3 · P2 Wave 4 shaders & cache)

> **Shader Cache Impact: `FULL`** (triggers a one-time cold shader/PSO cache rebuild; Windows hosts must compile the 16 modified `.compute.hlsl` replacement shaders to `.dxil` with `dxc.exe`).

- Added `CINDER_MESH_LINK` (compat fallback `LARP_MESH_LINK`, default on; wired into `options.example.ini` and `launch.ps1`): pre-links oversized Mesh-Pixel shader pairs (`> 32 KiB` mesh exports) by compacting dead mesh outputs and remapping pixel inputs; tracked in the warm pipeline manifest key (`vodka-rdna #482/#499/#501`).
- Added `CINDER_HEAP_NONUNIFORM` (default `default`; wired into `options.example.ini` and `launch.ps1`): keeps per-lane `nonUniform` heap index marks by default on AMD RDNA 2 for decal `3e28ebd6128bd351` and lighting `3e7c51f5a390d0f0`, folds redundant wave-uniform marks (`LarpCity #575`), and hashes `host_is_rdna2()` into the shader cache key.
- Updated `CINDER_LOOP_EXIT` (`LarpCity #436`): adds a mutable private-global stuck flag so nested folded loops stop cleanly once an inner loop hits its iteration limit.
- Fixed smoke block flicker from Wave32 split-LDS multiple returning counter atomics (`LarpCity #132`, adapted to Cinder's `VSH1` path).
- Added `>4096 px` 5K lighting tiles (`VODKA #3916`: 16 `.compute.hlsl` replacement shaders + `wide_tiles.rs`) and native `5120×2160` UI/map reticle layout (`LMB #284`).
- Added regression tests `shadow_ray_tile_sync.rs` (`LarpCity #313`) and `shadow_tile_count.rs` (`LarpCity #308`), and audited all 91 replacement shaders (`1,821` `Committed*` reads, `0` unguarded). Confirmed `VODKA #2060/#3699/#3969`, `LarpCity #313/#308`, `CINDER_UNIFORM_FIRST_LANE`, `CINDER_LOOP_TAILS`, and `CINDER_CUBE_ARRAYS` are already in `main`. `VODKA #3894` does not apply because Cinder reads `table_constants` via raw buffer `t252` rather than promoted static root CBVs and already applies `USER_ZERO` to graphics user data.

## [1.0.0](https://github.com/ABCD2100/cinder-launcher/releases/tag/v1.0.0) · 2026-12-21

First stable release for Windows x64.

- Added a Chinese and English launcher with F10 picture settings, advanced graphics, control mapping, DualSense options, and diagnostics.
- Added Performance and Quality presets for 1080p, 2K, and 4K, plus **PS5 Pro Style (Experimental)** and **Stock Default**. Switching presets preserves the frame cap and other launch settings. Removed duplicate frame cap labels.
- Updated AMD GPU barrier synchronization, memory reclamation, pipeline caching, streaming, and tree transitions based on upstream work. Added [setup guidance for Radeon RX 6000, 7000, and 9000 cards](README.en.md#hardware-guidance).
- Aligned version numbers across the executables and build manifests. Separated default settings from personal data.
- Documented [upstream contributions](CREDITS.en.md) and [third-party licenses](THIRD_PARTY.en.md) separately. Added checks, official downloads, and offline import for [eight external DLLs](DEPENDENCIES.en.md) while retaining full package verification.
