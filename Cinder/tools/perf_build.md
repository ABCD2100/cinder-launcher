# Cinder 可选性能构建

在 `Cinder` 目录运行，使用 Python 3.11+、现有 `tools/build.py` 的 VS 环境和 Rust `+stable`。只构建 Windows x64 的 `cinder.exe`，不部署。新工具默认选 `fat` 和 `x86-64-v3`，现有 release 仍为 Thin LTO。v3 要求目标 CPU 支持该指令集，`native` 仅供构建机自用。这里的 CPU 和 LTO 选项针对 Rust 代码。

```powershell
python tools/perf_build.py build --profile fat --cpu x86-64-v3
python tools/stage_fat.py
python tools/perf_build.py build --profile release --cpu native
```

在已部署同一份源码的工作区中，第二条命令将默认会话的 Fat 产物登记到独立跑分目录，供「系统体检 → 基准测试 → Fat LTO」选择。仅部署新版并不会自动更新实验版本。第三条命令是单独的 native 构建示例。

## 插桩 PGO

每轮使用新的 `--session`。所有阶段保持源码、工具链、CPU、profile 和会话名一致。合并需要匹配 stable 的 `llvm-profdata.exe`，可使用该工具链的 `llvm-tools-preview` 组件，或在 `merge` 后加 `--llvm-profdata <完整路径>`。工具不会自动安装组件。

```powershell
$opts = @('--cpu', 'x86-64-v3', '--profile', 'fat', '--session', 'test01')
python tools/perf_build.py generate @opts
python tools/perf_build.py sample @opts --input 'D:\path to shader inputs'
python tools/perf_build.py merge @opts
python tools/perf_build.py use @opts
```

将示例路径换为本地可供 `translate` 读取的代表性着色器文件或目录。可重复 `sample`，每次成功退出且有非空输出才收录。此步骤只训练离线翻译，不能据此判断游戏帧时间。要纳入其他已授权负载，可用本轮 `generate` 产物另行采集，将同一插桩版本正常退出产生的非空 `.profraw` 放入本轮 `raw` 目录。采集结束后再合并，样本变化后须重新合并。

每步成功打印产物路径。目录为 `src/target/perf/<cpu>/<profile>/run-<session>/`，其下 `build`、`generate`、`use` 分开输出；最终 PGO 产物是 `use/x86_64-pc-windows-msvc/<profile>/cinder.exe`。现有构建脚本仍共用 `src/target/shader-replace`，请串行构建。

## 运行时大页

只给 Cinder 子进程设置 `CINDER_LARGE_PAGES=1`。未设、`0` 和其他值均关闭。仅首次创建原始地址目录的 CPU 副本编号表时尝试一次，当前 4 MiB。Wine、页大小不匹配、权限不足或分配失败时使用原零初始化 Vec。不修改系统权限、游戏内存、GPU 映射或全局分配器。

启用请求可从 info 日志中的 `copy numbers: using large pages` 或 `copy numbers: falling back to ordinary pages` 区分结果。未触发该表时没有这两条记录。保持默认关闭，按同负载的帧时间 p99 和内存占用评估收益，无收益则移除实验开关。

## 回归

`python -B -m unittest tests.test_perf_build -v` 模拟外部命令。Rust 的 `memory::tests::copy_numbers_` 测试覆盖开关、失败回退和映射读写，映射测试使用普通页，无需大页权限。真实大页成功路径和性能需单独验证。
