# Cinder Launcher · v1.0.0

**简体中文** · [English](README.en.md)

Windows x64 上的双语图形启动器与 Direct3D 12 兼容运行层。启动器管理游戏目录、画面、输入和启动选项，Rust 运行层负责加载、图形翻译、流式读取和设备交互。项目不提供游戏本体、密钥、存档或游戏资源。

[画面预设](#画面预设) · [硬件建议](#硬件建议) · [实验功能](#实验功能) · [从源码构建](#从源码构建) · [项目致谢](CREDITS.md) · [第三方许可](THIRD_PARTY.md) · [变更记录](CHANGELOG.md)

[下载 Windows x64 版](https://github.com/ABCD2100/cinder-launcher/releases/download/v1.0.0/Cinder-Launcher-v1.0.0-Windows-x64.zip) · [SHA256 校验文件](https://github.com/ABCD2100/cinder-launcher/releases/download/v1.0.0/Cinder-Launcher-v1.0.0-Windows-x64.zip.sha256) · [版本说明](https://github.com/ABCD2100/cinder-launcher/releases/tag/v1.0.0)

## 下载与首次使用

请在 [GitHub Releases](https://github.com/ABCD2100/cinder-launcher/releases) 的 **Assets** 下选择 `Cinder-Launcher-v1.0.0-Windows-x64.zip` 和同名 `.sha256`。GitHub 的 **Source code** 归档不含可执行文件。用 PowerShell 的 `Get-FileHash -Algorithm SHA256` 对照下载摘要。

1. 将整个顶层文件夹解压到可写目录，保留 `CinderLauncher.exe` 和 `Cinder/` 的相对位置。启动器使用 .NET Framework，启动脚本使用 Windows PowerShell 5.1。运行层按 x86-64-v3 构建，CPU 和操作系统须支持对应指令集。
2. 按[依赖准备](DEPENDENCIES.md)运行 `.\Setup-Dependencies.ps1` 检查本机文件。DirectX、Visual C++、DLSS 的 8 个 DLL 需要另行准备。阅读厂商条款后，可添加 `-Download` 从官方源获取，或用 `-Source` 从本地导入。
3. 打开 `CinderLauncher.exe`，在“启动与运行”选择或拖入自行合法准备且有权使用的兼容目录。启动器会检查目标程序。先保持自动设置和帧生成关闭，保存后再启动。
4. 首次进入会编译着色器和管线。判断卡顿时，请区分首次编译、实际帧时间和远程显示延迟。升级请解压到新目录，退出后备份旧目录的 `Cinder/data`、自定义控制和启动配置，按需迁移。不要用旧版程序覆盖新版文件。

在 Windows PowerShell 中进入解压后的顶层目录，阅读[第三方许可](THIRD_PARTY.md)后，按需执行以下命令。首次准备完成后可直接打开启动器。

```powershell
.\Setup-Dependencies.ps1 -Download
```

## 启动与设置

| 页面 | 操作 |
|---|---|
| 启动与运行 | 切换语言、选择目录和预设，单独调整主机模式、帧率上限、显示、输入、内存、兼容性、手柄及诊断选项。悬停查看用途和恢复建议。 |
| F10 · 画面预设 | 设置输出、超分、锐化和帧生成。保存或启动时写入画面配置。 |
| F10 · 进阶画质 | 分别调整阴影、反射、体积、树木和远景替代体。遇到异常先恢复默认，再逐项复测。 |
| F10 · 控制键位 | 调整键鼠映射和提示图标。DualSense 触觉、扳机与扬声器还受连接方式、设备和音频路由影响。 |

游戏内 **F10** 打开设置，**F9** 查看帧率与显存，**F7** 切换第一人称，**F8** 镜头回正，**Alt + Enter** 切换全屏。上限只约束目标帧率，实际表现以 F9 为准。

## 画面预设

| 方案 | 输出 | FSR | 内部尺寸 | 建议用途 |
|---|---|---|---|---|
| 1080p 性能 | 1920×1080 | 平衡 | 1120×624 | 显存紧张时起步，关闭动态光追阴影 |
| 1080p 画质 | 1920×1080 | 原生 | 1920×1072 | 优先保留原生细节和动态阴影 |
| 2K 性能 | 2560×1440 | 平衡 | 1488×832 | 减轻阴影和反射负担 |
| 2K 画质 | 2560×1440 | 质量 | 1712×960 | 兼顾清晰度、光照与阴影 |
| 4K 性能 | 3840×2160 | 平衡 | 2224×1248 | 保留动态光追阴影，降低内部渲染负担 |
| 4K 画质 | 3840×2160 | 质量 | 2560×1440 | 追求更清晰的 4K 输出，局部阴影和 BVH 使用中档 |
| PS5 Pro 风格 · **实验** | 3840×2160 | 质量 | 2560×1440 | 加强反射、水面和体积细节，负载可能上升 |
| 官方默认 | 运行层默认 | 默认 | 由实际模式决定 | 清除画面和进阶覆盖，保留独立运行设置 |

内部尺寸按[档位定义](F10SettingsCatalog.cs)及运行层的 16 像素网格计算，单边不超过输出尺寸。表中数值描述目标设置，游戏可能调整部分高级参数。实验档只借鉴高画质主机的视觉取向，不包含 PSSR，也不代表真实 PS5 Pro 渲染管线或专属参数。

切换这 8 档都会关闭画面内的帧生成。需要时请在选档后再开启。帧率上限、FSR 代理交换链和其他启动参数独立保存，切换预设不会覆盖它们。画面重置后若仍有异常，请另行检查启动参数。

## 硬件建议

主要开发和个人测试平台为 **Windows 11 专业版 26H2（26300）**、Ryzen 5 5600、Radeon RX 7900 XT 20 GB、48 GB 内存。这只是实际使用的单机环境。没有据此划定最低配置或推荐配置，也未完成覆盖所有预设的兼容性测试。

| 环境 | 起步设置与排查 |
|---|---|
| RX 6000 | 先用单队列、自动 Fast-FP 和自动 FP16。8 GB 型号先试 1080p 性能，避免额外常驻大量纹理。 |
| RX 7000 | 同样优先自动探测。即使同系列也不应跳过 FP16 舍入探针。除上述测试卡外，其他型号未充分验证。 |
| RX 9000 | 先保持 FSR 帧生成版本自动。仅在启用 FSR 帧生成后黑屏、掉驱或初始化异常时，对照固定 3.1。 |
| NVIDIA / Intel | 有 DLSS、XeSS-FG 等接入代码。优先默认队列和厂商支持的路径，避免强制 AMD 开关。独显、核显均未充分验证。 |
| Linux、Wine / Proton、其他 CPU 和内存组合 | 部分运行层路径存在，当前 Windows 启动器及整包未完成这些环境的验证。 |

RX 6000、9000 的建议来自代码和界面提示，未做全系列实测。显存约 8 GB 时保持常驻 Mip 默认或 0，必要时试打包复制并观察 COPY 开销。12 GB、20 GB 有余量时才分别尝试 1024、2048 MB。系统提交空间紧张时可开启低内存保护，可能增加重载。计算管线预热会占用启动时间与内存，16 GB 显存和 24 GB 系统内存以下建议先关。编译线程和 COPY 增强屏障优先自动。

## 实验功能

| 选项 | 初始值 | 使用与恢复 |
|---|---|---|
| PS5 Pro 风格 | 未选中 | 先观察 GPU 帧时间和显存。出现噪点或波动时选 4K 画质或官方默认。 |
| 树木交接、LOD 倍率、请求余量 | 关、1、自动 | 交接开启且倍率大于 1 才尝试扩展。提高倍率或提前请求会增加流送压力，树木缺失时恢复三项默认。 |
| GPU_UPLOAD 暂存 | 关 | 仅比较复制路径时试用。会占用显存，卡顿或掉驱时关闭。 |
| AMD Fast-FP | 自动 | 完整模式改变浮点重排并可能触发重译。闪点或阴影异常时改回自动或关。 |
| 原生 FP16 | 自动 | 探针决定适用路径。强制或快速模式可能造成精度误差，恢复自动后再比较。 |
| Mesh-Pixel 预链接（`CINDER_MESH_LINK`） | 开 | 救回超出 32 KiB 导出的 Mesh-Pixel 管线（`options.ini` 对应 `mesh_link`）。修改后使预热清单失效并触发重新编译。 |
| 堆索引非统一标记（`CINDER_HEAP_NONUNIFORM`） | 自动 | 默认仅在 AMD RDNA 2 对特定贴花与间接光照着色器保留 `nonUniform` 标记（`options.ini` 对应 `heap_nonuniform`）。修改或切换着色器版本会触发 **`FULL` 着色器缓存冷编译**。 |
| 反射与光追 | GI 反射修复开，光追随档位 | 高反射、局部阴影和 BVH 会增加负载。曾观察到高局部阴影和高 BVH 同时启用时发生设备挂起，原因未确定。先退回中档。 |
| FSR 代理交换链 | 关 | 仅在 FSR 2× 帧生成和 8 位 SDR 下试用。HDR、窗口模式或异常时恢复关闭。 |
| 剔除、引擎池、引擎修复、头发阴影、小灯遮挡、原生作业、栅栏轮询、灯光优先级 | 均关 | 仅作单变量排查。出现错绘、卡死或 CPU 占用异常时撤回改动。 |
| DRED、GPU 进度和流送跟踪 | 均关 | 仅在复现异常时开启，完成后关闭。日志会增加磁盘写入。 |

## 局限与问题反馈

复杂场景可能出现帧时间波动、树木和远景替代体切换异常或贴图延迟。帧生成无法消除低基础帧率、CPU 瓶颈或输入延迟。更换驱动、修改着色器翻译选项或更新替换着色器可能触发重新编译。

遇到问题时先恢复默认、关闭帧生成和诊断开关，再一次只改变一项。在 [Issues](https://github.com/ABCD2100/cinder-launcher/issues) 提供版本、系统、CPU、GPU、驱动、内存、预设、冷启动或预热状态及最短复现步骤。日志在 `Cinder/logs/`，可通过“查看日志”或“打包日志”收集。提交前逐项检查并移除身份、目录、存档、机器标识和未授权内容。

## 从源码构建

需要 Windows x64、Visual Studio 2022 C++ Build Tools、Windows SDK 10.0.26100.0（含 `rc.exe` 和 `dxc.exe`）、稳定版 Rust MSVC、Python 3.12+ 与 .NET Framework 4.x 编译器。准备 Cargo.lock 对应的本地依赖和 [FidelityFX 2.4.0 原始文件](Cinder/src/patches/README.md)。项目不会在离线构建时下载 SDK。

以下命令从源码根目录运行，`python` 指上述解释器。部署命令会替换当前构建副本中的程序并刷新摘要，请使用独立副本。必须先具备匹配的伴随 DLL、校验输入及完整的替换着色器源。缺少这些材料的源码快照不能独立生成已验证发行包。

```powershell
python -B -X utf8 Cinder/tools/build.py build --release --locked --offline -p cinder --bin cinder
python -B -X utf8 Cinder/tools/build.py test --workspace --locked --offline --no-fail-fast
python -B -X utf8 Cinder/tools/promote.py --build-launcher
python -B -X utf8 Cinder/tools/verify_package.py verify
powershell -NoProfile -ExecutionPolicy Bypass -File Cinder/tests/MainlinePreflight.ps1
```

`promote.py` 编译 C#、部署 Rust 程序和替换着色器，更新 `BUILD.txt`、`slot.py`、`package/hashes.json`、源码清单及 `SHA256SUMS.txt`。日常使用无需 Python。完整性校验需要全部 15 个运行库。仅含源码的目录还需按[第三方清单](THIRD_PARTY.md)配齐另外 7 个组件及其许可。

从 Git 仓库构建时，请先在独立副本内准备 `Cinder/qa/`、`Cinder/isolated/cache/pipelines/` 两个空目录，并将 `Cinder/options.example.ini` 复制为 `Cinder/options.ini`。安装依赖和运行上述部署命令前，请按 [第三方组件说明](THIRD_PARTY.md) 准备运行库。源码中的已发布摘要对应本次发行构建，重新编译后文件摘要可能变化。部分开发回归依赖未随包分发的历史输入。

### 离线打包核验

从发行 ZIP 解压到新的可写目录，补齐依赖且尚未保存个人配置时，运行 `python -B packaging/verify_split.py`。工具会用 `packaging/files.json` 核对审核过的文件，排除 8 个外置 DLL，再解压到临时目录，恢复依赖并运行原校验器。工具生成本地 ZIP 和摘要，不会上传。源码仓库本身不含发行二进制，不能直接作为打包输入。工具会拒绝缺少清单、包含用户数据或已有同名输出的目录。不要在日常游玩的目录打包。

## 主分支更新

合并后的版本包含着色器和管线缓存变更。首次启动可能需要完整重编，耗时会比后续启动长。支持 5120×2160 输出，使用原生 5K 界面需 Series X 模式和受支持的零售版。

XeSS-FG 默认使用 2×。更高倍率需要显式允许内存补丁，独立节拍也需单独开启。两项均可能影响稳定性，默认关闭。

### 画面、输入与启动器

- **各向异性过滤覆盖**（`CINDER_ANISOTROPY` / `anisotropy`）：F10 与启动器提供 `默认 / 4× / 8× / 16×`，通过 `Filter` 归约位保护比较与 min/max 归约采样器（Darner `1a78403b` + VODKA `#4160`）。
- **HDR 随窗口切屏 + FSR-FG HDR10 + 预乘 UI**（`CINDER_HDR_MIN_NITS` / `CINDER_HDR_MAX_FULL_NITS`）：动态查询窗口所在显示器并响应 `WM_WINDOWPOSCHANGED` / `WM_DISPLAYCHANGE`，补齐 FSR-FG HDR10 元数据（LarpCity `#508`）与预乘 UI 覆盖（`#240`）。
- **DualSense 与键鼠修复**：独立 L2 / R2 力度（`dualsense_trigger_l2` / `dualsense_trigger_r2`）、仅 Sony VID `0x054C` 自动启用触觉、摇杆中心 `128` 归零（VODKA `b9378de`）、16:10 原生分辨率与全宽 UI 适配（LarpCity `49c7eef5` / `#253`）、超宽屏与信箱式地图光标对齐（Darner `a2e04ea4` / `5957ddc2` / `5f99013f`）、按键切回地图光标（`vodka-rdna #323`）、卡顿鼠标位移保留（LarpCity `#441`）、滚轮反向 FIFO（LarpCity `#501`）。
- **启动器安全与体检升级**：`SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32)`（VODKA `b6eba2c`）、最大化任务栏钳制（VODKA `#4972`/`#4980`）、12 种分辨率与宽高比筛选、缺失 8 个外置 DLL / Win10 `D3D12Core.dll` 一键引导 `Setup-Dependencies.ps1 -Download`、着色器替换包版本校验与 PSO 拒绝自动回退未替换翻译（VODKA `490597c`）、RTSS + DLSS FG 提醒（VODKA `#4897`）、ANSI 剥离可搜索日志查看器（VODKA `656819d`）及纯 Win32/注册表系统体检弹窗。

## 来源与许可

Cinder 自 2026 年 12 月起在已有开源兼容层上独立修改，项目代码沿用 [GPL-3.0-or-later](LICENSE)。本版整合了双语启动器、F10 设置和独立运行选项，并在社区工作基础上调整屏障同步、显存回收、管线缓存和流式读取；PR 1（P0 零缓存重建）补充了自适应阻塞翻转帧节奏与三缓冲交换链、RDNA 2/3/4 光追策略限定、显存/流式防退化、零缓存闪烁热修复、XeSS-FG 3×/4×及实验性 6×（需显式开启内存补丁，默认关闭）与 FSR 3.1/4 自动选型、进程外崩溃转储与 F9 离屏光栅化。

感谢上游作者和社区贡献者。详见[项目来源与致谢](CREDITS.md)及[第三方组件与许可](THIRD_PARTY.md)。本项目与游戏、主机及硬件厂商无官方隶属或背书关系。只使用自己有权使用的内容。
