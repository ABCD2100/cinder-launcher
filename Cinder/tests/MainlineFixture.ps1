# Build a self-contained mock of the installed release. Keep the real commit,
# BUILD layout and slot declarations, replacing only the mock runtime's hashes.
param([Parameter(Mandatory=$true)][string]$Bin)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$homeDir = Split-Path -Parent $Bin
$temp = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\') + '\'
if (![IO.Path]::GetFullPath($homeDir).StartsWith($temp, [StringComparison]::OrdinalIgnoreCase) -or
    (Test-Path -LiteralPath (Join-Path $homeDir 'BUILD.txt'))) {
    throw 'Only a fresh temporary stub directory is allowed.'
}
$runtimeHash = (Get-FileHash -LiteralPath (Join-Path $Bin 'cinder.exe')).Hash.ToLowerInvariant()
$build = Join-Path $homeDir 'BUILD.txt'
$meta = Get-Content -LiteralPath (Join-Path $repo 'BUILD.txt') -Raw -Encoding UTF8
$meta = $meta -creplace '(?m)^cinder\.exe SHA-256: [a-f0-9]{64}(?=\r?$)', "cinder.exe SHA-256: $runtimeHash"
[IO.File]::WriteAllText($build, $meta)
$package = New-Item -ItemType Directory -Path (Join-Path $homeDir 'package')
$manifest = Join-Path $package.FullName 'hashes.json'
$pair = @{ runtime=$runtimeHash; build=(Get-FileHash -LiteralPath $build).Hash.ToLowerInvariant() }
[IO.File]::WriteAllText($manifest, (@{ next=$pair } | ConvertTo-Json))
$hash = (Get-FileHash -LiteralPath $manifest).Hash.ToLowerInvariant()
$slot = Get-Content -LiteralPath (Join-Path $repo 'slot.py') -Raw -Encoding UTF8
$slot = $slot -creplace '(?m)^MANIFEST_SHA = "[a-f0-9]{64}"(?=\r?$)', ('MANIFEST_SHA = "' + $hash + '"')
[IO.File]::WriteAllText((Join-Path $homeDir 'slot.py'), $slot)
