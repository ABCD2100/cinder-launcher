# Windows x64 runtime dependencies

[简体中文](DEPENDENCIES.md) · **English** · [English README](README.en.md)

The Windows x64 release includes the launcher, the runtime, and seven DLLs. **Eight more DLLs are required** for the package to pass verification, even when frame generation is off. If all eight already pass the check, you can skip the download.

## Check your files

Close Cinder Launcher and the game. Review the [third-party terms](THIRD_PARTY.en.md) and confirm that you have permission to use the components. Open Windows PowerShell 5.1 in the folder containing `CinderLauncher.exe` and run the following command. It checks local files without writing to disk or connecting to the internet.

```powershell
.\Setup-Dependencies.ps1
```

If any files are missing, choose one of the two methods below. The script reads vendor packages in a temporary directory. It requires no administrator privileges and does not run installers, install system components, accept agreements on your behalf, or change the verification manifest.

### Download from official sources

This method uses the `tar.exe` utility included with Windows to prepare missing files.

```powershell
.\Setup-Dependencies.ps1 -Download
```

### Import local files

Arrange your files as shown in the table below. Replace the example path with your source folder.

```powershell
.\Setup-Dependencies.ps1 -Source 'D:\Cinder Dependencies'
```

## Versions and folder layout

The folder you pass to `-Source` should contain the `D3D12/` and `dlss/` subfolders alongside the three Visual C++ DLLs. Do not add an extra `Cinder/bin/` level inside that folder. The script preserves this layout under `Cinder/bin/` in the installation. The [dependency manifest](external-dlls.json) lists the expected SHA-256 hash of each DLL.

| Component and official source | Location in the source folder | Files |
|---|---|---|
| [DirectX 12 Agility SDK 1.620.2](https://www.nuget.org/packages/Microsoft.Direct3D.D3D12/1.620.2) | `D3D12/` | `D3D12Core.dll`, `d3d12SDKLayers.dll` |
| [NVIDIA DLSS 310.9.16](https://github.com/NVIDIA/DLSS/tree/9981c6350dc58c0ce21f024fd65e31e851c31689/lib/Windows_x86_64/rel) | `dlss/` | `nvngx_dlss.dll`, `nvngx_dlssd.dll`, `nvngx_dlssg.dll` |
| [Visual C++ 14.50.35719.0 x64](https://github.com/microsoft/winget-pkgs/blob/master/manifests/m/Microsoft/VCRedist/2015%2B/x64/14.50.35719.0/Microsoft.VCRedist.2015%2B.x64.installer.yaml) | Top level | `msvcp140.dll`, `vcruntime140.dll`, `vcruntime140_1.dll` |

## Troubleshooting

| Message | What to do |
|---|---|
| **Missing dependencies** | Check the folder layout, file names, and network connection if downloading. |
| **Dependency digest mismatch** | An installed file or a source file differs from the pinned version. The script stops and keeps existing files. Check the versions and, if necessary, start with a fresh extraction of the release ZIP. |
| **Wrong dependency manifest** | Use the script and manifest from the same release. Leave the recorded hashes unchanged. |

If a file is damaged or in use, the destination is read-only, or the connection drops, correct the problem and run the script again. It keeps files that already match. If a download fails, you can also import local copies.

A successful check covers only the eight external DLLs. Maintainers should also follow the [build instructions](README.en.md#build-from-source) to verify the complete package.

## Optional graphics components

Use `.\Setup-Dependencies.ps1 -XeSS -Download` to obtain the SHA-256 pinned `bin/libxess.dll` from [Intel XeSS SDK 3.0.2](https://github.com/intel/xess/tree/v3.0.2). Use `-XeSS -Source` with the DLL at the root of your local folder or `-XeSS` alone to verify files. Keep the existing XeSS-FG and XeLL files.

AMD Neural Rendering is off by default. It requires RDNA 3/4, FSR or XeSS, `Cinder/bin/nr/vodka_nr.dll` (ABI 3) and an authorized `CC_SMALL_FP8.bin` or `CC_SILVER_AARDWOLD.bin` model under `nr/dlssnr-amd/`. The launcher checks for nonempty files. The runtime validates compatibility. Set custom folders in `Cinder/user.env` using `CINDER_XESS_PATH` or `CINDER_NR_PATH`.
