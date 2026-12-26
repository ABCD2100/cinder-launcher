# 远灯 TextureCubeArray 审计简报

**结论**　Cinder 已有六处远灯采样修正。本批修复了同一描述符兼作数值时的翻译越界。尚无运行证据表明这六个实际程序触发了越界，也无法据此判定远处窗灯闪烁已消失。

## 来源与适用范围

[LMB #248](https://github.com/larp-more-better/larp-more-better/issues/248) 记录远处楼窗闪烁。[v0.8.0 发布说明](https://github.com/larp-more-better/larp-more-better/releases/tag/v0.8.0) 将 #248 和 #129 关联到远灯立方体数组。[LMB 的程序表](https://github.com/larp-more-better/larp-more-better/blob/v0.8.0/crates/larp-shader/src/emit/by_hash/cube_arrays.rs) 涵盖点光与胶囊光的表面、雾中、水下六个像素程序。

本地 [程序表](src/emit/by_hash/cube_arrays.rs) 的六组哈希和字节偏移与 [VODKA v0.9.0-rc.3](https://github.com/skuza-oss/vodka/blob/v0.9.0-rc.3/crates/larp-shader/src/emit/by_hash/cube_arrays.rs) 一致。保留哈希、偏移、维度 5 和 `image_sample_lz` 四重条件，避免误改同程序的普通数组采样。仓库 [替换目录](../../shaders/replace) 中无对应哈希，现有体积光的 gobo、投影立方体和阴影二维数组保持原样。

## 代码路径与修复

- [翻译器](src/emit/lower.rs) 的 `array_kind` 在目标处选择 DXIL kind 9。 `cube_direction` 将 `face + 8 * profile` 拆成方向和第四坐标，采样与尺寸查询使用相同的类型选择。
- 如果标量加载的描述符还被当作数值读取，`descriptor_data` 原先用 9 索引长度为 8 的表。改为显式映射，按 [AMD 资源类型](https://codebrowser.dev/linux/linux/drivers/gpu/drm/amd/include/asic_reg/gca/gfx_7_2_enum.h.html#1948) 为第 3 号 DWORD 写入 `SQ_RSRC_IMG_CUBE`（0xB），普通二维数组保留 0xD。未知类型返回翻译错误。
- 用户数据仍由 `listed` 和 `note_slot` 登记已有表项。[GPU 描述符](../cinder-gpu/src/descriptor.rs) 为 SRV 维度 10 保留至第 8 号 DWORD。[主机视图](../cinder-gpu/src/descriptor/host.rs) 的 `srv_desc` 保留维度及联合体，`null_like_desc` 保留立方体数组形状。`in_texture` 对维度 10 没有专门的 mip 和面范围检查，本批未改该路径，也没有越界视图的现场证据。

## 集成与验收

无需新增接口、UI 或配置。沿用默认开启的 `CINDER_CUBE_ARRAYS`，设为 `0` 可对照整个既有远灯规则。该开关不能单独隔离本批描述符修复。[sources()](src/lib.rs) 已包含 `emit/lower.rs`，按项目规则归入 Cache: FULL。

集成时在 Cinder/src 运行 `cargo test -p cinder-shader --lib cube_array`。新增合成程序同时采样和读取描述符，覆盖常规、紧凑、紧凑加表字三种布局，以及偏移和操作码不匹配。此批仅做静态检查，未运行 Cargo、DXIL 验证器或游戏。视觉验收需在相同夜间路线连续观察远近切换，分别记录地面灯斑、雾中光照和建筑窗灯，分开核对 wave32 与 wave64。
