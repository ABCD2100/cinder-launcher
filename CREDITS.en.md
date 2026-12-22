# Cinder Launcher · Sources and credits

[简体中文](CREDITS.md) · **English** · [English README](README.en.md)

The project code continues under [GPL-3.0-or-later](LICENSE). Please retain upstream author credits, copyright notices, file headers, and descriptions of changes. The links below point to development baselines or the revisions reviewed. The [community contribution record](#community-contribution-record) gives more detail.

## Cinder's contributions

Since December 2026, Cinder has maintained a bilingual Windows launcher, F10 settings synchronization, eight graphics presets, and independent launch options on top of an existing compatibility layer. Cinder has also adjusted AMD GPU synchronization, pipeline caching, and tree transitions.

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

## Additional notes

[VODKA](https://github.com/skuza-oss/vodka) and [larp-more-better](https://github.com/larp-more-better/larp-more-better) informed how Cinder separates dependencies and documents sources. Cinder still uses the accompanying replacement shaders. See the [original notes on shader origins](Cinder/src/shaders/replace/README.md#from-a-translation).

The project's open-source license covers only the material that the respective rights holders have authority to license. It grants no rights to use the game, its assets, or trademarks.

[Usage and build instructions](README.en.md) · [Third-party components and licenses](THIRD_PARTY.en.md) · [Changelog](CHANGELOG.en.md)
