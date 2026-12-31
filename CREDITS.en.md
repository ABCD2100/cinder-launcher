# Cinder Launcher · Sources and credits

[简体中文](CREDITS.md) · **English** · [English README](README.en.md)

The project code continues under [GPL-3.0-or-later](LICENSE). Please retain upstream author credits, copyright notices, file headers, and descriptions of changes. The links below point to development baselines or the revisions reviewed. The [community contribution record](#community-contribution-record) gives more detail.

## Cinder's contributions

Since December 2026, Cinder has maintained a bilingual Windows launcher, F10 settings synchronization, five graphics presets, and independent launch options on top of an existing compatibility layer. Cinder has also adjusted AMD GPU synchronization, pipeline caching, and tree transitions.

Upstream contributors provided the foundations for loading, graphics translation, input, and streaming. See [BUILD.txt](Cinder/BUILD.txt) for the build baseline and executable hashes.

## Runtime origins and revisions reviewed

| Source | Contribution and review status |
|---|---|
| CNF larp `1c2a608` → Marvisak and the VIctory contributors → LarpCity `v1.3.1-amd-rc.4` at `2554c234e05ef6e748407c03727e47ebd8eebe6f` | The loader, graphics translation, streaming, and input implementations originate here. The original project records GPL-3.0-or-later. Later LarpCity work covered memory protection, barriers, ray tracing, pipelines, and GPU_UPLOAD. |
| [VODKA](https://github.com/skuza-oss/vodka/commit/da4549a766325faecbd58d7c0b830b1614d2b44b) and [vodka-rdna](https://github.com/VGLALALA/vodka-rdna/commit/bcc6cc1b38b45ac727ff074632a1eade11641b05) | GPLv3. Earlier ports and references covered AMD Fast-FP, deferred reclamation, asynchronous saves, and DualSense feedback. Cinder also reviewed the [barrier fix](https://github.com/skuza-oss/vodka/pull/4719) and preserves both halves of split barriers. |
| [clancy-larp](https://github.com/ka1qux/clancy-larp) | GPLv3. Command recording order, DirectStorage priority, global illumination (GI) reflections, and DRED overhead. |
| [larp-more-better](https://github.com/larp-more-better/larp-more-better/commit/2f3d9c9ab3c6af724f3d23e44dde966cf5559955) | GPLv3. Reference for controller speaker endpoints and multichannel audio downmixing. |
| Jaxe, dualsense-ps5-parity, Darner, and lowbit / ZiZc3 / sov87 | Historical credits cover FP16 and compute warmup, controller audio and haptics, input and HDR, and weather fixes, respectively. The exact revisions and licensing history still need verification. See the [original attribution](Cinder/src/README.md). |
| XCL | GPL-2.0-only. Used as a behavioral reference. Keep the implementation independent and verify the origin of each contribution. |
| [DarlingLucia](https://github.com/Praisser/DarlingLucia/commit/e3c3191b) and PengVIn (Radicle `rad:z2K8fticzSEZb5PF9YDFk2GHY3V3b`, `bd66bedc`) | The reviewed materials included GPLv3 license text. These entries record sources reviewed. Direct ports remain unconfirmed. |
| [PengVIn](https://radicle.network/nodes/iris.radicle.network/rad:z2K8fticzSEZb5PF9YDFk2GHY3V3b) `789ee140fe5e` | Waves 15–20 adapt GPU pool sizing, independent RT controls, native graphics tables, warnings, optimization rules and sun shadow cascades for Cinder on Windows. |

## Community contribution record

This table preserves the authors, versions, license identifiers, and scope of work in the historical records. Consult the file headers and corresponding patches for the exact revisions.

| Project or contributor | Recorded license | Work ported or consulted |
|---|---|---|
| **LarpCity mainline** after `v1.3.1` | `GPL-3.0-or-later` | Memory protection during loading (`#6845`), 64-way partitioned command recording and local draw counts (`#6453`, `#2697`), skipping enhanced COPY barriers on AMD (`#2593`), ray tracing and BVH cache fixes (`#6124`, `#6364`, `#6369`, `#6757`, `#6887`, `#6856`), streaming and optional `GPU_UPLOAD` (`#4448`, `#6555`, `#6756`, `#6267`, `#6738`), a fix for 1× anisotropic filtering, ray query and 32-lane ray-traced shadow fixes (`#112`, `#146`), and simpler branches to avoid AMD compiler hangs. |
| **VODKA** and **vodka-rdna** | `GPL-3.0-or-later` | AMD shader math optimizations with `FAST_FP 0x19`, deferred heap reclamation to avoid page faults on AMD, asynchronous background saves, enhanced DualSense adaptive triggers (`#2443`), 8 ms menu taps with zero DC offset (`#1705`), and blending motor rumble with haptics (`#1909`). |
| **clancy-larp** | `GPL-3.0-or-later` | Scheduling the longest recording stage first on multicore CPUs (`SUBRENDER_ORDER`), defaulting DirectStorage to `normal` priority on CPUs with 12 or fewer threads, fixing the 16-entry LDS cache for full-resolution reflections at High and Ultra GI settings, and approaches to reducing DRED runtime overhead. |
| **Jaxe** | `GPL-3.0-or-later` | Native FP16 and packed half-precision FMA on AMD RX 7000 and later, corrections for round-to-nearest-even (RNE), compute pipeline warmup at startup (`WARM_COMPUTE`), and tuning references for AMD lighting and shadow flicker and compiler hangs. |
| **larp-more-better (LMB)** | `GPL-3.0-or-later` | Reference for the built-in DualSense USB speaker endpoint and downmixing center-channel dialogue from 5.1 and 7.1 surround audio. |
| **dualsense-ps5-parity** | Open-source reference | References for native PS5 controller speaker routing, adaptive R2 resistance for speed limiting, and a 385th-order 1.5 kHz Kaiser-sinc low-pass filter for haptics. |
| **Darner** and **XCL** | `GPL-3.0-or-later` / `GPL-2.0-only` | Upstream references for DualSense HID, button prompts, HDR10 and exposure, direct mouse input, and low-level behavior. |
| **lowbit / ZiZc3 / sov87** | `GPL-3.0` / `GPL-3.0-or-later` | Upstream references for fixes to the time cycle and weather lock state. |

## PR 1 (P0 zero-cache-rebuild) ports and clean-room implementations

| Change | Upstream project and Commit / PR | License |
|---|---|---|
| Adaptive blocking flip pacing and default 3-buffer swap chain (`outputrate.rs`, `host/vblanks.rs`, `frame/framepace.rs`, `frame.rs`, `host.rs`, `slotfree.rs`, `dlssfg.rs`) | VODKA `6d9a5d5` (`#2566`), `v0.9.0-rc.3` `5808e5b`; `outputrate.rs` from `larp-more-better` `b72e757d06` | `GPL-3.0-or-later` |
| AMD RDNA 2/3/4 RT build policy scoping, post-build VRAM staging, and loading-only RT hold (`host.rs`, `rt.rs`) | VODKA `d3f3e83` (`#4910`/`#4979`/`#4983`); `vodka-rdna` `#271` | `GPL-3.0-or-later` |
| Placed alias-pool ≤512 MiB heap splitting (`poolheap.rs`) | `vodka-rdna` `#441` | `GPL-3.0-or-later` |
| Unmap texture eviction (`pager.rs`, `resource.rs`), complete mip-chain protection (`mips.rs`), quiet-interval pressure backoff expiry (`cardmem.rs`), D3D12MA retiring-block refill avoidance (`d3d12ma/*`, `texheap.rs`), commit-pressure throttling (`commit_pressure.rs`, `pipeline/make.rs`), 65,535-group direct dispatch clamp (`draw.rs`) | LarpCity `#705`, `#707`, `#708`, `#210`, `#123`/`#347`/`#710`, `#286` (`441178b1`); `larp-more-better` `e605cbd` | `GPL-3.0-or-later` |
| Unbuffered aligned DirectStorage ZLIB retry (`dstorage.rs`); default-on 40,000 draw-record pool (`engine_pools.rs`) | VODKA `8824de0` (adapted from `recompdev/tequila#8` `ceca52de`); `vodka-rdna` `#349` | `GPL-3.0-or-later` |
| Hair double-LUT recording-time snapshot (`hairtables.rs`, `list.rs`, `host.rs`, `draw.rs`), Fed Frame-Heap CBV write guard (`host.rs`, `shadow.rs`, `draw.rs`), distant-window barrier (`barriers.rs`, `draw.rs`), `D16_S8` ×256 constant depth-bias preservation (`pipeline/host.rs`), experimental `MVFG` interface gate (`mvfg.rs`) | VODKA `#4932`, `85f9322`, `#4360`; LarpCity `#706` (`93c1b0f8`), `#152` | `GPL-3.0-or-later` |
| XeSS FG 3×/4×/6× unlock & independent pacing (`xeunlock.rs`, `xepacing.rs`, `xefg.rs`), AMD FSR 3.1/4 generation auto-selection (`fsr.rs`) | `vodka-rdna` `88afe4a` (`#364`/`#411`), `#328` | `GPL-3.0-or-later` |
| Out-of-process crash dumps (`crash_dump.rs`, `crash.rs`, `main.rs`), off-thread F9 overlay rasterization (`overlay.rs`, `overlay/*`, `d3d12x.rs`, `gameinput.rs`, `kernel.rs`), NVIDIA multi-file DXCache startup probe (`drivercache.rs`) | LarpCity `61d2396e`/`eb137605`/`83dd1af6`, `8276820a` (`#205`, adapted from `sousanamain/larp` `f1febe15`); VODKA `e55a8b2` (`#4708`/`#4984`) | `GPL-3.0-or-later` |
| 250 ms idle SDL polling backoff (`sdl.rs`), >5 s wake-gap watchdog reset (`stall.rs`) | **Clean-room original implementation** (no `GPL-3.0-only` code copied) | `GPL-3.0-or-later` |

Note: Cinder `main` already contained `VODKA #4020` (`mips.rs`), `VODKA #4224` (`indirect.rs`), `LarpCity #255` (`dstorage.rs`), `VODKA #4232` (`pager.rs`), `LarpCity #142` (`draw.rs`/`barriers.rs`), and part of `LarpCity #152` (`dlssfg.rs`), so they were verified rather than double-ported.

### PR 2 (`feat/p1-af-hdr-input-launcher`) attributions

| Source | Commit / PR | License | Ported change |
|---|---|---|---|
| Darner (`v2026.12.20.01`) | `1a78403b` | `GPL-3.0-or-later` | `aniso.rs` anisotropic filtering override and F10 wiring |
| Darner (`v2026.12.20.01`) | `#952` `0b0e37e0` | `GPL-3.0-or-later` | `hdr.rs` monitor-following DXGI output query and luminance overrides |
| Darner (`v2026.12.20.01`) | `5bdcf8c5` | `GPL-3.0-or-later` | Independent DualSense L2 / R2 trigger strength |
| Darner (`v2026.12.20.01`) | `a2e04ea4` / `5957ddc2` / `5f99013f` | `GPL-3.0-or-later` | Ultrawide & letterboxed map cursor projection (`planes.rs` + `mapmouse.rs`) |
| LarpCity | `#508` `64cb17dd` | `GPL-3.0-or-later` | `fsrfg.rs` HDR10 PQ / scRGB metadata and tests |
| LarpCity | `#240` `c54d76bb` | `GPL-3.0-or-later` | `planes.rs` HDR10 premultiplied UI weighting fix |
| LarpCity | `#253` `43cfd44b` | `GPL-3.0-or-later` | `planes.rs` 16:10 full-width UI fit and both-edges bar extension |
| LarpCity | `49c7eef5` | `GPL-3.0-or-later` | Native 16:10 SDR resolutions and `hud_layout.rs` viewport |
| LarpCity | `#441` `304ef018` | `GPL-3.0-or-later` | `mousehook.rs` hitch mouse-motion preservation |
| LarpCity | `#501` `317f59a9` | `GPL-3.0-or-later` | `mouse.rs` bounded wheel FIFO preserving rapid reversals |
| VODKA | `#4160` | `GPL-3.0-or-later` | `aniso.rs` filter reduction-bit guard for comparison/reduction samplers |
| VODKA | `#4897` `e0a1e09` | `GPL-3.0-or-later` | `dlssfg::dlss_wanted()` and one-time `RTSSHooks64.dll` warning |
| VODKA | `b9378de` | `GPL-3.0-or-later` | DualSense / DS4 exact `128` stick centering |
| VODKA | `490597c` | `GPL-3.0-or-later` | `pipeline.rs` / `pipeline/host.rs` unreplaced-translation PSO fallback |
| VODKA | `b6eba2c` | `GPL-3.0-or-later` | Launcher `SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32)` |
| VODKA | `#4972` `c5da06e` / `#4980` `92e401b` | `GPL-3.0-or-later` | Maximized taskbar clamp with 1 px auto-hide margin |
| VODKA | `656819d` | `GPL-3.0-or-later` | Launcher log viewer ANSI stripping, search, and plain-text copy |
| `vodka-rdna` | `#323` `21b122d` | `GPL-3.0-or-later` | `mapmouse.rs` / `gameinput.rs` keyboard reclaiming map cursor |

### PR #3 (P2 Wave 4 shaders & cache) upstream sources

| Project | PR / Commit | License | Ported work |
|---|---|---|---|
| **vodka-rdna** | `#482` / `#499` / `#501` | `GPL-3.0-or-later` | `CINDER_MESH_LINK` oversized Mesh-Pixel pre-linking and warm manifest key tracking |
| **vodka-rdna** / **clancy-larp** / **Jaxe** | `287e799` / `d2050385` / `v2026.12.18.6`–`.7` | `GPL-3.0-or-later` | `CINDER_HEAP_NONUNIFORM` (RDNA 2 decal and lighting `nonUniform` protection plus `host_is_rdna2()` cache key) |
| **LarpCity** | `#575` | `GPL-3.0-or-later` | Wave-uniform and redundant `nonUniform` heap mark folding (`fold_uniform_wave_reads`) |
| **LarpCity** | `#436` | `GPL-3.0-or-later` | `CINDER_LOOP_EXIT` mutable private-global stuck flag for nested folded loops |
| **LarpCity** | `#132` | `GPL-3.0-or-later` | Smoke block flicker fix for Wave32 split-LDS multiple returning counter atomics (adapted to `VSH1`) |
| **VODKA** / **kelvaroq** | `#3916` | `GPL-3.0-or-later` | `>4096 px` 5K lighting tiles (`wide_tiles.rs` and 16 `.compute.hlsl` replacement shaders) |
| **larp-more-better (LMB)** | `#284` | `GPL-3.0-or-later` | Native `5120×2160` 5K UI layout and map reticle canvas coordinate conversion |
| **LarpCity** | `#313` (`5c252054`) / `#308` (`065d6774`) | `GPL-3.0-or-later` | Regression tests `shadow_ray_tile_sync.rs` and `shadow_tile_count.rs` |
| **VODKA** | `#2060` / `#3699` / `#3969` / `v0.7.1 0585b408` | `GPL-3.0-or-later` | Confirmed already in `main` (`COMMITTED_TRIANGLE_HIT` guards and `CINDER_AMD_PLAIN_BRANCHES`); `#3894` does not apply to Cinder's `t252` `table_constants` architecture |

## Additional notes

[VODKA](https://github.com/skuza-oss/vodka) and [larp-more-better](https://github.com/larp-more-better/larp-more-better) informed how Cinder separates dependencies and documents sources. Cinder still uses the accompanying replacement shaders. See the [original notes on shader origins](Cinder/src/shaders/replace/README.md#from-a-translation).

The project's open-source license covers only the material that the respective rights holders have authority to license. It grants no rights to use the game, its assets, or trademarks.

[Usage and build instructions](README.en.md) · [Third-party components and licenses](THIRD_PARTY.en.md) · [Changelog](CHANGELOG.en.md)
