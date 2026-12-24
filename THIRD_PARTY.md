# 第三方组件与许可 · v1.0.1

**简体中文** · [English](THIRD_PARTY.en.md)

[项目代码许可](LICENSE) · [上游作者与修改记录](CREDITS.md) · [运行依赖准备](DEPENDENCIES.md)

各组件保留原有许可、版权和免责声明。下表说明 Windows x64 发行包的组件与外部依赖。项目许可证不改变第三方软件的使用和分发条件。

## 构建和运行依赖

请从各厂商或项目官方渠道取得有权使用的匹配版本，保留各自的许可和版权声明。下表路径相对于 `Cinder/bin/`。功能可关闭的库也可能是当前完整性清单的必检项。自行准备组件时须匹配锁定摘要，缺件或版本不符请停止部署。

| 组件与版本 | 位置及条件 |
|---|---|
| [FidelityFX SDK 2.4.0](https://github.com/GPUOpen-LibrariesAndSDKs/FidelityFX-SDK/tree/7539ae8b6568ad29ed78a753404351daf3b5cca7) | 按[补丁说明](Cinder/src/patches/README.md)准备 13 份 MIT 源文件。保留 [AMD 声明](licenses/AMD-FFX-source.txt)。运行库另审。 |
| [AMD FSR](https://gpuopen.com/amd-fsr/) Loader 2.3.0.4555、Upscaler 4.1.2.4555、Frame Generation 4.0.2.4555 | `fsr/`，3 个原版 DLL。[二进制许可](licenses/AMD-FidelityFX.md) 及 [SDK 第三方声明](licenses/AMD-third-party.md) 随附。 |
| [NVIDIA DLSS v310.9.16](https://github.com/NVIDIA/DLSS/blob/v310.9.16/LICENSE.txt) | `dlss/`，3 个 DLL 由用户单独从 NVIDIA 取得，适用 NVIDIA SDK 条款。 |
| [Intel XeSS SDK v3.0.2](https://github.com/intel/xess/tree/8fe81bdbbaf00b3c1b733fd0d830c333dc84e6f0) | `libxell.dll`、`libxess_fg.dll`。按 [Intel Simplified Software License](licenses/bin-Intel-XeSS-LICENSE.txt) 保留原版二进制、版权及[第三方声明](licenses/Intel-third-party-programs.txt)。 |
| [SDL 3.4.20](https://github.com/libsdl-org/SDL) | `sdl/`，保留 [zlib 许可](licenses/sdl-LICENSE.txt)。 |
| [DittoSR 0.7.1](https://github.com/Vancete/DittoSR/releases/tag/v0.7.1) | `dittosr/`，保留 [MIT 许可](licenses/dittosr-LICENSE)、随附[第三方声明](licenses/DittoSR/THIRD-PARTY-NOTICES.md)和子组件许可。DLL 保持原版，INI 自定义了交换链及快捷键。 |
| [Agility SDK 1.620.2](https://www.nuget.org/packages/Microsoft.Direct3D.D3D12/1.620.2) 和 [Visual C++ 运行库](https://learn.microsoft.com/cpp/windows/latest-supported-vc-redist) 14.50.35719.0 | `D3D12/` 和 `msvcp140.dll`、`vcruntime140*.dll`。5 个 DLL 由用户另行取得。参阅 [DirectX 条款](https://www.nuget.org/packages/Microsoft.Direct3D.D3D12/1.620.2/License) 和 [VC 运行库说明](https://learn.microsoft.com/cpp/windows/redistributing-visual-cpp-files)。 |
| Rust crates、D3D12 Memory Allocator、NVIDIA Image Scaling | 见 [Rust 许可索引](licenses/README.md)、[Cargo.lock](Cinder/src/Cargo.lock) 和随源文件的许可声明。 |

请保留随附的许可与版权声明。有关图形翻译及替换着色器的来源，参阅[项目致谢](CREDITS.md)和[着色器说明](Cinder/src/shaders/replace/README.md)。
