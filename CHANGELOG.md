# 变更记录

**简体中文** · [English](CHANGELOG.en.md)

## 未发布（PR 1：P0 零缓存重建）

- 帧节奏与交换链：新增自适应阻塞翻转节拍器（`frame_pacing = adaptive|even|off`），原生交换链默认升级为 3 缓冲（`swapchain_buffers = 3`）并对齐退休深度与在途上限。
- AMD 光追稳定性：将 RDNA 2 专属 RT 后构建 VRAM 暂存、位置复制排序与并发上限（4）严格限定到 RDNA 2，避免影响 RX 7900 / 9070 XT（RDNA 3/4）；RT 延迟（hold）仅在加载画面后触发，修复关菜单或切屏后的短暂色块与阴影消失。
- 显存与流式防退化：Placed Alias-Pool 堆拆分至 ≤512 MiB、解映射即释放纹理（`CINDER_PLACED_UNMAP_EVICT`）、保留完整纹理链、压力退避过期、D3D12MA 退休块防回填、DirectStorage 无缓冲 ZLIB 重试、提交内存压力后台管线限流、40,000 绘制记录池默认开启与直接分发 65,535 组切分。
- 零缓存闪烁热修复：30 FPS 头发双 LUT 录制期快照、Fed Frame-Heap 提升 CBV 写保护、`D16_S8` 升档 `D24_S8` 深度偏移 ×256 保留、`PS_DistantWindowEmissivesDeferred` 屏障、`MVFG` 实验接口默认关闭。
- XeSS FG 与 FSR：解锁 XeSS-FG 3×/4×（实验 6×）与独立帧槽节拍；AMD RX 9000（RDNA 4）默认选 FSR 4，旧 AMD 卡默认选 FSR 3.1。
- 稳定性与崩溃：新增进程外崩溃转储、无手柄 SDL 250 ms 轮询退避（独立重写）、休眠唤醒 >5 s 看门狗重置（独立重写）、F9 面板离屏光栅化脱离 Present 线程，以及 NVIDIA 多文件 DXCache 启动探测。

## 1.0.0（2026-12-21）

- 提供中英文 Windows 启动器，整合 F10 画面、进阶画质、控制键位、DualSense 和诊断入口。
- 提供 1080p、2K、4K 各两档、PS5 Pro 风格实验档和官方默认。运行参数独立保存，保留帧率设置，精简重复显示。
- 在上游工作基础上调整 AMD 屏障、内存回收、管线缓存、流式加载与树木交接，补充 RX 6000 / 7000 / 9000 设置说明。
- 统一程序和构建清单版本，分离默认配置与个人数据。
- 将上游贡献和第三方许可分开记录。支持检查 8 个外部 DLL、从官方源获取或离线导入，保留原有整包校验。
