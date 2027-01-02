# Changelog

[简体中文](CHANGELOG.md) · **English** · [English README](README.en.md)

## v1.0.8 (2027-01-02)

- **RX 7000 / RDNA 3.** On native Windows, 391 eligible `Z_ORDER=3` pixel shaders with discard now export `SV_Depth = SV_Position.z` to reduce the risk of driver timeouts. Set `CINDER_RDNA3_REZ_DEPTH=off` to disable this RDNA 3 change. On native Windows AMD GPUs, `& 0xfff` keeps dynamic `cbufferLoadLegacy` rows within 64 KiB to guard against a suspected 64-bit carry that adds 4 GiB on driver `32.0.32031.5009`.
- **Shader translation.** Correcting input and output signature order lets four older pixel shaders pass DXIL validation. Branch merges preserve per-lane descriptor selection while retaining RDNA 2 and Steam Deck texture size handle reuse and separate buffer safeguards. The translator folds redundant masks after constant logical right shifts. New tests cover NaNs in packed reductions. Fog depth shader `a3d1a26ad0c8c2cd` gains a single-wave memory fence, `barrier(8)`.
- **14 compute shaders.** Twelve lighting shaders drop write-only 512-element shared arrays. Shader `6d7fe7745ab9c6d8` combines scalar vertex reads into `Load3` at eight sites. Shader `07c93bfb77fecebb` uses `WaveActiveAnyTrue` to select 0 or 32, removing shared-memory atomic contention and one initialization barrier. Both heap layouts received 28 updated DXIL files in total.
- **Runtime stability.** On retail `1.0.2.1`, the pending file piece pool grows from 70,000 to 200,000 with `CINDER_RETAIL_GUARDS=1` and `CINDER_ENGINE_POOLS` enabled or unset. Set `CINDER_MESH_COUNT_BOUND=1` to check indirect mesh counts. Texture barriers clip ranges and reject overflow. Large zero-filled mip allocations handle failure, the first exception log line uses a 160-byte stack buffer, and four occlusion reads now take only eight bytes to avoid crossing a page boundary.
- **Frame generation and audio.** FSR frame generation can exclude narrow posts and rails beside vehicles (`CINDER_FG_CAR_POSTS=1`) and adapt vertical motion to render height at 4K (`CINDER_FG_CAR_BOB=1`). Regaining focus resets the XeSS frame generation feedback counter. XeSS sharpening skips output padding. DLSS and XeSS increase positive even jitter phase counts by one (`CINDER_CLIP_JITTER=0` restores the old count). Automatic audio routing uses DualSense or Wireless Controller speakers only when no other output works.

**Cache: FULL.** The shared translator and 28 replacement DXIL files changed. First launch rebuilds all shader translations and restarts automatically. Keep your caches and settings. In one RX 7900 XT run, warmup took about 17.5 minutes on the first launch and 7.8 seconds after restart, with all 6,586 translation cache lookups hitting. Times vary by hardware and driver.

## v1.0.7 (2027-01-01)

- **Steam Deck OLED.** Cinder now recognizes AMD `1002:1435` as RDNA 2, just like the LCD model (`1002:163F`). This selects the RDNA 2 ray tracing build policy and keeps shader caches separate by GPU generation. Detection is unchanged for non-AMD devices with the same ID and for RDNA 3, including the RX 7900 XT (`0x744C`).
- **RDNA 2 shader compilation.** To address repeated `amdxc64.dll` crashes when writing to `0x2000000c` while compiling `CS_RaytracingResolve`, `size_view_handle` reuses the regular view handle for texture size queries on RDNA 2 only. Buffers keep a separate `nonUniformIndex=true` size handle. The `waterfall` path and four character head resolve exceptions are unchanged. DXIL remains byte-for-byte identical on RDNA 3 and all other non-RDNA 2 GPUs.

**Cache: FULL.** A change to the shared translator (`lower.rs`) triggers a one-time rebuild of all shader translations on first launch. No cache deletion or settings changes are needed.

## v1.0.6 (2027-01-01)

- **Steam Deck startup.** On confirmed UMA devices with less than 10 GiB of dedicated memory, automatic streaming uses one third of the effective WDDM budget, with a 1,280 MiB startup floor. It stays within that budget and never enlarges the original pool. On a Windows Steam Deck with 999 MiB dedicated and a 7,916 MiB shared budget, this fixes the crash at `+0x2219650` caused by rejecting a 420 MiB FXDB allocation. Explicit `--stream-budget` takes priority. Discrete GPUs and devices with at least 10 GiB dedicated keep the previous policy.
- **AMD background compilation.** Alongside its existing low-page checks, `CINDER_COMPILER_GUARD` now skips the failed pipeline only when a background worker faults inside `amdxc64.dll` while writing to `0x2000000c` (`access == 1`). It checks VEH registration, clears active work, wakes waiters and allows up to eight replacements. A 120-second watchdog detects stalls. Logs include `amdxc64+RVA`, the PSO key and 16-digit hexadecimal shader hashes. Automatic `warm-bad.txt` entries are scoped to the device, driver and translation fingerprint.

**Cache: NONE.** The update does not force a new translation of roughly 90,000 shaders. The warmup manifest may refresh.

## v1.0.5 (2027-01-01)

### Launcher, in-game menus and handhelds

- Closing the launcher saves your resized window. Temporary adjustments for smaller screens leave that preference intact. The detailed F9 panel now measures 541×734 at 4K (4.79% of the screen), with all metrics retained and a minimum readable size at lower resolutions.
- Completed Simplified Chinese coverage for F10, including 676 catalog entries, 45 control bindings, live status and classic menus. All 128 shared settings match launcher order. Local GDI checks found glyphs for all 830 non-ASCII characters.
- Added a regression test for Auto at 1280×800 on Steam Deck. Two options default to off. `CINDER_JOB_WORKER_CAP` applies only to CPUs with 1–12 threads. `CINDER_POOL_FLOOR_TRIM_MB` reduces the automatic budget only below 10 GiB of dedicated VRAM.

### Graphics and frame generation

- Restored 11 missing `shifted()` calls in nested `heap_srv_raw` reads across six compute shaders. Rebuilt and verified signatures on 12 DXIL files for both layouts and added regression tests. Raised the minimum sun shadow radius to 3 cm in three overhead cable shaders.
- Native Windows on AMD now omits redundant masks on packed half-float high halves (`CINDER_BARE_HIGH_HALVES`) to fix moving glass trails. Fixed shop shelf flicker (`drawn_beside`). Optional unfocused frame limiting (`CINDER_BACKGROUND_FPS`) defaults to off.
- Frame generation now waits one second before retrying after VRAM exhaustion. Manual FSR-FG, DittoSR and MVFG reset history and retain the original frame when rebuilding a context or switching HUD inputs. The menu explains the stock XeSS-FG 2× limit on non-Intel GPUs.

### Stability and driver safeguards

- Guarded retail 1.0.2.1 against script cleanup loops, null reads in workers, `gone` and `junction`, and follow-up dirt processing in `NEW_ITEMS`. Atomic `wheel_contacts` cleanup prevents double frees. Raised `object_room` capacity to 100,000.
- Added a vectored exception handler for `amdxc64` Reset bit 35. `tablefill` checks that the entire record fits at the end of the view heap. Startup clears inherited `*_DRED` variables and fixes DRED state for the session. Explicit per-session GPU diagnostics remain available.
- The audio output ring defaults to eight blocks (about 43 ms) and logs skipped fills. Asynchronous logs get two seconds to drain on exit and flush synchronously on crashes. Controller rumble is isolated by physical slot and connection ID. Without an explicit proxy, `winmm` loads from System32.

**Upgrade note**  Shader and translator changes trigger a one-time cold warmup on first launch. The cache rebuilds automatically. Keep your existing caches.

## v1.0.4 (2026-12-31)

### Launcher: Resizable Responsive UI & Auto Low-Spec Mode

- Main window supports free resizing, maximize and cross-monitor safe clamping (privacy-safe persistence of size and maximized state), adapting by work area and DPI across 1K / 2K / 4K and handheld resolutions (including Steam Deck 1280×800, 1280×720 and 1920×1200), with automatic narrow-screen horizontal navigation, scrolling and off-screen clamped dialogs.
- Added hardware-based five-tier low-spec routing (true UMA handhelds, 4–6 GB ultra-tight VRAM, 8 GB balanced, low-RAM/low-core overlay and default-hidden zero-interference high-spec mode), with a `low_spec_mode` (auto/on/off) toggle, a dedicated Low-Spec Optimization tab and 4 previewable, undoable quick profiles.
- Refined the per-session GPU Crash Diagnostics toggle (off by default with zero overhead, paired with View/Zip Logs shortcuts), expanded warmup thread settings to `1–32` (including `3` workers for low-RAM systems), and added the opt-in `near_texture_protect` switch (off by default).

### Low-Spec & Handheld Runtime Optimizations (Zero Impact on High-Spec)

- Detects true UMA unified memory via D3D12 `ARCHITECTURE1` and tracks VRAM budget, available physical RAM, system commit and process private commit separately, latching a non-blocking diagnostic snapshot on first device removal.
- Under sustained VRAM or memory pressure, automatically trims idle `Card`/`CardRt` heaps, tightens sparse-page reclaim grace to 0.5 s, pauses speculative warmup on low RAM, shortens idle staging arena retention (5 s → 2 s / 0 s), and adds opt-in near-texture downgrade protection (`CINDER_NEAR_TEXTURE_PROTECT`, off by default).
- Enhanced pre-launch native D3D12 tri-state capability diagnostics (explicitly identifying missing Mesh Shader, SM 6.6 or `SV_Barycentrics` support), fixed Steam Deck / UMA `+0x2219650 (0x3fa)` FXDB allocation failures being misreported as 1080p DLAA, and added read-only allocator snapshots plus `pager` category page counts.

### Stability, Sync & Retail Guards (Cache: NONE)

- Fixed missed flushes when reactivating resting pages in the same command list, Fence wraparound stalls during retirement, and unbalanced D3D12 graphics queries when rejecting out-of-bounds `ExecuteIndirect` calls (LMB `#1412/#1413/#1414`).
- Added exact-bytecode-verified retail `1.0.2.1` guards: real-delta shallow-water/pool wave clock at 60+ FPS, wheel ground-unload null-pointer guard, vehicle grime and null `rcx` guards, `D3D12Core` event-ring cursor bit-35 VEH repair, a 15 s report-only motion-task node watchdog, and opt-in first-person in-car audio lateral centering (`CINDER_CAR_LISTENER`, off by default).
- Hardened exit and restart paths with a bounded 2 s frame-boundary drain across all queues (Direct/Compute/Copy) and added a one-shot diagnostic warning for compute dispatch Y-axis overflow.

## v1.0.3 (2026-12-31)

### Launcher

- Win32 and DXGI detect CPU topology, RAM, dedicated graphics, VRAM and primary display resolution, with a privacy-preserving fingerprint for adapting to a new PC, preview and one-click undo.
- Expert mode groups settings into six tabs (General, Controller, Performance, Frame Generation, Compatibility and Graphics Tools) and hides 49 always-on fixes and debug controls while preserving defaults and legacy `options.ini` support.
- The PS5 preset upgrades local shadows to High, with improved previews for all five presets, safer community imports and a clearer bilingual layout.

### In-Game F9 & F10

- F9 adds compact and detailed dark cards with amber accents for native FPS, frame times, 1% and 0.1% lows, slow-frame bars, XeSS-FG interpolation rate and estimated output, GPU and CPU load, VRAM, committed memory, upscaling, latency and pipeline status.
- F10 uses a two-column Cinder layout with bilingual help and a consistent order for 128 shared settings, hides NVIDIA-only defaults on AMD, preserves comments on atomic saves and avoids input conflicts with the pause map.

### Runtime, Shader Stability & Peripherals

- Improved texture lifetimes, indirect shadow passes, heap recycling, copy fence retries and ray tracing safeguards to reduce hangs and driver resets on AMD RDNA 3 / RX 7000.
- Tuned scheduling on multicore and hybrid CPUs, upload preparation and texture synchronization to reduce late queue pressure and improve pipeline warm-up and driver cache reuse.
- Refined XeSS-FG 2× pacing with XeLL, fixed foliage shadow cutouts, skinning flicker and 2D gather addressing, and added an option to disable chromatic aberration.
- Improved DualSense USB and Bluetooth adaptive triggers, R2 vehicle speed control, four-channel haptics, speaker output, reconnection and audio threading.

## v1.0.2 · 2026-12-26

### Waves 1–4B

- **External FSR and frame generation.** The launcher and script check the local loader, upscaler and frame generator together. Safe linking selects FSR 2× SDR and disables HDR, vehicle and edge fixes, auto VRR and low-latency capping. You can restore the official path. New controls cover background throttling, queued texture uploads, frame pacing and lighting diagnostics.
- **Input.** Controllers support normal, pause and grace disconnect policies, automatic switching and the native DualSense PS + mute shortcut for F10. Keyboard and mouse handling separates driving, aiming and dragging. A dedicated nitro key works in the driver's seat. Binding saves detect concurrent edits.
- **Photos and saves.** Photo mode writes a full-resolution PNG and can add a linear scRGB `.jxr` in HDR. F10 → Saves checks for conflicts, busy containers and interrupted writes without merging or overwriting data. Sharing violations have a limited retry window.
- **AMD shaders.** [14 embedded programs](Cinder/src/shaders/amd/README.md) cover four hair simulations and ten rendering replacements. Existing fallbacks apply when Windows AMD, wave size or heap requirements fail. A fix bounds numeric reads of cube array descriptors. Experimental `place_values` applies only to eligible AMD compute shaders and defaults to off.

### Defaults and upgrades

The [eight recommended defaults](README.en.md#defaults-in-v102) select `pad_disconnect=grace` and enable `background_quiet`, `ps_mute_menu`, `pad_auto_switch`, `photo_hdr_copy`, `fg_cap_low_latency`, `smh_opt` and `rdna_opt`. Existing explicit choices take precedence. Use `-Recovery` for a single recovery session. This Git repository contains no proprietary runtime binaries or external proxy.

A new executable changes the warm-up manifest (`WARM_MANIFEST`). AMD packs affect matching pipelines (`PARTIAL`). Shared translator changes in this release or changing the effective `place_values` setting can trigger full retranslation (`FULL`). Keep existing caches.

### Item 20 · 16 runtime fixes

These fixes alone leave shader translation keys unchanged (`NONE`). Offline tests cannot establish image quality, driver stability or frame rate gains on hardware.

1. Keep a null view after a failed first texture copy until a retry succeeds. Preserve valid copy order in batches.
2. Make compute work wait for graphics uploads as well as setup and game fences.
3. Allow up to five seconds at shutdown for suspend, cancellation, inline completions and follow-up saves from callbacks.
4. After a ten-second GPU wait, record the oldest pending batch per queue once per wait, including in release builds.
5. When DRED stops at a barrier, look back up to 12 commands and retain relevant markers.
6. Distinguish device resets from hangs. A reset alone cannot establish a TDR timeout.
7. Bound the SRV for a single 64-byte paint hit record while preserving valid second records.
8. Pass all three DispatchMesh dimensions and check each axis and the total group count.
9. Pair successful readback maps with Unmap on early returns and stack unwinding.
10. Bound SDL vibration stop retries and let new motor requests supersede them.
11. Reclaim empty 256 MiB committed geometry blocks after 300 frames and recording and fence checks. Keep one spare.
12. Skip only optional mip trimming under lock contention. Required work still waits.
13. Handle omitted sizes, empty runs, scattered ranges and overlapping descriptor copies. Distinguish element counts and strides at reused addresses.
14. Batch only independent texture transitions. Split batches at resource reuse, split barriers and ordered waits.
15. Track the oldest live recording and deferred releases by serial to prevent premature geometry range reuse.
16. Count discarded original and generated frames separately and avoid double-counting missed deadlines.

## [1.0.1](https://github.com/ABCD2100/cinder-launcher/releases/tag/v1.0.1) · 2026-12-25

### Launcher and graphics

- Replaced the previous two profiles with Default, Series S, Series X, PS5 and PS5 Pro. Default follows the runtime mode. Named profiles apply selected overrides to their console base while preserving output resolution, upscaling, frame generation, frame cap and controller settings. Pro inherits High global illumination and RT sun shadows while limiting BVH and local RT shadows. PSSR is unavailable.
- F10 graphics pages show known defaults alongside controls. Search and the modified filter cover expert settings. Preview levels 0–10 or use the advisor, which considers VRAM budget and display settings. Undo changes before saving.
- Added adaptive GPU pool sizing, separate switches to disable RT reflections, lighting and shadows, and a sun shadow boost. All five default to off and require a game restart. Leave sun shadow boost off on tight budgets.
- Improved per-monitor DPI, window selection, F7 camera overrides and upscaler switching. Added pedestrian, traffic, parked vehicle and heat haze controls.

### Controllers, saves and stability

- Fixed DualSense USB four-channel endpoint matching by associating audio with the physical controller. Reduced duplicate SDL and Sony HID input. Speaker audio uses channels 1/2 and HD haptics use 3/4. Optional Bluetooth audio supports haptics alone or with speaker audio and defaults to off.
- Added optional progressive keyboard pedals, pause requests on last-controller disconnect and display wake during controller use. Added one-time recovery after an abnormal exit and verified backups of local saves.
- Prioritized draw waits over background pipeline warmup and retained two warmup histories. Improved material synchronization, XMA decoding and logging. Fixed a race on reuse after async cancellation. Added optional AMD sparse mapping retention and build-specific guards.
- Corrected Wave64 split row masks and added optional cable antialiasing and RDNA 3 road sampling. Expect shader and pipeline cache rebuilds on upgrade. The Windows ZIP includes compiled replacement shaders.

### Runtime options and diagnostics

- Added a large-page probe, console base selection, configurable weather and GI fixes, occlusion options and the `doctor`, `gpu-report` and `saves` commands.
- Added optional XeSS-SR, custom FSR paths, automatic DLSS model selection, a bias mask, frame generation camera modes and experimental neural rendering. See the [dependency guide](DEPENDENCIES.en.md) for optional files.
- Added streaming and pacing controls, mip bias validation, early depth recovery and wave-uniform translation options. Changes to translation keys can invalidate the shader cache.

### Frame pacing, streaming and stability · PR #1

- Frame pacing & swap chain: added adaptive blocking flip pacing (`frame_pacing = adaptive|even|off`), upgraded native swap chain default to 3 buffers (`swapchain_buffers = 3`), and aligned retirement depth and in-flight limits.
- AMD ray tracing stability: strictly scoped RDNA 2 post-build VRAM staging, position-copy ordering, and concurrency cap (4) to `Rdna2` so RX 7900 / 9070 XT (RDNA 3/4) are unaffected; restricted RT hold re-arming to loading screens to fix post-menu blocks and missing sun shadows.
- VRAM & streaming anti-degradation: capped placed alias-pool heaps at ≤512 MiB, added `CINDER_PLACED_UNMAP_EVICT`, kept complete mip chains over partial upgrades, added quiet-interval pressure backoff expiry, D3D12MA retiring-block refill avoidance, unbuffered DirectStorage ZLIB retry, commit-pressure background pipeline throttling, default-on 40,000 draw-record pool, and 65,535-group direct dispatch clamping.
- Zero-cache flicker hotfixes: recording-time hair LUT snapshotting, Fed Frame-Heap CBV write guard, `D16_S8` -> `D24_S8` ×256 constant depth-bias preservation, distant-window indirect barrier, and default-off experimental `MVFG` interface.
- XeSS FG & FSR: unlocked XeSS-FG 3×/4× via an opt-in in-memory patch (experimental 6×) and independent slot pacing; default RX 9000 (RDNA 4) to FSR 4 and older AMD GPUs to FSR 3.1.
- Stability & crashes: added out-of-process crash dumps, clean-room 250 ms idle SDL polling backoff, clean-room >5 s wake-gap watchdog reset, off-thread F9 overlay rasterization, and NVIDIA multi-file DXCache startup probing.

### Filtering, HDR, input and launcher · PR #2

- Added anisotropic filtering override (`default / 4× / 8× / 16×`, `CINDER_ANISOTROPY`) protecting comparison and min/max reduction samplers via `Filter` reduction bits (Darner `1a78403b`, VODKA `#4160`).
- Switched HDR10 output queries to follow the monitor holding the game window on `WM_WINDOWPOSCHANGED` / `WM_DISPLAYCHANGE` (Darner `#952` `0b0e37e0`); added FSR-FG HDR10 metadata (LarpCity `#508`) and fixed premultiplied HDR UI weighting (LarpCity `#240`).
- Added independent DualSense L2/R2 trigger strength (Darner `5bdcf8c5`), Sony VID `0x054C` gating for automatic haptics, and exact `128` stick centering (VODKA `b9378de`).
- Added native 16:10 SDR resolutions (`1920x1200`, `2560x1600`, `2880x1800`) and full-width 16:10 interface fitting (LarpCity `49c7eef5`, `#253`); fixed ultrawide & letterboxed map cursor projection (Darner `a2e04ea4`, `5957ddc2`, `5f99013f`), keyboard reclaiming map cursor (`vodka-rdna #323`), hitch mouse-motion grace (LarpCity `#441`), and reversing wheel FIFO (LarpCity `#501`).
- Added one-time RTSS + DLSS FG runtime warning (VODKA `#4897`), Cinder-safe shader-replace `BUILD.txt`/foreign-marker check, and unreplaced-translation PSO fallback (VODKA `490597c`).
- Upgraded WinForms launcher with `SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32)` (VODKA `b6eba2c`), maximized taskbar clamping (VODKA `#4972`/`#4980`), 12 resolutions with aspect-ratio filter, one-click `Setup-Dependencies.ps1 -Download` prompt for missing external DLLs / Win10 `D3D12Core.dll`, ANSI-stripping searchable log viewer (VODKA `656819d`), and a pure Win32/Registry System Health dialog.
- **Shader cache impact**: `NONE` (`cinder-shader/`, `shader_cache.rs`, and `external-dlls.json` are untouched).

### Shaders and caching · PR #3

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
