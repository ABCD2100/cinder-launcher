# Cinder Launcher · v1.0.0

[简体中文](README.md) · **English**

Cinder Launcher pairs a Chinese and English desktop launcher with a Direct3D 12 compatibility runtime for Windows x64. Use the launcher to select a game folder and configure graphics, input, and launch options. The Rust runtime handles loading, graphics translation, data streaming, and device I/O.

You need your own compatible game files and permission to use them. Cinder includes no game, game assets, keys, or saves.

[Download for Windows x64](https://github.com/ABCD2100/cinder-launcher/releases/download/v1.0.0/Cinder-Launcher-v1.0.0-Windows-x64.zip) · [SHA-256 checksum](https://github.com/ABCD2100/cinder-launcher/releases/download/v1.0.0/Cinder-Launcher-v1.0.0-Windows-x64.zip.sha256) · [Release notes](https://github.com/ABCD2100/cinder-launcher/releases/tag/v1.0.0) · [Changelog](CHANGELOG.en.md)

[First run](#first-run) · [Graphics presets](#graphics-presets) · [Hardware guidance](#hardware-guidance) · [Experimental features](#experimental-features) · [Troubleshooting](#troubleshooting) · [Build from source](#build-from-source) · [Credits and licensing](#credits-and-licensing)

## First run

The launcher uses .NET Framework and the setup script uses Windows PowerShell 5.1. The runtime targets x86-64-v3, so both your CPU and operating system must support that instruction set.

1. Under **Assets** on the [Releases page](https://github.com/ABCD2100/cinder-launcher/releases), download `Cinder-Launcher-v1.0.0-Windows-x64.zip` and its `.sha256` file. GitHub's **Source code** archives omit the executables.
2. In the download folder, run `Get-FileHash .\Cinder-Launcher-v1.0.0-Windows-x64.zip -Algorithm SHA256`. Compare the hash with the first value in the checksum file. If they differ, stop and download the files again.
3. Extract the entire folder to a writable location. Keep `CinderLauncher.exe` and the `Cinder/` folder side by side.
4. **Prepare the eight external DLLs** using the instructions below. The integrity check requires them even when frame generation is off.
5. Open `CinderLauncher.exe`. On **Launch & Run**, select a compatible game folder or drag it onto the launcher. Once the launcher finds the executable, start with automatic settings and frame generation off. Select **Save Settings**, then **Launch Game**.

### Prepare the dependencies

Close the launcher and game. Review the [third-party terms](THIRD_PARTY.en.md) and the [required files and folder layout](DEPENDENCIES.en.md#versions-and-folder-layout). The ZIP includes seven runtime DLLs. You supply the remaining eight from the DirectX 12 Agility SDK, Visual C++ runtime, and NVIDIA DLSS.

Open Windows PowerShell in the folder containing `CinderLauncher.exe`. Run the check first. If files are missing, choose **one** of the two setup methods.

```powershell
# Check the files already present without writing files or going online
.\Setup-Dependencies.ps1

# Download missing files from the official sources
.\Setup-Dependencies.ps1 -Download

# Alternatively, import files from a local folder
.\Setup-Dependencies.ps1 -Source 'D:\Cinder Dependencies'
```

For offline setup, replace the example path with the folder containing `D3D12/`, `dlss/`, and the three Visual C++ DLLs. The script checks each file against the [pinned SHA-256 values](external-dlls.json). If you see **Dependency digest mismatch**, check the file versions before retrying.

### First launch and upgrades

The first run compiles shaders and pipelines, which can cause stutter. Check frame times locally when possible. Remote display latency can make smooth frames appear uneven.

For an upgrade, extract the new version into a separate folder. Close the old version, back up `Cinder/data/`, custom controls, and launch settings, then migrate only the data you need. Keep the new executables in place.

## Controls and settings

| Launcher page | What you can do |
|---|---|
| Launch & Run | Choose a language, game folder, and preset. Set console mode, frame cap, display, input, memory, compatibility, controller, and diagnostic options separately. Hover over a setting for guidance. |
| F10 · Picture | Set the output resolution, upscaling, sharpening, and frame generation. Saving or launching writes the graphics configuration. |
| F10 · Advanced | Tune shadows, reflections, volumetric effects, trees, and distant objects. If something looks wrong, restore defaults and retest one setting at a time. |
| F10 · Controls | Remap keyboard and mouse controls and choose button prompts. DualSense haptics, triggers, and speaker output also depend on your connection, device, and audio routing. |

In game, press **F10** for settings, **F9** for actual frame rate and VRAM use, **F7** to toggle first-person view, **F8** to recenter the camera, and **Alt + Enter** to toggle fullscreen. The frame cap sets an upper limit. Use **F9** to check the frame rate you actually get.

## Graphics presets

| Preset | Output | FSR | Internal resolution | When to use it |
|---|---|---|---|---|
| 1080p Performance | 1920×1080 | Balanced | 1120×624 | Start here if VRAM is limited. Dynamic ray-traced shadows are off. |
| 1080p Quality | 1920×1080 | Native | 1920×1072 | Preserve fine detail and dynamic shadows. |
| 2K Performance | 2560×1440 | Balanced | 1488×832 | Reduce the cost of shadows and reflections. |
| 2K Quality | 2560×1440 | Quality | 1712×960 | Balance sharpness, lighting, and shadows. |
| 4K Performance | 3840×2160 | Balanced | 2224×1248 | Keep dynamic ray-traced shadows at a lower internal resolution. |
| 4K Quality | 3840×2160 | Quality | 2560×1440 | Favor a sharper 4K image with local shadows and BVH set to Medium. |
| PS5 Pro Style · **Experimental** | 3840×2160 | Quality | 2560×1440 | Increase reflection, water, and volumetric detail at a potentially higher GPU cost. |
| Stock Default | Runtime default | Default | Depends on mode | Clear picture and advanced overrides while keeping independent launch settings. |

Internal resolutions follow the [preset definitions](F10SettingsCatalog.cs) and the runtime's 16-pixel grid. Neither dimension exceeds the output size. These are targets. The game may adjust some advanced settings. PS5 Pro Style approximates a high-quality console look. It includes no PSSR and makes no claim to reproduce the PS5 Pro rendering pipeline or its settings.

**Selecting any preset turns off frame generation on the Picture page.** Re-enable it after selecting a preset if you want it. The frame cap, FSR Proxy Swap Chain, and other launch options are saved separately and survive preset changes. Check them separately if resetting graphics does not resolve an issue.

## Hardware guidance

Development and personal testing used **Windows 11 Pro 26H2 (build 26300)**, a Ryzen 5 5600, a Radeon RX 7900 XT with 20 GB of VRAM, and 48 GB of system RAM. This single system does not establish minimum or recommended requirements. Compatibility testing across all presets is incomplete.

| Hardware or platform | Where to start |
|---|---|
| Radeon RX 6000 | Use a single queue and leave Fast-FP and FP16 on Auto. On 8 GB cards, try 1080p Performance and keep the texture cache small. |
| Radeon RX 7000 | Start with automatic detection. Let the FP16 rounding probe run even on other cards in this family. Testing beyond the RX 7900 XT is limited. |
| Radeon RX 9000 | Leave FSR Frame Gen Version on Auto. Try locking it to 3.1 only if enabling FSR frame generation causes a black screen, driver reset, or initialization failure. |
| NVIDIA and Intel | The runtime includes DLSS and XeSS-FG support. Use default queues and features supported by your GPU. Avoid forcing AMD options. Testing on both integrated and discrete GPUs is limited. |
| Linux, Wine, Proton, and other CPU or memory configurations | Some runtime features support these environments. The Windows launcher and full package have yet to be validated on them. |

The RX 6000 and RX 9000 guidance comes from the implementation and launcher tooltips. Testing across those product lines is incomplete.

- **Texture memory.** With about 8 GB of VRAM, leave **Kept Mips Budget** at its default or 0 MB. If needed, try packed copies and monitor COPY queue overhead. On 12 GB or 20 GB cards, try 1024 MB or 2048 MB respectively only if VRAM is available.
- **System memory.** Enable low-memory protection if Windows is approaching its commit limit. This can cause more frequent reloads.
- **Startup.** **Warm Compute Pipelines** uses time and memory at startup. Start with it off if you have less than 16 GB of VRAM or less than 24 GB of system RAM. Leave preload threads and enhanced COPY barriers on Auto.

## Experimental features

| Setting | Default | When to try it and how to recover |
|---|---|---|
| PS5 Pro Style | Unselected | Monitor GPU frame time and VRAM. If you see noise or uneven frame times, switch to 4K Quality or Stock Default. |
| Extended Tree Handoff, Tree LOD Scale, Tree Request Margin | Off, 1, Auto | Extending tree draw distance requires handoff enabled and a scale above 1. A higher scale or earlier requests increase streaming load. Restore all three defaults if trees disappear. |
| GPU_UPLOAD Staging | Off | Use only to compare copy paths. It consumes VRAM. Turn it off if you see stutter or driver resets. |
| AMD Fast-FP | Auto | Full mode changes floating-point operation ordering and may trigger shader translation again. Return to Auto or Off if you see bright specks or shadow artifacts. |
| Native FP16 | Auto | Let the probe choose the path. Forced or fast modes can reduce precision. Compare with Auto if artifacts appear. |
| Mesh-Pixel Pre-link (`CINDER_MESH_LINK`) | On | Compacts dead outputs and remaps pixel inputs for oversized (`> 32 KiB`) mesh-pixel pipelines (`mesh_link` in `options.ini`). Tracked in the warm pipeline manifest key. |
| Heap Index Non-Uniform (`CINDER_HEAP_NONUNIFORM`) | Auto | Keeps `nonUniform` descriptor heap marks by default only on AMD RDNA 2 for specific decal and lighting shaders (`heap_nonuniform` in `options.ini`). PR #3 triggers a **`FULL` shader cache cold rebuild** (and Windows `dxc.exe` compilation of modified `.compute.hlsl` shaders). |
| Reflections and ray tracing | GI reflection fix on, ray tracing varies by preset | Higher reflection, local shadow, and BVH settings increase GPU load. A GPU hang occurred with both local shadows and BVH on High. The cause is unknown. Try Medium for both first. |
| FSR Proxy Swap Chain | Off | Try only with FSR 2× frame generation and 8-bit SDR. Turn it off for HDR, windowed mode, or display problems. |
| Culling, engine pools and fixes, hair shadows, small-light occlusion, native jobs, fence polling, and light priority | All off | Change one option at a time for diagnosis. Revert it if rendering breaks, the game freezes, or CPU usage spikes. |
| DRED, GPU progress, and streaming traces | All off | Enable only while reproducing an issue. Turn tracing off afterward to limit disk writes. |

## Troubleshooting

Complex scenes can cause frame-time spikes, abrupt changes in trees or distant objects, and delayed texture loading. Frame generation cannot resolve a low base frame rate, a CPU bottleneck, or input latency. Driver updates, shader translation changes, and replacement shader updates can trigger recompilation.

Restore defaults, disable frame generation and diagnostics, and retest one change at a time. When [opening an issue](https://github.com/ABCD2100/cinder-launcher/issues), include the version, operating system, CPU, GPU, driver, memory, preset, whether the caches were cold or warm, and the shortest steps that reproduce the problem.

Logs are in `Cinder/logs/`. Use **View Log** or **Zip Logs** to collect them. Before uploading, remove personal details, local paths, saves, machine identifiers, and any content you lack permission to share.

## Build from source

You only need these tools for development. Running the packaged launcher does not require Python.

- Windows x64, Visual Studio 2022 C++ Build Tools, and Windows SDK 10.0.26100.0 with `rc.exe` and `dxc.exe`
- Stable Rust with the MSVC toolchain, Python 3.12 or later, and the .NET Framework 4.x compiler
- Locally available dependencies matching `Cargo.lock` and the [original FidelityFX 2.4.0 files](Cinder/src/patches/README.md). The offline build does not download the SDK.

**Use a separate working copy.** Deployment replaces the executables in that copy and refreshes the checksums. A verified build also needs the matching runtime DLLs, verification inputs, and complete replacement shader sources.

1. Create empty `Cinder/qa/` and `Cinder/isolated/cache/pipelines/` directories. Copy `Cinder/options.example.ini` to `Cinder/options.ini`.
2. Prepare all 15 runtime DLLs. In a source checkout, supply the seven [bundled DLLs and their licenses](THIRD_PARTY.en.md) as well as the [eight external DLLs](DEPENDENCIES.en.md).
3. Run the following commands from the repository root with `python` pointing to the interpreter above.

```powershell
python -B -X utf8 Cinder/tools/build.py build --release --locked --offline -p cinder --bin cinder
python -B -X utf8 Cinder/tools/build.py test --workspace --locked --offline --no-fail-fast
python -B -X utf8 Cinder/tools/promote.py --build-launcher
python -B -X utf8 Cinder/tools/verify_package.py verify
powershell -NoProfile -ExecutionPolicy Bypass -File Cinder/tests/MainlinePreflight.ps1
```

`promote.py` compiles the C# launcher, deploys the Rust runtime and replacement shaders, and updates `BUILD.txt`, `slot.py`, `package/hashes.json`, the source manifest, and `SHA256SUMS.txt`. Published hashes describe the release build and may differ after a rebuild. Some development tests require historical inputs omitted from the distribution.

### Verify the package offline

Extract the **release ZIP** to a new writable folder, supply the external DLLs, and run `python -B packaging/verify_split.py` before saving personal settings. Use a fresh extraction because the manifest covers the exact release files, including the documentation. A source checkout lacks the release binaries. Keep your regular installation separate.

The tool checks the files against `packaging/files.json`, excludes the eight external DLLs from the ZIP, extracts it into a temporary folder, restores the dependencies, and runs the original verifier. It writes a local ZIP and checksum without uploading anything. It rejects missing manifests, user data, and output files that already exist.

## Main branch changes

Shader and pipeline cache changes can require a full rebuild on the first launch. Native 5120×2160 UI requires Series X mode and the supported retail build.

XeSS-FG defaults to 2×. Higher multipliers require explicit permission for an in-memory patch. Independent pacing is a separate opt-in. Both are experimental and disabled by default.

### Graphics, input and launcher

- **Anisotropic filtering override** (`CINDER_ANISOTROPY` / `anisotropy`): `default / 4× / 8× / 16×` in F10 and the launcher, preserving comparison and min/max reduction samplers via `Filter` reduction bits (Darner `1a78403b` + VODKA `#4160`).
- **Monitor-following HDR + FSR-FG HDR10 + premultiplied UI** (`CINDER_HDR_MIN_NITS` / `CINDER_HDR_MAX_FULL_NITS`): queries the display containing the swap-chain window on `WM_WINDOWPOSCHANGED` / `WM_DISPLAYCHANGE`, adds FSR-FG HDR10 metadata (LarpCity `#508`), and fixes premultiplied HDR UI weighting (`#240`).
- **DualSense & KBM fixes**: independent L2 / R2 trigger strength (`dualsense_trigger_l2` / `dualsense_trigger_r2`), Sony VID `0x054C` gating for automatic haptics, exact `128` stick center (VODKA `b9378de`), native 16:10 SDR resolutions & full-width UI fit (LarpCity `49c7eef5` / `#253`), ultrawide & letterboxed map cursor projection (Darner `a2e04ea4` / `5957ddc2` / `5f99013f`), keyboard reclaiming map cursor (`vodka-rdna #323`), hitch mouse-motion grace (LarpCity `#441`), and reversing scroll-wheel FIFO (LarpCity `#501`).
- **Launcher hardening & health checks**: `SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32)` (VODKA `b6eba2c`), maximized taskbar clamping (VODKA `#4972`/`#4980`), 12 resolutions with aspect-ratio filter, one-click `Setup-Dependencies.ps1 -Download` prompt for missing external DLLs / Win10 `D3D12Core.dll`, shader-replace version warning & unreplaced PSO fallback (VODKA `490597c`), RTSS + DLSS FG warning (VODKA `#4897`), ANSI-stripping searchable log viewer (VODKA `656819d`), and a pure Win32/Registry System Health dialog.

## Credits and licensing

Cinder has been developed independently since December 2026 on top of an existing open-source compatibility layer. The project code continues under [GPL-3.0-or-later](LICENSE). This release integrates the bilingual launcher, F10 settings, and independent launch options. It builds on community work on barrier synchronization, VRAM reclamation, pipeline caching, and streaming; PR 1 (P0 zero-cache-rebuild) adds adaptive blocking flip pacing with a 3-buffer swap chain, RDNA 2/3/4 RT policy scoping, VRAM/streaming anti-degradation, zero-cache flicker hotfixes, XeSS-FG 3×/4× via an opt-in in-memory patch (experimental 6×) and FSR 3.1/4 auto-selection, out-of-process crash dumps, and off-thread F9 overlay rasterization.

Thanks to the upstream authors and community contributors. See [Credits](CREDITS.en.md) and [Third-party components and licenses](THIRD_PARTY.en.md) for attribution and component terms. Cinder is independent of the game, console, and hardware vendors and has no official endorsement from them. Use only content you have permission to use.
