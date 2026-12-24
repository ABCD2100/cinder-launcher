# 变更记录

**简体中文** · [English](CHANGELOG.en.md)

## [1.0.1](https://github.com/ABCD2100/cinder-launcher/releases/tag/v1.0.1) · 2026-12-25

### 启动器与画质

- 重新设计五档方案。默认跟随运行模式，Series S、Series X、PS5 和 PS5 Pro 在各自的主机底座上设置固定参数。切换时保留输出分辨率、超分、帧生成、帧率上限和手柄设置。PS5 Pro 继承高全局光照和高光追太阳阴影，限制 BVH 与局部光追阴影，未集成 PSSR。
- F10 画面与进阶页显示可确认的默认档位。常用项、专家模式、搜索和仅看修改项共用同一份设置。画质优化支持 0–10 级预览、自动建议和保存前撤销。自动建议考虑最近的显存预算和输出设置。
- 新增 GPU 池自适应、独立禁用光追反射、光照、阴影，以及太阳阴影增强。五项均默认关闭，重启游戏生效。显存紧张时保持太阳阴影增强关闭。参见[画质与内存说明](Cinder/docs/waves-15-20.md)和[三次 4K 实测](README.md#4k-实测)。
- 改善多显示器 DPI、窗口识别、F7 视角覆盖和超分切换。新增行人、车流、停放车辆和热浪控制。

### 手柄、存档与稳定性

- 修复 DualSense USB 四声道端点匹配，按物理设备关联输入和音频，减少 SDL 与 Sony HID 重复输入。扬声器使用声道 1/2，高清触觉使用 3/4。实验性蓝牙音频默认关闭，支持仅触觉或触觉加扬声器。
- 新增可选的键盘渐进油门与刹车、最后一个手柄断开时请求暂停、手柄操作保持屏幕唤醒。支持异常退出后单次恢复启动和本地存档校验备份。
- 调整后台管线预热与绘制等待的优先级，保留两组预热记录。优化材质写入同步、XMA 解码和日志写入，修复异步调用取消后复用状态的竞争。加入可选的 AMD 稀疏映射保留和特定版本保护。
- 修正 Wave64 拆分的行掩码，提供实验性电缆抗锯齿和 RDNA 3 路面采样。升级时着色器与管线缓存可能重建。发行 ZIP 已包含编译好的替换着色器。

### 运行选项与诊断

> **着色器缓存影响：`FULL`（新增 `CINDER_EARLY_DEPTH_RECOVER` 与 `CINDER_WAVE_UNIFORM_OPT` 纳入翻译键与预热清单键，触发一次性着色器冷编译）**

- 运行时与修复：新增 2 MB 大页权限探针与授权脚本（`Cinder/tools/enable-large-pages.ps1`）、`1.0.2.1` 主机预设底座选择器（`CINDER_CONSOLE_PRESET`）、启动无条件 EcoQoS 退出、雨滴距离修复开关（`CINDER_RAIN_FIX`）、GI 反射瓦片降级修复（`CINDER_GI_DOWNGRADE_FIX`）、水体扰动排序修复（`CINDER_WATER_DISTURBER_ORDER`）、热浪开关（`CINDER_HEAT_HAZE`）、AVX-512/AVX2 遮挡剔除（`CINDER_OPT_OCCLUSION`）、音频 MMCSS 退出开关（`CINDER_SOUND_THREADS`），以及 `cinder doctor` / `gpu-report` / `saves` 诊断子命令。
- 超分、帧生成与神经渲染：新增 Intel XeSS-SR 接入（`upscaler = xess`）、自定义 FSR 4 INT8 DLL 目录覆盖（`CINDER_FSR_CUSTOM_PATH` 与 `fsr-custom\`）、DLSS `auto` 模型预设（RTX 40/50 自动选 `M/L/K`）与反应偏置遮罩（`CINDER_DLSS_BIAS_MASK`）、FG 相机模式（`CINDER_FG_CAMERA_MODE=real|synced|projection`），以及实验性 AMD Neural Rendering 接线（`CINDER_NEURAL_RENDERING`、`CINDER_NR_SCALE`、`CINDER_NR_REUSE`，默认关闭）。
- 显存、节奏与着色器：新增 `mip_bias` 非有限值与范围钳制（`sanitize_bias`）、分页回收开关（`CINDER_PAGER_DECOMMIT`）、热纹理防抖留存（`CINDER_TEX_KEEP_HOT`）、`<10 GiB` 显存安全预留（`CINDER_VRAM_RESERVE`）、RDNA 4 `rt_local_shadows = low` 阴影保护（`CINDER_CLEAN_SHADOWS`，已补齐 11 份语言包键）、`CINDER_FRAME_LATENCY`（`1..=3`）、`ResizeBuffers` 连续失败退出码 `24`（`CINDER_SWAPCHAIN_RETRY_MAX`），以及 `CINDER_EARLY_DEPTH_RECOVER` 与同基本块 `CINDER_WAVE_UNIFORM_OPT`；移除 3 个未接线着色器开关占位（`gfx_reg_opt`、`abi_wide_loads`、`amd_committed_guard`），保证零空操作开关。
- 启动器 UI 与配置：新增「Wave 5 增强」滚动面板（覆盖全部 24 项生效开关、FSR4 目录浏览、大页授权、Doctor / GPU 报告 / 存档校验弹窗）、预设撤销 / 显存降档 / TOML 导入导出、RDNA 4 `ps5pro_experimental` 阴影保护与中英双语翻译；`F10SettingsCatalog.cs` 预设默认改为自动超分并扩充 PS5 Pro 档位；`Cinder/options.ini` 已与 `options.example.ini` 保持逐字节同步。

### 帧节奏、流送与稳定性 · PR #1

- 帧节奏与交换链：新增自适应阻塞翻转节拍器（`frame_pacing = adaptive|even|off`），原生交换链默认升级为 3 缓冲（`swapchain_buffers = 3`）并对齐退休深度与在途上限。
- AMD 光追稳定性：将 RDNA 2 专属 RT 后构建 VRAM 暂存、位置复制排序与并发上限（4）严格限定到 RDNA 2，避免影响 RX 7900 / 9070 XT（RDNA 3/4）；RT 延迟（hold）仅在加载画面后触发，修复关菜单或切屏后的短暂色块与阴影消失。
- 显存与流式防退化：Placed Alias-Pool 堆拆分至 ≤512 MiB、解映射即释放纹理（`CINDER_PLACED_UNMAP_EVICT`）、保留完整纹理链、压力退避过期、D3D12MA 退休块防回填、DirectStorage 无缓冲 ZLIB 重试、提交内存压力后台管线限流、40,000 绘制记录池默认开启与直接分发 65,535 组切分。
- 零缓存闪烁热修复：30 FPS 头发双 LUT 录制期快照、Fed Frame-Heap 提升 CBV 写保护、`D16_S8` 升档 `D24_S8` 深度偏移 ×256 保留、`PS_DistantWindowEmissivesDeferred` 屏障、`MVFG` 实验接口默认关闭。
- XeSS FG 与 FSR：解锁 XeSS-FG 3×/4×及实验性 6×（需显式开启内存补丁，默认关闭）与独立帧槽节拍；AMD RX 9000（RDNA 4）默认选 FSR 4，旧 AMD 卡默认选 FSR 3.1。
- 稳定性与崩溃：新增进程外崩溃转储、无手柄 SDL 250 ms 轮询退避（独立重写）、休眠唤醒 >5 s 看门狗重置（独立重写）、F9 面板离屏光栅化脱离 Present 线程，以及 NVIDIA 多文件 DXCache 启动探测。

### 过滤、HDR、输入与启动器 · PR #2

- 新增各向异性过滤覆盖（`default / 4× / 8× / 16×`，`CINDER_ANISOTROPY`），基于 `Filter` 归约位保护比较与归约采样器（Darner `1a78403b`、VODKA `#4160`）。
- HDR10 改为跟随游戏窗口所在显示器并在切屏/显示变化时重查（Darner `#952` `0b0e37e0`）；补齐 FSR-FG HDR10 元数据（LarpCity `#508`）及 HDR 预乘 UI 覆盖（LarpCity `#240`）。
- DualSense 新增 L2/R2 独立阻力强度（Darner `5bdcf8c5`）、仅在 Sony VID `0x054C` 存在时自动启动触觉、摇杆中心 `128` 精准归零（VODKA `b9378de`）。
- 新增 16:10 原生分辨率（`1920x1200` / `2560x1600` / `2880x1800`）与全宽 UI 适配（LarpCity `49c7eef5` / `#253`）；修复超宽屏与信箱式地图光标对齐（Darner `a2e04ea4` / `5957ddc2` / `5f99013f`）、按键切回光标（`vodka-rdna #323`）、卡顿鼠标位移保留（LarpCity `#441`）、滚轮反向 FIFO（LarpCity `#501`）。
- 运行层新增 RTSS + DLSS FG 一次性提醒（VODKA `#4897`）、着色器替换包 `BUILD.txt`/外部标记提醒与 PSO 拒绝自动回退未替换翻译（VODKA `490597c`）。
- WinForms 启动器新增 `SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32)`（VODKA `b6eba2c`）、最大化任务栏钳制（VODKA `#4972`/`#4980`）、12 种分辨率与宽高比筛选、缺失 8 个外置 DLL / Win10 `D3D12Core.dll` 一键引导 `Setup-Dependencies.ps1 -Download`、ANSI 剥离可搜索日志查看器（VODKA `656819d`）和纯 Win32/注册表系统体检弹窗。
- **着色器缓存影响**：`NONE`（未改动 `cinder-shader/`、`shader_cache.rs` 或 `external-dlls.json`）。

### 着色器与缓存 · PR #3

- 新增 `CINDER_MESH_LINK`（兼容 `LARP_MESH_LINK`，默认开，写入 `options.example.ini` / `launch.ps1`）：对超大 Mesh-Pixel 管线（Mesh 导出 > 32 KiB）执行预链接并精简无效导出/重映射像素输入；该开关纳入管线预热清单键（`vodka-rdna #482/#499/#501`）。
- 新增 `CINDER_HEAP_NONUNIFORM`（默认 `default`，写入 `options.example.ini` / `launch.ps1`）：在 AMD RDNA 2 上默认保留贴花 `3e28ebd6128bd351` 与间接光照 `3e7c51f5a390d0f0` 的逐通道 `nonUniform` 堆索引标记，同时引入波内一致读取折叠（`LarpCity #575`）并将 `host_is_rdna2()` 纳入着色器缓存键。
- 更新 `CINDER_LOOP_EXIT`（`LarpCity #436`）：为嵌套折叠循环添加可变私有全局卡死标志，防止内层触发上限后外层重复跑满上限。
- 修复 Wave32 拆分 LDS 多返回计数原子导致的烟雾大块闪烁（`LarpCity #132`，适配 Cinder `VSH1` 路径）。
- 适配 `5120×2160` 5K 超宽屏 16 px 光照瓦片（`VODKA #3916`：16 份 `.compute.hlsl` 替换着色器 + `wide_tiles.rs`）与原生 5K UI/地图准星布局（`LMB #284`）。
- 补充 `shadow_ray_tile_sync.rs`（`LarpCity #313`）与 `shadow_tile_count.rs`（`LarpCity #308`）回归测试；核查全部 91 份替换着色器（1,821 处 `Committed*` 读取均受守卫保护）。`VODKA #2060/#3699/#3969`、`LarpCity #313/#308`、`CINDER_UNIFORM_FIRST_LANE`、`CINDER_LOOP_TAILS` 与 `CINDER_CUBE_ARRAYS` 已在 `main` 基线中存在；`VODKA #3894` 因 Cinder 使用 `table_constants` 原始缓冲（`t252`）且已对图形 user-data 做 `USER_ZERO` 而不适用。

## 1.0.0（2026-12-21）

- 提供中英文 Windows 启动器，整合 F10 画面、进阶画质、控制键位、DualSense 和诊断入口。
- 提供 1080p、2K、4K 各两档、PS5 Pro 风格实验档和官方默认。运行参数独立保存，保留帧率设置，精简重复显示。
- 在上游工作基础上调整 AMD 屏障、内存回收、管线缓存、流式加载与树木交接，补充 RX 6000 / 7000 / 9000 设置说明。
- 统一程序和构建清单版本，分离默认配置与个人数据。
- 将上游贡献和第三方许可分开记录。支持检查 8 个外部 DLL、从官方源获取或离线导入，保留原有整包校验。
