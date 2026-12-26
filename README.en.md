# Cinder Launcher · v1.0.2

[简体中文](README.md) · **English**

Cinder Launcher pairs a Chinese and English desktop launcher with a Direct3D 12 compatibility runtime for Windows x64. Use the launcher to select a game folder and configure graphics, input, and launch options. The Rust runtime handles loading, graphics translation, data streaming, and device I/O.

You need your own compatible game files and permission to use them. Cinder includes no game, game assets, keys, or saves.

[Windows x64 releases and checksums](https://github.com/ABCD2100/cinder-launcher/releases) · [Changelog](CHANGELOG.en.md)

[4K results](#4k-gameplay-results) · [First run](#first-run) · [Graphics presets](#graphics-presets) · [Hardware guidance](#hardware-guidance) · [Experimental features](#experimental-features) · [Troubleshooting](#troubleshooting) · [Build from source](#build-from-source) · [Credits and licensing](#credits-and-licensing)

## Defaults in v1.0.2

The launcher and `launch.ps1` use the [template](Cinder/options.example.ini) for missing keys and preserve explicit settings. The eight recommended defaults enable seven switches and select `grace` for controller disconnects. Frame generation and HDR remain off by default.

| Option and purpose | Template |
|---|---|
| `smh_opt`, `rdna_opt` bundled AMD hair and rendering replacements | on |
| `place_values` shader value placement | off |
| `fg_cap_low_latency` low-latency frame cap and `background_quiet` background throttling | on |
| `auto_vrr` automatic VRR and `external_pacing` external pacing | off |
| `uav_clear`, `heap_not_zeroed` resource experiments and `lighting_diag`, `jitter_diag` diagnostics | off |
| `fsr_disable_custom` disable custom FSR | off |
| `fg_car_fix`, `fg_edge_fix` vehicle and edge corrections | stock |
| `texevents_soft_mb` background texture upload soft limit (MiB) | 256 |
| `pad_disconnect` controller disconnect policy | grace |
| `pad_auto_switch` automatic switching, `ps_mute_menu` DualSense PS + mute menu shortcut, `photo_hdr_copy` HDR photo copy | on |

### Input, photos and saves

- `pad_disconnect=normal` reports disconnection immediately. `pause` requests a pause after the last controller has been absent for 150 ms in the foreground. `grace` supplies neutral input for up to 20 seconds. If the new key is missing, legacy `drop_pause=on/off` maps to `pause/normal`. If both are absent, the launcher uses `grace`.
- After one second of inactivity, input on another pad can switch the primary controller. On a native DualSense, PS + mute opens F10 in the foreground without changing the microphone. The driver-only `nitro` action requires a keyboard key and starts unbound.
- Photo mode saves a full-resolution PNG. HDR presentation can also save a linear scRGB JPEG XR (`.jxr`). **F10 → Saves** checks local containers without writing. If a conflict appears, stop the game and any sync client, back up both copies and compare them before choosing one.

### External FSR and recovery

Use a trusted local directory with nonempty `amd_fidelityfx_loader_dx12.dll`, `amd_fidelityfx_upscaler_dx12.dll` and `amd_fidelityfx_framegeneration_dx12.dll` together. Preflight rejects redirected paths and incomplete sets. The loader affects both upscaling and frame generation. For `rdna3_mlfg.ini`, **Link safely** enables the SDR proxy with FSR 2× and disables HDR, both FG fixes, auto VRR and FG cap low latency. Avoid XeFG, DittoSR and double caps. **Restore official FSR** blocks custom discovery and resets the four runtime switches to their template values.

From the installation root, run `powershell.exe -NoProfile -File .\Cinder\bin\launch.ps1 -Recovery` for one session. This blocks custom FSR, turns off the AMD packs, value placement, mods and experimental overrides, and selects normal disconnection. It preserves the saved preset and data paths. This Git repository contains no proprietary vendor binaries or external proxy. Obtain authorized components separately under their [respective licenses](THIRD_PARTY.en.md).

### Shader cache impact

| Level | What to expect |
|---|---|
| `NONE` | The 16 runtime fixes in [Item 20](CHANGELOG.en.md) leave shader translation keys intact. |
| `WARM_MANIFEST` | A new runtime executable changes the pipeline warm-up identity. |
| `PARTIAL` | The two AMD packs affect matching pipelines and their warm-up state. Selection checks the device, wave size and heap layout. |
| `FULL` | Shared translator changes since v1.0.1 can trigger a cold rebuild even with `place_values=off`. Changing its effective AMD compute setting also changes the global translation key. |

Keep existing caches. Allow warm-up to finish before comparing frame times. The 4K results below predate v1.0.2.

## First run

The launcher uses .NET Framework and the setup script uses Windows PowerShell 5.1. The runtime targets x86-64-v3, so both your CPU and operating system must support that instruction set.

1. When listed under **Assets** on the [Releases page](https://github.com/ABCD2100/cinder-launcher/releases), download `Cinder-Launcher-v1.0.2-Windows-x64.zip` and its `.sha256` file. GitHub's **Source code** archives omit the executables.
2. In the download folder, run `Get-FileHash .\Cinder-Launcher-v1.0.2-Windows-x64.zip -Algorithm SHA256`. Compare the hash with the first value in the checksum file. If they differ, stop and download the files again.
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

## Upgrading to 1.0.2

- Exit the game, back up saves and settings, then extract to a new folder. Prepare the eight external DLLs using the [dependency guide](DEPENDENCIES.en.md). Add `-XeSS` for optional XeSS-SR. Neural rendering requires a separate plugin and model. Allow shader and pipeline warmup to finish before comparing frame rates.
- Check the default levels in F10 Advanced, preview the advisor’s changes and undo them before saving if needed. Adaptive GPU pools, the three switches to disable RT reflections, lighting or shadows, and the sun shadow boost all start off. They persist across preset changes and require a restart. Pool sizing changes reservations. Disabling an RT component still leaves scene building and denoising work.
- Connect DualSense over USB, keep its four-channel Windows playback device enabled and start with automatic haptics and speaker settings. Bluetooth audio defaults to off, with optional haptics or haptics plus speaker. The last Pro log recorded non-silent USB output to both channel pairs. Loudness and tactile quality still need a physical check.
- The native 5120×2160 interface requires Series X mode and a supported retail build. XeSS-FG defaults to 2×. Higher multipliers need an explicit experimental memory patch. Independent pacing defaults to off. See the [changelog](CHANGELOG.en.md) for details.

## Controls and settings

| Launcher page | What you can do |
|---|---|
| Launch & Run | Choose a language, game folder, and preset. Set console mode, frame cap, display, input, memory, compatibility, controller, and diagnostic options separately. Hover over a setting for guidance. |
| F10 · Picture | Set the output resolution, upscaling, sharpening, and frame generation. Saving or launching writes the graphics configuration. |
| F10 · Advanced | Tune shadows, reflections, volumetric effects, trees, and distant objects. If something looks wrong, restore defaults and retest one setting at a time. |
| F10 · Controls | Remap keyboard and mouse controls and choose button prompts. DualSense haptics, triggers, and speaker output also depend on your connection, device, and audio routing. |

In game, press **F10** for settings, **F9** for actual frame rate and VRAM use, **F7** to toggle first-person view, **F8** to recenter the camera, and **Alt + Enter** to toggle fullscreen. The frame cap sets an upper limit. Use **F9** to check the frame rate you actually get.

## Graphics presets

| Preset | Graphics settings |
|---|---|
| Default | Follow Series S or X mode and clear the quality overrides managed by presets. |
| Series S | Use native Medium textures, Low reflections and Low BVH. Limit texture upgrades to two per frame and use 256×128 water reflections. |
| Series X | Use native High textures, 512×256 water reflections and two SSRO samples. Set reflections, local shadows and hair simulation to Medium and cap vehicle textures at High. |
| PS5 | Set reflections and terrain to High, water reflections to 1024×512 and SSRO samples to four. Inherit Medium GI. Keep the Series X preset limits on local shadows, hair simulation and vehicle textures. |
| PS5 Pro | Apply the PS5 adjustments over the Pro base with native High GI and High RT sun shadows. Limit BVH and local RT shadows to Medium. Shadow protection lowers local RT shadows to Low. |

The four named presets use fixed adjustments informed by PengVIn’s console tables and the local optimizer. Hardware advice suggests a starting point. Dynamic memory budgets affect the separate quality advisor. Choose a complete preset on the home or Picture page. Changing just the base in Tools keeps existing overrides and can result in a Custom label.

Switching or undoing a preset preserves all seven settings under Upscaling, including resolution, upscaler, mode, sharpening, frame generation, frame generator and language. Changing these settings keeps the selected preset active.

Auto follows the primary display’s current pixel dimensions. For unsupported sizes, the launcher prioritizes aspect ratio and picks the largest supported size that fits, falling back to the console default if none fits. Save a fixed resolution to keep it across launches, or select Auto to follow the display again.

All five preserve the frame cap, desired FPS, HDR, FOV, traffic, controllers, console mode, GPU pools, the three RT switches and sun shadow boost. Presets reset post-processing overrides such as film grain and motion blur. FSR Proxy and Neural Rendering stay independent. Undo is available until you save or launch. Restart the game to switch the console base. The PS5 Pro base does not include PSSR.

Each page has an **Expert** toggle. Launch & Run opens with General and Pad. Enable Expert and open Tools to adjust the console base, check optional files or try Neural Rendering. Advanced shows 18 common options. Search and Modified cover all settings.

## 4K gameplay results

On an RX 7900 XT, the default profile delivered a median of **34.4 FPS** across sampled windows. The two PS5 Pro runs reached **30.3** and **26.4 FPS**. Heavier scenes dipped below 30 FPS. Start with Default and try PS5 Pro for higher reflection, terrain and ray-traced sun shadow settings.

| Profile | Windows | Median FPS (range) | Median frame time | Peak VRAM | Least budget headroom | Median GPU busy |
|---|---:|---:|---:|---:|---:|---:|
| Default · Series X base | 14 | 34.4 (27.9–39.2) | 29.2 ms | 12,192 MB | 7,460 MB | 96% |
| PS5 Pro · Run 1 | 21 | 30.3 (25.7–36.8) | 33.0 ms | 12,206 MB | 7,446 MB | 99% |
| PS5 Pro · Run 2 | 33 | 26.4 (21.1–34.8) | 37.9 ms | 14,475 MB | 1,667 MB | 93% |

- **Setup** — Windows 11, Ryzen 5 5600, 48 GB RAM, RX 7900 XT 20 GB, driver `32.0.32031.5009`. All runs used Series X mode, 3840×2160 output, 2560×1440 internal rendering, FSR 3.1.6 Quality, frame generation off and a 60 FPS cap.
- **Method** — Three sessions on development builds leading up to 1.0.1. Each window covers about five seconds. Only windows with `in_world=true` and at least 3,000 draws per frame qualify. Ranges show the lowest and highest window averages. They cannot describe instantaneous minima or 1% lows.
- **Workload** — Median draws per frame rose from 4,332 to 6,593 between Pro runs. The Windows VRAM budget fell from 19,652 MB to 16,012–16,158 MB. Three windows in the second Pro run contained frames over 100 ms, peaking at 154.5 ms. All three sessions exited normally with no logged GPU hangs or VRAM budget overruns.
- **Image settings** — Pro inherits High global illumination and raises water reflections to 1024×512 with four screen-space samples. Routes and scenes differed. Without matched frames these logs cannot quantify visual gains or isolate the FPS cost of a preset.

## Hardware guidance

Development and personal testing used **Windows 11 Pro 26H2 (build 26300)**, a Ryzen 5 5600, a Radeon RX 7900 XT with 20 GB of VRAM, and 48 GB of system RAM. This single system does not establish minimum or recommended requirements. Compatibility testing across all presets is incomplete.

| Hardware or platform | Where to start |
|---|---|
| Radeon RX 6000 | Use a single queue and leave Fast-FP and FP16 on Auto. On 8 GB cards, try Default with a manually selected 1080p output and keep the texture cache small. |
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
| PS5 Pro | Unselected | Monitor GPU frame time and VRAM. If you see noise or uneven frame times, switch to Default. |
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

Normal sessions leave `CINDER_LIGHT_TRACE` off by default. For FSR diagnostics on RDNA 3, `-LightTest` enables numeric sampling. Set `CINDER_LIGHT_TRACE=1` or `0` in `Cinder/user.env` to override it. Sampling adds GPU copies and log writes. `Cinder/logs/sessions/` records brightness before and after upscaling and before presentation, plus pre-exposure and history resets. Compare adjacent frames within each stage. A missing sample does not indicate a black frame.

`sun_atlas` defaults to `off`. Enabling it enlarges only the primary sun shadow atlas. Keeping the secondary atlas at its original size helps avoid missing nearby grass shadows on AMD GPUs.

For internal comparisons, save the PS5 Pro preset, exit the game and run `powershell.exe -NoProfile -File .\Cinder\bin\launch.ps1 -LightTest baseline` from the project root. Replace `baseline` with `bvh-high`, `sun-medium`, `gi-medium` or `no-auto-exposure` to test High BVH, Medium RT sun shadows, Medium GI or disabled FSR auto exposure individually. The `native` comparison removes all three local shadow, local RT shadow and BVH overrides together and may increase VRAM use. These overrides last for one session.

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

## Credits and licensing

Cinder has been developed independently since December 2026 on top of an existing open-source compatibility layer. The project code continues under [GPL-3.0-or-later](LICENSE). This release integrates the bilingual launcher, F10 settings, and independent launch options. It builds on community work on barrier synchronization, VRAM reclamation, pipeline caching, and streaming.

Thanks to the upstream authors and community contributors. See [Credits](CREDITS.en.md) and [Third-party components and licenses](THIRD_PARTY.en.md) for attribution and component terms. Cinder is independent of the game, console, and hardware vendors and has no official endorsement from them. Use only content you have permission to use.
