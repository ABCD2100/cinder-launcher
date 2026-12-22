# 变更记录

**简体中文** · [English](CHANGELOG.en.md)

## 未发布（PR #3 · P2 Wave 4 着色器与缓存升级）

> **着色器缓存影响：`FULL`（触发一次性着色器与管线冷编译；Windows 宿主需用 `dxc.exe` 重编译 16 份已修改的 `.compute.hlsl` 替换着色器为 `.dxil`）**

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
