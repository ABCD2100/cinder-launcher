# Windows PowerShell 5.1 / PowerShell 7, Windows x64. Default action is read-only.
[CmdletBinding(DefaultParameterSetName='Verify')]
param(
    [Parameter(Mandatory,ParameterSetName='Offline')][string]$Source,
    [Parameter(Mandatory,ParameterSetName='Online')][switch]$Download,
    [switch]$XeSS
)
$ErrorActionPreference = 'Stop'
$bin = Join-Path $PSScriptRoot 'Cinder\bin'
$manifest = Join-Path $PSScriptRoot 'external-dlls.json'
$expectedManifest = '4D3BFB0D478DF4FBC3631EFADFA14EF2173D1D343D3F9E977435EB4DCB453CEC'

function Assert-PlainItem([string]$Path, [bool]$Directory) {
    $item = Get-Item -LiteralPath $Path -Force
    if ($item.PSIsContainer -ne $Directory -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Expected a regular file or directory without redirection: $Path"
    }
}
function Assert-Dependency([string]$Path, [string]$Expected) {
    if (!(Test-Path -LiteralPath $Path -PathType Leaf)) { throw "Missing dependency: $Path" }
    Assert-PlainItem $Path $false
    if ((Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash -ne $Expected) {
        throw ('Dependency digest mismatch: ' + (Split-Path $Path -Leaf))
    }
}
function Receive-PinnedFile([string]$Url, [string]$Path, [string]$Digest) {
    Write-Output ('Fetching ' + (Split-Path $Path -Leaf))
    $ProgressPreference = 'SilentlyContinue'
    Invoke-WebRequest -UseBasicParsing -Uri $Url -OutFile $Path -TimeoutSec 180
    Assert-Dependency $Path $Digest
}
function Expand-Agility([string]$Dir) {
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $package = Join-Path $Dir 'agility.nupkg'
    Receive-PinnedFile 'https://api.nuget.org/v3-flatcontainer/microsoft.direct3d.d3d12/1.620.2/microsoft.direct3d.d3d12.1.620.2.nupkg' $package '70489669C2BBEAF318B62D72B0AC3E753D521387BFC848C9763791C4E920BFCC'
    $archive = [IO.Compression.ZipFile]::OpenRead($package)
    try {
        foreach ($name in 'D3D12Core.dll','d3d12SDKLayers.dll') {
            $entry = $archive.GetEntry("build/native/bin/x64/$name")
            [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, (Join-Path $Dir "D3D12\$name"))
        }
    } finally { $archive.Dispose() }
}
function Expand-VisualCpp([string]$Dir) {
    # The pinned 14.50.35719.0 x64 package contains an attached cabinet.
    # Its Burn manifest maps the AMD64 Minimum CRT cabinet to a4.
    # Never execute the installer or use these offsets on any other build.
    $digest = '8995548DFFFCDE7C49987029C764355612BA6850EE09A7B6F0FDDC85BDC5C280'
    $package = Join-Path $Dir 'VC_redist.x64.exe'
    Receive-PinnedFile "https://download.visualstudio.microsoft.com/download/pr/6f02464a-5e9b-486d-a506-c99a17db9a83/$digest/VC_redist.x64.exe" $package $digest
    $payload = Join-Path $Dir 'payload.cab'
    $inputFile = [IO.File]::OpenRead($package)
    try {
        $inputFile.Position = 630176
        $bytes = [IO.BinaryReader]::new($inputFile).ReadBytes(17918388)
        if ($bytes.Length -ne 17918388) { throw 'Incomplete VC runtime archive' }
        [IO.File]::WriteAllBytes($payload, $bytes)
    } finally { $inputFile.Dispose() }
    $tar = Join-Path $env:SystemRoot 'System32\tar.exe'
    & $tar -xf $payload -C $Dir a4
    if ($LASTEXITCODE) { throw 'Could not read the Minimum x64 cabinet. Use -Source.' }
    $names = 'msvcp140.dll','vcruntime140.dll','vcruntime140_1.dll'
    $members = foreach ($name in $names) { $name + '_amd64' }
    & $tar -xf (Join-Path $Dir 'a4') -C $Dir @members
    if ($LASTEXITCODE) { throw 'Could not unpack the Minimum x64 cabinet. Use -Source.' }
    foreach ($name in $names) {
        [IO.File]::Move((Join-Path $Dir ($name + '_amd64')), (Join-Path $Dir $name))
    }
}

Assert-PlainItem (Join-Path $PSScriptRoot 'Cinder') $true
Assert-PlainItem $bin $true
Assert-PlainItem $manifest $false
if ((Get-FileHash -LiteralPath $manifest -Algorithm SHA256).Hash -ne $expectedManifest) {
    throw 'Wrong dependency manifest.'
}
$entries = (Get-Content -LiteralPath $manifest -Raw | ConvertFrom-Json).PSObject.Properties
if ($XeSS) {
    # Optional Intel XeSS-SR, matching the SDK used for the bundled FG and XeLL libraries.
    $entries = @($entries) + [pscustomobject]@{
        Name = 'libxess.dll'
        Value = '251659DD84A3E84DE67C886A4186E01F3ECA49B00641906FE38BB6B807E5D5B7'
    }
}
$verified = if ($XeSS) { 'Verified 8 external DLLs and Intel XeSS-SR.' } else { 'Verified 8 external DLLs.' }
$missing = @(foreach ($entry in $entries) {
    $target = Join-Path $bin $entry.Name
    $folder = Split-Path -Parent $target
    if (Test-Path -LiteralPath $folder) { Assert-PlainItem $folder $true }
    if (Test-Path -LiteralPath $target) { Assert-Dependency $target $entry.Value }
    else { $entry }
})
if (!$missing.Count) { Write-Output "$verified No changes needed."; return }
if (!$Download -and !$Source) {
    throw ('Missing dependencies: ' + ($missing.Name -join ', ') + '. See DEPENDENCIES.md.')
}

$work = $null
try {
    if ($Download) {
        $tempRoot = [IO.Path]::GetFullPath([IO.Path]::GetTempPath())
        $tmp = Join-Path $tempRoot ('cinder-deps-' + [guid]::NewGuid().ToString('N'))
        $work = (New-Item -Path $tmp -ItemType Directory).FullName
        $inputRoot = $work
        if ($missing.Name -like 'D3D12/*') {
            [void][IO.Directory]::CreateDirectory((Join-Path $work 'D3D12'))
            Expand-Agility $work
        }
        if ($missing.Name -match '^(msvcp|vcruntime)') { Expand-VisualCpp $work }
        $base = 'https://raw.githubusercontent.com/NVIDIA/DLSS/9981c6350dc58c0ce21f024fd65e31e851c31689/lib/Windows_x86_64/rel'
        foreach ($entry in $missing) {
            if ($entry.Name -eq 'libxess.dll') {
                Receive-PinnedFile 'https://raw.githubusercontent.com/intel/xess/v3.0.2/bin/libxess.dll' (Join-Path $work $entry.Name) $entry.Value
                continue
            }
            if ($entry.Name -notlike 'dlss/*') { continue }
            [void][IO.Directory]::CreateDirectory((Join-Path $work 'dlss'))
            $file = Split-Path $entry.Name -Leaf
            Receive-PinnedFile "$base/$file" (Join-Path $work $entry.Name) $entry.Value
        }
    } else {
        $inputRoot = (Resolve-Path -LiteralPath $Source).ProviderPath
        Assert-PlainItem $inputRoot $true
    }
    # Validate all inputs before writing anything into the runtime directory.
    foreach ($entry in $missing) {
        $file = Join-Path $inputRoot $entry.Name
        Assert-PlainItem (Split-Path -Parent $file) $true
        Assert-Dependency $file $entry.Value
    }
    foreach ($entry in $missing) {
        $target = Join-Path $bin $entry.Name
        $folder = Split-Path -Parent $target
        [void][IO.Directory]::CreateDirectory($folder)
        Assert-PlainItem $folder $true
        $temporary = Join-Path $folder ([IO.Path]::GetRandomFileName())
        [IO.File]::Copy((Join-Path $inputRoot $entry.Name), $temporary, $false)
        try {
            Assert-Dependency $temporary $entry.Value
            [IO.File]::Move($temporary, $target)
        } finally { if ([IO.File]::Exists($temporary)) { [IO.File]::Delete($temporary) } }
    }
    foreach ($entry in $entries) { Assert-Dependency (Join-Path $bin $entry.Name) $entry.Value }
    Write-Output $verified
} finally {
    if ($work -and $work -eq $tmp -and (Resolve-Path -LiteralPath $work).ProviderPath -eq $tmp) {
        Assert-PlainItem $work $true
        Remove-Item -LiteralPath $work -Recurse -Force
    }
}
