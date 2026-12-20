# Third-party components and licenses · v1.0.0

[简体中文](THIRD_PARTY.md) · **English** · [English README](README.en.md)

[Project license](LICENSE) · [Upstream credits and contributions](CREDITS.en.md) · [Runtime dependency setup](DEPENDENCIES.en.md)

Each component retains its own license, copyright notices, and disclaimers. Cinder's license does not change the terms for using or distributing third-party software.

## Build and runtime dependencies

The table covers the Windows x64 release. Obtain matching versions from the official vendors or projects, make sure you have permission to use them, and keep their licenses and copyright notices. Paths to runtime files are relative to `Cinder/bin/`.

The integrity check can require a library even when you disable the feature that uses it. Check files you supply against the pinned hashes. Stop deployment if a file is missing or its hash differs.

| Component and version | Files and terms |
|---|---|
| [FidelityFX SDK 2.4.0](https://github.com/GPUOpen-LibrariesAndSDKs/FidelityFX-SDK/tree/7539ae8b6568ad29ed78a753404351daf3b5cca7) | Follow the [patch instructions](Cinder/src/patches/README.md) to prepare the 13 MIT-licensed source files. Retain the [AMD notice](licenses/AMD-FFX-source.txt). Separate terms cover the runtime binaries. |
| [AMD FSR](https://gpuopen.com/amd-fsr/) Loader 2.3.0.4555, Upscaler 4.1.2.4555, Frame Generation 4.0.2.4555 | The release includes three unmodified DLLs in `fsr/`, the [binary license](licenses/AMD-FidelityFX.md), and the [SDK third-party notices](licenses/AMD-third-party.md). |
| [NVIDIA DLSS v310.9.16](https://github.com/NVIDIA/DLSS/blob/v310.9.16/LICENSE.txt) | Obtain the three DLLs for `dlss/` separately from NVIDIA. The NVIDIA SDK terms apply. |
| [Intel XeSS SDK v3.0.2](https://github.com/intel/xess/tree/8fe81bdbbaf00b3c1b733fd0d830c333dc84e6f0) | Keep `libxell.dll` and `libxess_fg.dll` unmodified. Retain the copyright and [third-party notices](licenses/Intel-third-party-programs.txt) under the [Intel Simplified Software License](licenses/bin-Intel-XeSS-LICENSE.txt). |
| [SDL 3.4.20](https://github.com/libsdl-org/SDL) | The DLL is in `sdl/`. Retain the [zlib license](licenses/sdl-LICENSE.txt). |
| [DittoSR 0.7.1](https://github.com/Vancete/DittoSR/releases/tag/v0.7.1) | The DLL in `dittosr/` is unmodified. Cinder customizes the swap chain and hotkeys in the INI file. Retain the [MIT license](licenses/dittosr-LICENSE), [third-party notices](licenses/DittoSR/THIRD-PARTY-NOTICES.md), and licenses for the individual components. |
| [Agility SDK 1.620.2](https://www.nuget.org/packages/Microsoft.Direct3D.D3D12/1.620.2) and [Visual C++ runtime](https://learn.microsoft.com/cpp/windows/latest-supported-vc-redist) 14.50.35719.0 | Obtain these five DLLs separately. The two Agility SDK files go in `D3D12/`. Place `msvcp140.dll`, `vcruntime140.dll`, and `vcruntime140_1.dll` directly in `Cinder/bin/`. See the [DirectX terms](https://www.nuget.org/packages/Microsoft.Direct3D.D3D12/1.620.2/License) and [Visual C++ redistribution guidance](https://learn.microsoft.com/cpp/windows/redistributing-visual-cpp-files). |
| Rust crates, D3D12 Memory Allocator, and NVIDIA Image Scaling | See the [Rust license index](licenses/README.md), [Cargo.lock](Cinder/src/Cargo.lock), and the license notices in the source files. |

Keep the accompanying licenses and copyright notices. For the origins of the graphics translation code and replacement shaders, see the [project credits](CREDITS.en.md) and [shader documentation](Cinder/src/shaders/replace/README.md).
