# Run in a fresh Windows PowerShell process. Never pass the daily data directory to a child.
param(
    [ValidateSet('candidate','control','fat')][string]$Build = 'candidate',
    [ValidateSet('cold','warm')][string]$Phase = 'cold',
    [ValidateSet('drive','lights','hud','virage-reference')][string]$Scene = 'drive',
    [switch]$SeriesS
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
. (Join-Path $PSScriptRoot 'BenchmarkReport.ps1')
$results = Join-Path $root 'runs\benchmarks'
$source = $root
if ($Build -eq 'control') { $source = Join-Path $root 'isolated\benchmark-control-f6abbaab' }
function Assert-Directory([string]$path) {
    $item = Get-Item -LiteralPath $path -Force
    if (!$item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Expected a local directory without redirection: $path"
    }
}
function Get-Digest([string]$path) {
    (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant()
}
function Invoke-Virage([string]$work,[string]$gamePath) {
    # Local opt-in only. Validate the complete archive before extracting to an empty directory.
    $zip = Join-Path $root 'tools\virage-v0.7.3.post1-win-x64.zip'
    $pin = '6cf62eefc08fa4f4b754e2d645f490c2cffeb32c93f35244c0749e9d197d1423'
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $copy = Join-Path $work 'virage.zip'
    [IO.File]::Copy($zip,$copy)
    if ((Get-Digest $copy) -ne $pin) { throw 'VIrage 0.7.3.post1 SHA-256 mismatch' }
    $package = Join-Path $work 'virage'
    [IO.Compression.ZipFile]::ExtractToDirectory($copy,$package)
    $tool = @(Get-ChildItem -LiteralPath $package -Recurse -File -Filter 'virage.exe')
    if ($tool.Count -ne 1) { throw 'Expected exactly one virage.exe' }
    Push-Location -LiteralPath $tool[0].DirectoryName
    try {
        & $tool[0].FullName --track virage-reference --executable (Join-Path $work 'bin\cinder.exe') --game $gamePath *> (Join-Path $work 'virage.log')
        if ($LASTEXITCODE -ne 0) { throw "VIrage failed ($LASTEXITCODE). See $work\virage.log" }
    } finally { Pop-Location }
}
if (Get-Process -Name cinder -ErrorAction SilentlyContinue) { throw 'Close Cinder before benchmarking.' }
foreach ($key in @(Get-ChildItem Env: | Where-Object { $_.Name -match '^(CINDER_|NEXT_|LARP_)' })) {
    [Environment]::SetEnvironmentVariable($key.Name,$null,'Process')
}
foreach ($folder in (Join-Path $root 'runs'),$results) {
    [void][IO.Directory]::CreateDirectory($folder)
    Assert-Directory $folder
}
$dailyHash = Get-Digest (Join-Path $root 'bin\cinder.exe')
if ($Build -eq 'fat') {
    $source = Join-Path $root "isolated\benchmark-fat\$dailyHash"
    $staged = [IO.File]::ReadAllText((Join-Path $source 'package\hashes.json')) | ConvertFrom-Json
    $daily = [IO.File]::ReadAllText((Join-Path $root 'package\hashes.json')) | ConvertFrom-Json
    if ($staged.daily -ne $dailyHash -or $staged.'shader-replace' -ne $daily.'shader-replace') { throw 'Rebuild the Fat LTO slot.' }
}
$runtimeHash = Get-Digest (Join-Path $source 'bin\cinder.exe')
if ($Build -eq 'control' -and $runtimeHash -ne 'f6abbaabae46087739f8a25aac4fd56f806a78f516d79e2985da227818242e9c') {
    throw 'The original control build has changed.'
}
$game = ([IO.File]::ReadAllLines((Join-Path $root 'game-dir.txt'))[0]).Trim()
if (![IO.Path]::IsPathRooted($game)) { $game = Join-Path $root $game }
$title = Join-Path $game 'game_scarlett_master.exe'
if (!(Test-Path -LiteralPath $title -PathType Leaf)) { throw 'Select and save a game directory first.' }
if ($Scene -eq 'virage-reference' -and $SeriesS) { throw 'VIrage reference requires Series X.' }
$files = @('options.ini','controls.ini','data\7952987A\settings.ini')
$hashes = foreach ($rel in $files) {
    $file = Join-Path $root $rel
    if (Test-Path -LiteralPath $file -PathType Leaf) { Get-Digest $file } else { '-' }
}
$settingsId = "$SeriesS/" + ($hashes -join '/')
if ($Phase -eq 'cold') {
    $pairDir = Join-Path $results ('pair-' + [guid]::NewGuid().ToString('N'))
    [void](New-Item -ItemType Directory -Path $pairDir)
} else {
    $pairDir = $null
    foreach ($item in (Get-ChildItem -LiteralPath $results -Directory | Sort-Object CreationTimeUtc -Descending)) {
        if ($item.Name -notmatch '^pair-[a-f0-9]{32}$') { continue }
        Assert-Directory $item.FullName
        $cold = Join-Path $item.FullName 'cold\result.json'
        if (!(Test-Path -LiteralPath $cold) -or (Test-Path -LiteralPath (Join-Path $item.FullName 'warm'))) { continue }
        $prev = [IO.File]::ReadAllText($cold) | ConvertFrom-Json
        if ($prev.Build -eq $Build -and $prev.Runtime -eq $runtimeHash -and $prev.Config -eq $settingsId -and
            $prev.Scene -eq $Scene -and $prev.Valid -and $prev.Game -eq (Get-Digest $title)) {
            $pairDir = $item.FullName
            break
        }
    }
    if (!$pairDir) { throw 'Run a valid cold pass with the same build, game, scene and saved settings first.' }
    $cache = Join-Path $pairDir 'cache'
    Assert-Directory $cache
    if (!(Get-ChildItem -LiteralPath $cache -Force | Select-Object -First 1)) { throw 'No warm cache.' }
}
$run = Join-Path $pairDir $Phase
[void](New-Item -ItemType Directory -Path $run)
[void][IO.Directory]::CreateDirectory((Join-Path $run 'data\7952987A'))
[void][IO.Directory]::CreateDirectory((Join-Path $run 'package'))
foreach ($rel in 'slot.py','BUILD.txt','package\hashes.json') {
    [IO.File]::Copy((Join-Path $source $rel),(Join-Path $run $rel))
}
# Copy the runtime, SDKs and replacement package. No user overrides, saves or logs.
$bin = Join-Path $source 'bin'
if ($Build -eq 'fat') { $bin = Join-Path $root 'bin' }
foreach ($entry in (Get-ChildItem -LiteralPath $bin -Recurse -File)) {
    $rel = $entry.FullName.Substring($bin.Length+1)
    if ($rel -ne 'cinder.exe' -and $entry.Extension -notin '.dll','.ini','.dxil','.views','.interface') { continue }
    $dest = Join-Path $run "bin\$rel"
    [void][IO.Directory]::CreateDirectory((Split-Path -Parent $dest))
    if ($rel -eq 'cinder.exe') { [IO.File]::Copy((Join-Path $source 'bin\cinder.exe'),$dest) }
    else { [IO.File]::Copy($entry.FullName,$dest) }
}
$scriptPath = Join-Path $run 'bin\launch.ps1'
[IO.File]::Copy((Join-Path $root 'bin\launch.ps1'),$scriptPath)
[IO.File]::WriteAllText((Join-Path $run 'game-dir.txt'),$game)
for ($i=0;$i -lt $files.Length;$i++) {
    if ($hashes[$i] -eq '-') { continue }
    $dest = Join-Path $run $files[$i]
    [IO.File]::Copy((Join-Path $root $files[$i]),$dest)
    if ((Get-Digest $dest) -ne $hashes[$i]) { throw 'Configuration changed while copying.' }
}
$gameHash = Get-Digest $title
Set-Location -LiteralPath $run
if ($Scene -eq 'virage-reference') {
    & $scriptPath -Benchmark -PrepareBenchmark
    Invoke-Virage $run $title
    $report = [pscustomobject]@{ Valid=$true; ExitCode=0; Provider='VIrage'; Output='virage' }
} else {
    & $scriptPath -Benchmark -SeriesS:$SeriesS
    $exit = $LASTEXITCODE
    $report = Get-BenchmarkReport (Join-Path $run 'logs\play.log')
    if ($exit -ne 0) { $report.Valid = $false }
}
$meta = [ordered]@{
    UTC=[datetime]::UtcNow.ToString('o'); Build=$Build; Phase=$Phase; Scene=$Scene
    Pair=(Split-Path $pairDir -Leaf); Runtime=$runtimeHash; Game=$gameHash; Config=$settingsId; Daily=$dailyHash
}
foreach ($prop in $report.PSObject.Properties) { $meta[$prop.Name] = $prop.Value }
[IO.File]::WriteAllText((Join-Path $run 'result.json'),($meta | ConvertTo-Json -Depth 4))
$rows = foreach ($file in (Get-ChildItem -Path "$results\pair-*\*\result.json" -File)) {
    [IO.File]::ReadAllText($file.FullName) | ConvertFrom-Json
}
$rows = @($rows | Sort-Object UTC)
foreach ($row in $rows) {
    if (!$row.Valid -or $row.Build -eq 'control' -or !$row.FPS) { continue }
    $reference = if ($row.Build -eq 'fat') { 'candidate' } else { 'control' }
    $baseline = $rows | Where-Object {
        $_.Build -eq $reference -and $_.Valid -and $_.FPS -gt 0 -and $_.Phase -eq $row.Phase -and
        ($row.Build -ne 'fat' -or $_.Runtime -eq $row.Daily) -and
        $_.Game -eq $row.Game -and $_.Config -eq $row.Config -and $_.Scene -eq $row.Scene -and
        $_.GPU -and $_.GPU -eq $row.GPU -and $_.CPU -and $_.CPU -eq $row.CPU
    } | Select-Object -Last 1
    if ($baseline) {
        $row | Add-Member -NotePropertyName ControlPair -NotePropertyValue $baseline.Pair
        $row | Add-Member -NotePropertyName FpsDeltaPct -NotePropertyValue ([math]::Round(100 * ($row.FPS / $baseline.FPS - 1),2))
        $row | Add-Member -NotePropertyName P99DeltaMs -NotePropertyValue ([math]::Round($row.P99ms - $baseline.P99ms,3))
    }
}
$rows | Select-Object UTC,Build,Phase,Scene,Pair,Valid,Frames,Seconds,FPS,Low1,Low01,P99ms,PeakVramMB,MenuDriverMs,HitPct,DeviceRemoved,ExitCode,ChangedInMenu,CPU,GPU,Runtime,Game,Config,ControlPair,FpsDeltaPct,P99DeltaMs |
    Export-Csv -LiteralPath (Join-Path $results 'summary.csv') -NoTypeInformation -Encoding UTF8
$brief = "$Build / $Phase / $Scene"
if ($Scene -eq 'virage-reference') { $brief += "   VIrage: $($meta.Pair)\$Phase\virage" }
else {
    $brief += "   Valid=$($report.Valid)   Frames=$($report.Frames)" + [Environment]::NewLine
    $brief += "FPS $($report.FPS)   1% $($report.Low1)   0.1% $($report.Low01)   P99 $($report.P99ms) ms" + [Environment]::NewLine
    $brief += "VRAM $($report.PeakVramMB) MB   Cache $($report.HitPct)%   Menu $($report.MenuDriverMs) ms"
}
[IO.File]::WriteAllText((Join-Path $results 'latest.txt'),$brief)
if (!$report.Valid) { throw "Invalid run. Check $run\result.json and logs (exit, GPU error, changed settings or insufficient gameplay)." }
