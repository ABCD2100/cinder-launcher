# 变更记录

**简体中文** · [English](CHANGELOG.en.md)

## v1.0.8 (2027-01-02)

- **RX 7000 / RDNA 3。** 原生 Windows 下，391 支符合条件的 `Z_ORDER=3` 丢弃像素着色器输出 `SV_Depth = SV_Position.z`，降低驱动超时风险。可用 `CINDER_RDNA3_REZ_DEPTH=off` 关闭，其他架构不受此项影响。原生 AMD 的 `cbufferLoadLegacy` 动态行号用 `& 0xfff` 限制在 64 KiB 内，防范驱动 `32.0.32031.5009` 疑似因 64 位进位而偏移 4 GiB 的问题。
- **着色器翻译。** 修正输入、输出签名排序，4 支旧像素着色器通过 DXIL 验证。分支汇合后保留各通道的描述符选择，保留 RDNA 2 和 Steam Deck 的纹理尺寸句柄复用及独立 Buffer 保护。折叠常量逻辑右移后的冗余掩码，为打包归约增加 NaN 回归测试，并为雾深度着色器 `a3d1a26ad0c8c2cd` 补上单波内存栅栏 `barrier(8)`。
- **14 支计算着色器。** 12 支照明着色器移除只写不读的 512 项共享数组。`6d7fe7745ab9c6d8` 在 8 处用 `Load3` 合并顶点读取，`07c93bfb77fecebb` 用 `WaveActiveAnyTrue` 选择 0 或 32，省去共享内存原子竞争和一道初始化屏障。两种堆布局共更新 28 份 DXIL。
- **运行稳定性。** 零售版 `1.0.2.1` 在 `CINDER_RETAIL_GUARDS=1` 且未禁用 `CINDER_ENGINE_POOLS` 时，将等待文件分块池从 70,000 扩至 200,000。可用 `CINDER_MESH_COUNT_BOUND=1` 检查间接网格计数。纹理屏障裁剪范围并拒绝溢出，大块 mip 零填充可处理分配失败，异常首行日志改用 160 字节栈缓冲，4 处遮挡查询仅读取 8 字节以免跨页。
- **帧生成与外设。** FSR 帧生成可选排除车旁窄柱和护栏（`CINDER_FG_CAR_POSTS=1`），或按渲染高度适配 4K 车辆颠簸（`CINDER_FG_CAR_BOB=1`）。窗口重新获得焦点时重置 XeSS 帧生成反馈代数。XeSS 锐化跳过输出填充区，DLSS 和 XeSS 的正偶数抖动相位数加一（`CINDER_CLIP_JITTER=0` 可关闭）。自动音频优先选择非手柄设备，其他输出都不可用时才回退到 DualSense 或 Wireless Controller 扬声器。

**Cache: FULL。** 共享翻译器和 28 份替换 DXIL 已更新。首次启动会完整重译着色器，随后自动重启，无需删缓存或改配置。一次 RX 7900 XT 实测中，冷预热约 17.5 分钟，重启后预热约 7.8 秒，查询的 6,586 项翻译缓存全部命中。耗时因硬件和驱动而异。

## v1.0.7 (2027-01-01)

- **Steam Deck OLED。** AMD `1002:1435` 现在和 LCD 版 `1002:163F` 一样识别为 RDNA 2，使用对应的光追构建策略，并按 GPU 代际隔离着色器缓存。相同设备 ID 的非 AMD 显卡和 RDNA 3（含 RX 7900 XT `0x744C`）的识别规则不变。
- **RDNA 2 着色器编译。** 针对 `CS_RaytracingResolve` 编译时 `amdxc64.dll` 反复写入 `0x2000000c` 崩溃的问题，`size_view_handle` 仅在 RDNA 2 上为纹理尺寸查询复用常规视图句柄。Buffer 仍使用独立的 `nonUniformIndex=true` 尺寸句柄，`waterfall` 和 4 个角色头部 Resolve 特例不变。RDNA 3 等其他架构生成的 DXIL 逐字节不变。

**Cache: FULL。** 共享翻译器 `lower.rs` 已更新，升级后首次启动会自动重新翻译全部着色器。无需清缓存或改配置。

## v1.0.6 (2027-01-01)

- **Steam Deck 启动崩溃。** 对已确认使用统一内存（UMA）且专用显存段小于 10 GiB 的设备，自动流式池取 WDDM 有效共享预算的三分之一，启动保护下限为 1,280 MiB，始终受系统预算和原池大小限制。以专用段 999 MiB、共享预算 7,916 MiB 的 Windows Steam Deck 为例，这修复了 420 MiB FXDB 后备块申请被拒导致的 `+0x2219650` 崩溃。显式 `--stream-budget` 仍优先，独显和专用段至少 10 GiB 的设备沿用原策略。
- **AMD 后台预编译。** `CINDER_COMPILER_GUARD` 保留低页保护，新增规则仅处理后台预编译线程在 `amdxc64.dll` 内向 `0x2000000c` 写入时的异常（`access == 1`）。守卫校验 VEH 注册结果，跳过故障管线，清理活跃创建状态并唤醒等待者，最多补建 8 次工作线程，120 秒无进展时由看门狗介入。日志记录 `amdxc64+RVA`、PSO 键和 16 位十六进制着色器哈希。`warm-bad.txt` 自动记录按设备、驱动和翻译指纹隔离。

**Cache: NONE。** 本次更新不会触发约 9 万个着色器重新翻译，预热清单可能刷新。

## v1.0.5 (2027-01-01)

### 启动器、游戏内菜单与掌机

- 关闭启动器时自动保存手动调整的窗口尺寸。小屏临时缩放不会覆盖原偏好。F9 详细面板在 4K 下缩至 541×734（占屏 4.79%），保留全部指标和低分辨率可读下限。
- 补全 F10 简体中文，覆盖 676 条菜单文本、45 项控制键位、动态状态和经典菜单。128 项共享设置顺序与启动器一致，本机 GDI 检查的 830 个非 ASCII 字符均可显示。
- 补测 Steam Deck 1280×800 自动分辨率。新增两项默认关闭的低配选项，`CINDER_JOB_WORKER_CAP` 仅对 1–12 线程 CPU 生效，`CINDER_POOL_FLOOR_TRIM_MB` 仅在专用显存低于 10 GiB 时缩减自动预算。

### 画质与帧生成

- 修复 6 支计算着色器中 11 处嵌套 `heap_srv_raw` 读取遗漏的 `shifted()`，重编并验签双布局共 12 份 DXIL，新增回归检查。3 支架空电缆着色器的太阳阴影最小半径升至 3 cm。
- 原生 Windows 上的 AMD 显卡默认去掉打包半精度高半位的冗余掩码（`CINDER_BARE_HIGH_HALVES`），修复碎玻璃移动拖影。修正商店货架闪烁（`drawn_beside`）。新增失焦限帧 `CINDER_BACKGROUND_FPS`，默认关闭。
- 帧生成遇到显存不足时等待 1 秒再重试。手动 FSR-FG、DittoSR 和 MVFG 在重建上下文或切换 HUD 输入时统一重置历史并保留原帧。菜单注明非 Intel 显卡的原版 XeSS-FG 上限为 2×。

### 稳定性与驱动防护

- 零售版 1.0.2.1 新增脚本回收循环、工作线程与 `gone` / `junction` 空读、`NEW_ITEMS` 污渍后续处理防护。`wheel_contacts` 通过原子操作防止重复释放，`object_room` 容量扩至 10 万。
- 新增 `amdxc64` Reset bit-35 异常防护（VEH）。`tablefill` 在视图堆尾校验整条记录。启动时清除继承的 `*_DRED` 变量并固定本次 DRED 状态，仍可显式开启单局 GPU 诊断。
- 音频输出环默认扩至 8 块（约 43 ms），记录跳填。退出时给异步日志 2 秒排空，崩溃时同步落盘。手柄振动按物理槽和连接 ID 隔离。未指定代理时从 System32 加载 `winmm`。

**升级提示**　本版更新了着色器和翻译器，首次启动会自动冷预热一次并重建缓存。无需手动清理旧缓存。

## v1.0.4 (2026-12-31)

### 启动器：可调尺寸、多分辨率/掌机响应式布局与低配自动模式

- 主窗口支持自由拖拽调整尺寸、最大化与跨屏安全钳位（脱敏记忆宽高与最大化状态），按屏幕工作区与 DPI 自适应 1K / 2K / 4K 及掌机分辨率（含 Steam Deck 1280×800、1280×720、1920×1200 等），窄屏自动切换横向导航与滚动，子弹窗自动防超屏。
- 新增硬件自动识别低配五档分流（真 UMA 掌机、4–6 GB 极限显存、8 GB 平衡、低内存/弱核叠加、高配默认隐藏零干扰），提供 `low_spec_mode`（自动/开/关）开关、专属「低配优化」页签与 4 档可预览可撤销快选方案。
- 完善单局「GPU 崩溃诊断」显式开关（默认关闭零开销，旁置查看/打包日志入口），扩展预热线程配置至 `1–32`（支持低内存 `3` 工人），新增可选近景优先纹理保护开关 `near_texture_protect`（默认关闭）。

### 低配与掌机运行层优化（高配默认零影响）

- 基于 D3D12 `ARCHITECTURE1` 真实识别 UMA 统一内存架构并分别记录显存预算、可用物理内存、系统 Commit 与进程私有提交，首次设备移除时无阻塞固定诊断快照。
- 在持续显存/内存压力下自动收缩空闲 `Card`/`CardRt` 堆、将稀疏页回收宽限缩至 0.5 秒、低内存时暂停推测预热并缩短空闲 staging arena 滞留（5s→2s/0s），并新增可选近景优先纹理降档保护（`CINDER_NEAR_TEXTURE_PROTECT`，默认关闭）。
- 增强启动前原生 D3D12 能力三态诊断（Mesh Shader / SM 6.6 / `SV_Barycentrics` 明确指明缺项），修正 Steam Deck 等 UMA 设备 `+0x2219650 (0x3fa)` FXDB 分配失败被误报为 1080p DLAA 的提示并补充只读分配器快照与 `pager` 分类页数日志。

### 稳定性、同步与零售版防护强化（严格零缓存影响）

- 修复同命令列表重激活闲置内存页漏刷新、Fence 结算期回卷死等与 `ExecuteIndirect` 越界拒绝时的 D3D12 图形查询失衡（LMB `#1412/#1413/#1414`）。
- 新增零售版 `1.0.2.1` 精确字节码校验防护：60+ FPS 浅水/泳池真实帧间隔水波时钟、车轮地面卸载空指针防护、载具污渍与空 `rcx` 防护、`D3D12Core` 事件环游标 bit-35 VEH 修复、运动任务节点 15 秒纯报告看门狗及可选第一人称车内音频横向居中（`CINDER_CAR_LISTENER`，默认关闭）。
- 退游与重启路径新增 2 秒有界帧边界全队列（Direct/Compute/Copy）排空加固，并补充计算分发 Y 轴超限一次性诊断告警。

## v1.0.3 (2026-12-31)

### 启动器升级

- 通过 Win32 和 DXGI 识别 CPU 核心拓扑、内存、独显、显存与主屏分辨率，换机时可按脱敏硬件指纹重新适配，支持预览和一键撤销。
- 专家模式精简为常用、手柄、性能、帧生成、兼容、图形工具六页，隐藏 49 项常开修复和调试控件，保留默认行为与旧 `options.ini` 读写。
- PS5 预设的局部阴影升至高，支持旧值升级，并改进五档预览、社区配置安全导入和双语布局。

### 游戏内 F9 / F10 适配

- F9 换用暖琥珀色深色卡片，可切换精简和详细视图，查看原生 FPS、帧时间、1% / 0.1% 低帧、慢帧条形图、XeSS-FG 有效率与估算输出、GPU / CPU、显存、提交内存及超分、低延迟和管线状态。
- F10 统一为 Cinder 双栏菜单，补齐双语说明并对齐 128 项共享设置的顺序，AMD 显卡默认隐藏 NVIDIA 专属项，保留注释并原子保存，避免与暂停地图抢输入。

### 运行层、着色器稳定性与外设体验

- 改进 AMD RDNA 3 / RX 7000 的纹理生命周期、阴影间接调度、堆回收、拷贝栅栏重试和光追保护，降低卡死与掉驱风险。
- 优化多核及混合架构的任务调度、上传准备和纹理同步，减少晚队列积压，加快管线预热和驱动缓存复用。
- 改进 XeSS-FG 2× 与 XeLL 的稳态调度，修复树叶阴影镂空、蒙皮闪烁和 2D gather 寻址问题，新增可选的去色散开关。
- 改进 DualSense 的 USB / 蓝牙自适应扳机、R2 载具限速、四声道触觉与扬声器，优化断连恢复和音频线程。

## v1.0.2 · 2026-12-26

### Waves 1–4B

- **外置 FSR 与帧生成**。启动器和脚本预检本地加载器、超分和帧生成组件。代理安全联动使用 FSR 2× SDR，关闭 HDR、车辆和边缘修正、自动 VRR 和低延迟限帧。可恢复官方路径。加入后台节流、纹理上传软上限、帧节拍和光照诊断。
- **输入**。手柄断连支持 normal、pause 和 grace，可自动切换多手柄。原生 DualSense 的 PS + 静音组合可打开 F10。键鼠按驾驶、瞄准和拖动场景处理，新增驾驶专用氮气键。保存键位时检测并发修改。
- **拍照与存档**。保存全分辨率 PNG，HDR 可同时写入线性 scRGB `.jxr`。F10 存档页只读检查冲突、占用和中断状态，不自动合并或覆盖存档。共享锁重试有时间上限。
- **AMD 着色器**。内嵌 [14 个程序](Cinder/src/shaders/amd/README.md)，包括 4 个发丝模拟和 10 个渲染程序。不满足 Windows AMD、波宽或堆布局条件时沿用回退路径。修复立方体数组描述符的数值读取越界。`place_values` 仅供符合条件的 AMD 计算着色器试用，默认关闭。

### 默认值与升级

[8 项推荐默认值](README.md#v102-默认设置)为 `pad_disconnect=grace` 和默认开启的 `background_quiet`、`ps_mute_menu`、`pad_auto_switch`、`photo_hdr_copy`、`fg_cap_low_latency`、`smh_opt`、`rdna_opt`。旧配置中的显式选择继续生效。出现异常可用 `-Recovery` 恢复启动一次。Git 仓库不含专有运行库或外部代理。

新程序改变预热清单（`WARM_MANIFEST`），AMD 包只影响命中的管线（`PARTIAL`）。本版共享翻译器变更或改变 `place_values` 有效状态可能引发全量重译（`FULL`）。无需手动清空缓存。

### Item 20 · 16 项运行时修复

本组独立评估为 `NONE`，不改变着色器翻译键。离线回归无法确认实机画面、驱动稳定性或帧率收益。

1. 纹理首拷失败时保留空视图，成功重试后才发布。批量上传保留所有有效拷贝的顺序。
2. 计算队列等待图形上传完成，同时遵守初始化和游戏提交的栅栏。
3. 停机最多等待 5 秒，覆盖挂起、取消、内联完成及回调触发的后续存档。
4. 正式版 GPU 等待超过 10 秒时记录各队列最早未完成批次，每次等待只采样一次。
5. DRED 遇到屏障时可回看此前 12 条命令，保留相关标记。
6. 区分设备重置和挂起，避免仅凭重置推断 TDR 超时。
7. 对单条 64 字节涂装命中记录使用有界 SRV，保留合法的第二条记录。
8. DispatchMesh 传递三维组数，检查各轴和组数乘积上限。
9. 用作用域守卫为成功映射的回读资源执行 Unmap，覆盖提前返回和异常展开。
10. SDL 停振失败时有限重试，新振动请求可替代旧请求。
11. 256 MiB 的已提交几何空块冷却 300 帧，完成录制与栅栏检查后回收，保留一个备用块。
12. 仅在可选 mip 回收发生锁竞争时跳过维护，必要操作仍等待。
13. 描述符复制兼容缺省长度、空段、分散范围和重叠复制，同址缓冲区区分元素数与步长。
14. 仅合并独立纹理转换，在重复资源、拆分屏障和有序等待处断开批次。
15. 按录制序号追踪最早存活列表和延迟释放对象，避免过早复用几何范围。
16. 分开统计帧生成队列丢弃的原始帧和生成帧，避免重复计算逾期丢帧。

## [1.0.1](https://github.com/ABCD2100/cinder-launcher/releases/tag/v1.0.1) · 2026-12-25

### 启动器与画质

- 重新设计五档方案。默认跟随运行模式，Series S、Series X、PS5 和 PS5 Pro 在各自的主机底座上设置固定参数。切换时保留输出分辨率、超分、帧生成、帧率上限和手柄设置。PS5 Pro 继承高全局光照和高光追太阳阴影，限制 BVH 与局部光追阴影，未集成 PSSR。
- F10 画面与进阶页显示可确认的默认档位。常用项、专家模式、搜索和仅看修改项共用同一份设置。画质优化支持 0–10 级预览、自动建议和保存前撤销。自动建议考虑最近的显存预算和输出设置。
- 新增 GPU 池自适应、独立禁用光追反射、光照、阴影，以及太阳阴影增强。五项均默认关闭，重启游戏生效。显存紧张时保持太阳阴影增强关闭。参见[画质与内存说明](Cinder/docs/waves-15-20.md)。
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
- 启动器 UI 与配置：新增「Wave 5 增强」滚动面板（覆盖全部 24 项生效开关、FSR4 目录浏览、大页授权、Doctor / GPU 报告 / 存档校验弹窗）、预设撤销 / 显存降档 / TOML 导入导出、RDNA 4 `ps5pro_experimental` 阴影保护与中英双语翻译；`F10SettingsCatalog.cs` 预设默认改为自动超分并扩充 PS5 Pro 档位；`Cinder/options.ini` 在发行包初始化时与 `options.example.ini` 同步。日用配置保留个人设置，旧版缺键由启动脚本补入默认值。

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
