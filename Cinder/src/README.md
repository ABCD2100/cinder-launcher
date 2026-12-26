# Cinder Core (`cinder`)

[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue.svg)](LICENSE)

**Cinder v1.0.2** is an open-source Windows x64 runtime and Direct3D 12 compatibility layer (with deep AMD Radeon RDNA 2 / RDNA 3 shader, scheduling, and stability tuning) that executes user-supplied Xbox Series titles natively on Windows.

Supply only title files you have the right to use. See [upstream credits](../../CREDITS.md) and [third-party notices](../../THIRD_PARTY.md). Cinder is independent of the vendors and publishers involved.

For full Chinese user documentation, presets, launcher guide, and complete upstream/community attribution, see the root [README.md](../../README.md).

---

## Workspace Layout

- `apps/cinder` — CLI and runtime entry point (`cinder.exe`)
- `crates/cinder-core` — shared primitives, env switch parser (`CINDER_*`), repo-safety marker (`.cinder-root`), processor topology helpers
- `crates/cinder-pe` / `crates/cinder-loader` — executable loader, hooks, crash diagnostics, thread/vehicle/weapon hooks
- `crates/cinder-hle` — DirectStorage, XGameSave, audio, native HID/WASAPI PS5 DualSense stack, live F10 settings & menu
- `crates/cinder-gpu` — Direct3D 12 backend, pipeline cache & warm manifest, RT/BVH management, FSR/DLSS/XeSS-FG/DittoSR integration, DRED diagnostics
- `crates/cinder-shader` — console shader translator to DXIL (including safe AMD `FAST_FP 0x19` and probe-selected native FP16 / packed half FMA)
- `crates/cinder-formats` / `crates/cinder-pipeline` / `crates/cinder-game` / `crates/cinder-tracy` — asset containers, content-addressed cache, input prompts/settings integration, Tracy profiling hooks

---

## Building from Source

See [the tested Windows build procedure](../../README.md#从源码构建) and the [FidelityFX prerequisites](patches/README.md). Use the build wrapper to select the SDK and compiler flags.

### Runtime Companion Dependencies

A feature can be optional at runtime while the package verifier still requires its companion files.

| Component | Expected Location |
|---|---|
| Replacement shaders | `CINDER_SHADER_REPLACE`, else `shader-replace\` beside `cinder.exe` (or `target\shader-replace`) |
| DirectX 12 Agility SDK | `D3D12\D3D12Core.dll` beside `cinder.exe` |
| AMD FSR | `CINDER_FSR_PATH`, else `fsr\` beside `cinder.exe` |
| Intel XeSS-FG (optional) | `libxell.dll` & `libxess_fg.dll` beside `cinder.exe` |
| DittoSR (optional) | `CINDER_DITTOSR_PATH`, else `dittosr\` beside `cinder.exe` |
| NVIDIA DLSS (optional) | `CINDER_DLSS_PATH`, else `dlss\` beside `cinder.exe` |
| SDL3 (optional, non-DualSense pads) | `CINDER_SDL_PATH`, else `sdl\SDL3.dll` beside `cinder.exe` |

---

## Upstream Attribution & License

Licensed under **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)**. See [LICENSE](LICENSE).

Cinder v1.0.2 is an independent derivative work modified starting in December 2026 from the following GPL-3.0-or-later upstream lineage (the former GitHub upstream repository is no longer available online; available upstream identifiers are preserved here):

- **CNF (`larp`, commit `1c2a608`, `GPL-3.0-or-later`)**
- **VIctory** by Marvisak and contributors (`GPL-3.0-or-later`)
- **LarpCity (`larpcity/larp`)** base `v1.3.1-amd-rc.4` (`fix/fg-amd-rc4`, commit `2554c234e05ef6e748407c03727e47ebd8eebe6f`, `GPL-3.0-or-later`)
- Additional upstream & community ports/references: **LarpCity post-1.3.1 PRs**, **VODKA / vodka-rdna**, **clancy-larp**, **Jaxe**, **larp-more-better**, **dualsense-ps5-parity**, **Darner**, **XCL (`GPL-2.0-only` behavioral reference)**, and **lowbit / ZiZc3 / sov87** (`GPL-3.0` weather fix reference).
