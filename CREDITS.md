# Cinder Launcher · 来源与致谢

**简体中文** · [English](CREDITS.en.md)

项目代码沿用 [GPL-3.0-or-later](LICENSE)。请保留上游作者、版权、文件头及修改说明。下列链接指向开发基线或审阅时的版本，具体贡献见社区记录。

## Cinder 的修改

自 2026 年 12 月起，Cinder 在已有兼容层上维护 Windows 双语启动器、F10 配置同步、八档预设及独立的运行选项，调整 AMD 图形同步、管线缓存和树木交接。载入、图形翻译、输入和流式读取的基础实现由上游贡献。构建基线和程序摘要见 [BUILD.txt](Cinder/BUILD.txt)。

## 运行层来源与审阅版本

| 来源 | 对应工作与核查状态 |
|---|---|
| CNF larp `1c2a608` → Marvisak 与 VIctory 贡献者 → LarpCity `v1.3.1-amd-rc.4`，`2554c234e05ef6e748407c03727e47ebd8eebe6f` | 继承加载器、图形翻译、流式加载和输入等基础实现。原项目记录为 GPL-3.0-or-later。LarpCity 后续工作涉及内存保护、屏障、光追、管线和 GPU_UPLOAD。 |
| [VODKA](https://github.com/skuza-oss/vodka/commit/da4549a766325faecbd58d7c0b830b1614d2b44b) 和 [vodka-rdna](https://github.com/VGLALALA/vodka-rdna/commit/bcc6cc1b38b45ac727ff074632a1eade11641b05) | GPLv3。既有移植与参考包括 AMD Fast-FP、延迟回收、异步存档和 DualSense 反馈。近期对照 [屏障修复](https://github.com/skuza-oss/vodka/pull/4719)，保留分离屏障的两半。 |
| [clancy-larp](https://github.com/ka1qux/clancy-larp) | GPLv3。录制顺序、DirectStorage 优先级、GI 反射和 DRED 开销。 |
| [larp-more-better](https://github.com/larp-more-better/larp-more-better/commit/2f3d9c9ab3c6af724f3d23e44dde966cf5559955) | GPLv3。手柄扬声器端点和多声道折合参考。 |
| Jaxe、dualsense-ps5-parity、Darner、lowbit / ZiZc3 / sov87 | 历史归属分别涉及 FP16 与计算预热、手柄声路与触觉、输入与 HDR、天气修复。完整修订号和授权链仍需核实，保留[原始归属说明](Cinder/src/README.md)。 |
| XCL | GPL-2.0-only 行为参考。需保留独立实现边界，逐项确认代码来源。 |
| [DarlingLucia](https://github.com/Praisser/DarlingLucia/commit/e3c3191b)、PengVIn（Radicle `rad:z2K8fticzSEZb5PF9YDFk2GHY3V3b`，`bd66bedc`） | 查阅到 GPLv3 许可文本。仅记录审阅来源，未确认直接移植。 |

## 社区贡献记录

下表保留历史记录的作者、版本、许可标识及贡献范围，具体修订版以文件头和对应补丁为准。

| 参考项目 / 作者 | 协议 | 参考或移植的核心内容 |
|---|---|---|
| **LarpCity 主线后续迭代**（`v1.3.1` 之后） | `GPL-3.0-or-later` | 加载内存保护（`#6845`）、64 路分片录制与本地绘制计数（`#6453`/`#2697`）、AMD COPY 增强屏障跳过（`#2593`）、RT/BVH 缓存修复（`#6124`/`#6364`/`#6369`/`#6757`/`#6887`/`#6856`）、流式加载与可开关 `GPU_UPLOAD`（`#4448`/`#6555`/`#6756`/`#6267`/`#6738`）、1× 各向异性修复、光追查询与 32 通道光追阴影修复（`#112`/`#146`）、AMD 编译器防挂死分支简化等 |
| **VODKA** & **vodka-rdna** | `GPL-3.0-or-later` | 安全 AMD `FAST_FP 0x19` 着色器数学加速、AMD 释放堆延迟回收防页故障、异步后台存档、PS5 DualSense 增强自适应扳机（`#2443`）、8 ms 零直流菜单轻击（`#1705`）、马达与触觉融合（`#1909`） |
| **clancy-larp** | `GPL-3.0-or-later` | 多核 CPU 最长阶段优先录制排程（`SUBRENDER_ORDER`）、≤12 线程 CPU DirectStorage 默认 `normal` 优先级、高/超高 GI 全分辨率反射 16 项 LDS 缓存修复、DRED 运行时开销规避思路 |
| **Jaxe** | `GPL-3.0-or-later` | AMD RX 7000+ 原生 FP16 / 打包半精度 FMA 与 RNE 精确舍入校正、计算管线启动预热（`WARM_COMPUTE`）、AMD 灯光/阴影闪烁与编译器防挂死调优参考 |
| **larp-more-better (LMB)** | `GPL-3.0-or-later` | DualSense USB 内置扬声器端点与 5.1/7.1 环绕中置人声折合实现参考 |
| **dualsense-ps5-parity** | 开源参考 | PS5 原生 Pad 扬声器路由、R2 自适应限速阻尼与 385 阶 1.5 kHz Kaiser-sinc 触觉低通滤波设计参考 |
| **Darner** & **XCL** | `GPL-3.0-or-later` / `GPL-2.0-only` | 沿承自上游的 DualSense HID、键位提示、HDR10/曝光、鼠标直连与底层行为参考 |
| **lowbit / ZiZc3 / sov87** | `GPL-3.0` / `GPL-3.0-or-later` | 沿承自上游的时间周期与天气锁状态修复参考 |

### PR #3（P2 Wave 4 着色器与缓存升级）移植来源

| 来源项目 | PR / Commit | 协议 | 对应改动 |
|---|---|---|---|
| **vodka-rdna** | `#482` / `#499` / `#501` | `GPL-3.0-or-later` | `CINDER_MESH_LINK` 超大 Mesh-Pixel 预链接与预热清单键隔离 |
| **vodka-rdna** / **clancy-larp** / **Jaxe** | `287e799` / `d2050385` / `v2026.12.18.6`–`.7` | `GPL-3.0-or-later` | `CINDER_HEAP_NONUNIFORM`（RDNA 2 贴花与间接光照 `nonUniform` 保护及 `host_is_rdna2()` 缓存键） |
| **LarpCity** | `#575` | `GPL-3.0-or-later` | 波内一致读取与冗余 `nonUniform` 堆索引标记折叠（`fold_uniform_wave_reads`） |
| **LarpCity** | `#436` | `GPL-3.0-or-later` | `CINDER_LOOP_EXIT` 嵌套折叠循环可变私有全局卡死标志 |
| **LarpCity** | `#132` | `GPL-3.0-or-later` | Wave32 拆分 LDS 多返回计数原子烟雾大块闪烁修复（适配 `VSH1` 路径） |
| **VODKA** / **kelvaroq** | `#3916` | `GPL-3.0-or-later` | `>4096 px` 5K 光照瓦片（`wide_tiles.rs` 与 16 份 `.compute.hlsl` 替换着色器） |
| **larp-more-better (LMB)** | `#284` | `GPL-3.0-or-later` | `5120×2160` 原生 5K UI 布局与地图准星坐标转换 |
| **LarpCity** | `#313`（`5c252054`）/ `#308`（`065d6774`） | `GPL-3.0-or-later` | 阴影光追瓦片屏障回归测试（`shadow_ray_tile_sync.rs`）与计数/Wave32 合并测试（`shadow_tile_count.rs`） |
| **VODKA** | `#2060` / `#3699` / `#3969` / `v0.7.1 0585b408` | `GPL-3.0-or-later` | 基线已含的 `COMMITTED_TRIANGLE_HIT` 守卫与 `CINDER_AMD_PLAIN_BRANCHES`；`#3894` 经核查不适用于 Cinder `t252` `table_constants` 架构 |

## 其他说明

依赖分离和来源记录的组织参考了 [VODKA](https://github.com/skuza-oss/vodka) 与 [larp-more-better](https://github.com/larp-more-better/larp-more-better)。Cinder 当前仍使用配套替换着色器，保留[原始来源说明](Cinder/src/shaders/replace/README.md#from-a-translation)。本项目的开源许可仅涵盖相应权利人有权许可的部分，不授予游戏本体、资源或商标的使用权。

[使用与构建](README.md) · [第三方组件与许可](THIRD_PARTY.md) · [变更记录](CHANGELOG.md)
