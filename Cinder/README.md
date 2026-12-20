# Cinder v1.0.0 运行目录

使用上一级的 `CinderLauncher.exe`。参阅[使用说明](../README.md)、[依赖准备](../DEPENDENCIES.md)、[变更记录](../CHANGELOG.md)、[第三方许可](../THIRD_PARTY.md)和[运行层源码说明](src/README.md)。

- `bin/launch.ps1` 读取 `slot.py` 锁定的版本和摘要，按 `package/hashes.json` 校验 `BUILD.txt` 与 `bin/cinder.exe`。校验失败时请检查来源及文件是否完整。
- `options.example.ini` 是启动参数模板。`options.ini`、`controls.ini`、`game-dir.txt`、`user.env`、`user.ps1` 和上一级的 `launcher-settings.xml` 由本机管理。游戏内设置与存档位于 `data/`，日志位于 `logs/`。
- `seed.json` 和 `isolated/` 只供离线校验使用。`qa/` 和 `isolated/cache/pipelines/` 在首次解压时为空。保留这两个目录。
- 运行层、着色器和 DLL 须作为同一套经过校验的文件使用。重新构建或验证时，请按根目录说明操作。部分开发测试需要本地历史样本，分发目录不提供这些样本。
