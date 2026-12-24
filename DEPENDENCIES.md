# Windows x64 运行依赖

**简体中文** · [English](DEPENDENCIES.en.md)

Windows x64 发行包提供启动器、运行层及 7 个配套 DLL。下列 **8 个 DLL 需单独准备**。即使关闭帧生成，也要满足整包校验。已经具备全部文件时，无需再次下载。

## 检查、下载或离线导入

用 Windows PowerShell 5.1 打开包含 `CinderLauncher.exe` 的目录。先阅读[第三方条款](THIRD_PARTY.md)，确认自己有权使用这些组件。使用前请退出启动器和游戏。

```powershell
# 只检查，不联网、不写文件
.\Setup-Dependencies.ps1

# 从厂商官方源获取缺少的组件
.\Setup-Dependencies.ps1 -Download

# 或者从自己准备好的目录离线导入
.\Setup-Dependencies.ps1 -Source 'D:\Cinder Dependencies'
```

两种导入方式任选一种。脚本在临时目录中读取厂商程序包，不执行安装器，不安装系统组件，不需要管理员权限。下载模式需要 Windows 自带的 `tar.exe`。脚本不会替用户接受协议，也不会改写原校验清单。

## 固定版本与相对路径

离线目录以表中的布局存放文件，目录中无需再套一层 `Cinder/bin`。导入后目标均相对于 `Cinder/bin/`。单个 DLL 的 SHA-256 见[依赖清单](external-dlls.json)。

| 组件和官方来源 | 输入目录 | 文件 |
|---|---|---|
| [DirectX 12 Agility SDK 1.620.2](https://www.nuget.org/packages/Microsoft.Direct3D.D3D12/1.620.2) | `D3D12/` | `D3D12Core.dll`、`d3d12SDKLayers.dll` |
| [NVIDIA DLSS 310.9.16](https://github.com/NVIDIA/DLSS/tree/9981c6350dc58c0ce21f024fd65e31e851c31689/lib/Windows_x86_64/rel) | `dlss/` | `nvngx_dlss.dll`、`nvngx_dlssd.dll`、`nvngx_dlssg.dll` |
| [Visual C++ 14.50.35719.0 x64](https://github.com/microsoft/winget-pkgs/blob/master/manifests/m/Microsoft/VCRedist/2015%2B/x64/14.50.35719.0/Microsoft.VCRedist.2015%2B.x64.installer.yaml) | 输入目录顶层 | `msvcp140.dll`、`vcruntime140.dll`、`vcruntime140_1.dll` |

## 检查失败时

- **Missing dependencies** 表示仍有缺件。检查路径、文件名和下载连接。
- **Dependency digest mismatch** 表示已有文件或输入文件与锁定版本不同。脚本会停止并保留已有文件。请核对版本，必要时在新解压目录重新准备。
- **Wrong dependency manifest** 表示清单与脚本不匹配。请使用同一版本的脚本和清单，勿手动改写摘要。
- 组件损坏、被占用、无目录写权限或网络中断时，排除故障后可重复执行。已有合格文件会被保留。下载失败时也可使用离线方式。
- 成功通过脚本检查仅表示这 8 个文件匹配。维护者还需按 [构建说明](README.md#从源码构建) 完成正式包校验。

## 可选图形组件

Intel XeSS-SR 使用 [XeSS SDK 3.0.2](https://github.com/intel/xess/tree/v3.0.2) 的 `bin/libxess.dll`。用 `.\Setup-Dependencies.ps1 -XeSS -Download` 获取并校验。也可用 `-XeSS -Source` 从本地目录顶层导入，或用 `-XeSS` 只检查。脚本使用固定 SHA-256，不覆盖已有的不同版本。已有的 XeSS-FG 和 XeLL 无需替换。

AMD 神经渲染默认关闭。需 RDNA 3/4、FSR 或 XeSS、`Cinder/bin/nr/vodka_nr.dll`（ABI 3）及 `nr/dlssnr-amd/` 下的 `CC_SMALL_FP8.bin` 或 `CC_SILVER_AARDWOLD.bin`。自行准备有权使用的模型。文件检查仅验证存在且非空，运行时验证接口与模型。可在 `Cinder/user.env` 使用 `CINDER_XESS_PATH` 或 `CINDER_NR_PATH` 指定目录。
