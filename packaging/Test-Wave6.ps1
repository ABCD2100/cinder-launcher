# Windows offline regression suite. No launcher entry point, game, or user configuration is executed.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$out = Join-Path $root ("Cinder\src\target\wave6-ui-" + [guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Path $out
$exe = Join-Path $out 'tests.exe'
$sources = 'CinderLauncher.cs','F10SettingsCatalog.cs','LauncherI18n.cs','packaging\Wave6Tests.cs' |
    ForEach-Object { Join-Path $root $_ }
& "$env:windir\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /langversion:5 /codepage:65001 /target:exe /main:CinderLauncher.Wave6Tests /out:$exe /r:System.Xml.Linq.dll /r:System.Windows.Forms.dll /r:System.Drawing.dll @sources
if ($LASTEXITCODE) { throw 'Launcher test build failed' }
& $exe (Join-Path $root 'Cinder\options.example.ini')
if ($LASTEXITCODE) { throw 'Launcher tests failed' }

# Select offline launch script sections and supply isolated fixtures.
$source = [IO.File]::ReadAllText((Join-Path $root 'Cinder\bin\launch.ps1'))
function Get-TestSection([string]$start, [string]$stop) {
    $i = $source.IndexOf($start, [StringComparison]::Ordinal)
    $j = $source.IndexOf($stop, [StringComparison]::Ordinal)
    if ($i -lt 0 -or $j -le $i) { throw "Cannot find section $start" }
    [scriptblock]::Create($source.Substring($i, $j - $i))
}
$parser = Get-TestSection '$ini = Join-Path' 'if (-not $InputMode)'
$lighting = Get-TestSection 'if ($LightTest) {' '$env:NEXT_PSO_OBSERVE'
$savedTrace = $env:CINDER_LIGHT_TRACE
try {
    $env:CINDER_LIGHT_TRACE = $null
    $opt = @{ console_preset = 'ps5-pro' }
    $Benchmark = $Preload = $PrepareBenchmark = $false
    $LightTest = ''
    & $lighting
    if ($env:CINDER_LIGHT_TRACE) { throw 'Normal play enabled readback' }
    $LightTest = 'baseline'
    & $lighting
    if ($env:CINDER_LIGHT_TRACE -ne '1') { throw 'Explicit comparison lost readback' }
    $Benchmark = $true
    try { & $lighting; throw 'Accepted benchmark comparison' }
    catch { if ($_.Exception.Message -notlike 'LightTest requires*') { throw } }
} finally { $env:CINDER_LIGHT_TRACE = $savedTrace }
$overrides = Get-TestSection '$userEnv = Join-Path' '$userPs1 = Join-Path'
$padMode = Get-TestSection 'switch ($InputMode)' 'if ($Prompts -ne'
$sdlDir = $out
[IO.File]::WriteAllBytes((Join-Path $out 'SDL3.dll'), [byte[]]@())
foreach ($InputMode in 'auto','sdl','xbox','playstation') {
    $env:CINDER_DUALSENSE = $env:CINDER_SDL_PATH = $null
    & $padMode
    if (($InputMode -in 'auto','sdl') -ne [bool]$env:CINDER_SDL_PATH) { throw "SDL backend: $InputMode" }
    if (($InputMode -in 'sdl','xbox') -ne ($env:CINDER_DUALSENSE -eq '0')) { throw "Native HID: $InputMode" }
    if (($InputMode -eq 'playstation') -ne ($env:CINDER_DUALSENSE -eq '1')) { throw "Forced HID: $InputMode" }
}
$here = $out
$file = Join-Path $out 'options.ini'
function Test-Option([string]$line, [bool]$valid, [string]$path = '') {
    [IO.File]::WriteAllText($file, $line)
    try { . $parser }
    catch {
        if ($valid -or !$_.Exception.Message.Contains($file)) { throw }
        return
    }
    if (!$valid) { throw "Accepted invalid input: $line" }
    if ($opt.fsr_custom_path -cne $path) { throw "Path mismatch: $line" }
}
$defaults = [IO.File]::ReadAllText((Join-Path $root 'Cinder\options.example.ini'))
Test-Option $defaults $true
$keys = [regex]::Matches($defaults, '(?m)^(\w+)\s*=')
$runtimeKeys = [regex]::Matches($source.Substring($source.IndexOf('$opt = @{'), $source.IndexOf('}', $source.IndexOf('$opt = @{')) - $source.IndexOf('$opt = @{')), '(?m)^ +([a-z0-9_]+)\s*=') |
    ForEach-Object { $_.Groups[1].Value }
if (Compare-Object $runtimeKeys @($keys | ForEach-Object { $_.Groups[1].Value })) { throw 'INI and launch.ps1 key sets differ' }
if ($keys.Count -ne 135) { throw 'Unexpected INI key count' }
foreach ($key in $keys) {
    $name = $key.Groups[1].Value
    Test-Option "$name =" ($name -eq 'fsr_custom_path')
}
$sample = 'D:\中文目录\Custom #1;A'
Test-Option "fsr_custom_path = $sample" $true $sample
Test-Option ('fsr_custom_path = "' + $sample + '" ; explanation') $true $sample
Test-Option 'fsr_custom_path = "incomplete' $false
Test-Option 'fsr_custom_path = "x"garbage' $false
foreach ($number in 'NaN','Infinity','-Infinity','0,75','1e10000') {
    Test-Option "nr_scale = $number" $false
}
Test-Option 'nr_scale = 0.75' $true
foreach ($name in 'retail_guards','no_mods','pad_awake','key_pedals','sparse_retain','async_log','drop_pause','cable_aa') {
    Test-Option "$name = on" $true
    Test-Option "$name = off" $true
    Test-Option "$name = invalid" $false
}
foreach ($name in 'rt_reflections','rt_lighting','rt_shadows') {
    Test-Option "$name = off" $true
    Test-Option "$name = on" $false
}
Test-Option "gpu_pools = auto" $true
Test-Option "gpu_pools = 9999" $false
Test-Option "sun_atlas = on" $true
Test-Option "sun_atlas = auto" $false
$graphics = Get-TestSection "if (`$opt['gpu_pools'] -eq" "if (`$opt['cable_aa'] -eq"
foreach ($mask in 0..31) {
    $lines = @()
    $index = 0
    $expected = @{}
    foreach ($name in 'gpu_pools','rt_lighting','rt_shadows','rt_reflections','sun_atlas') {
        $enable = ($mask -band (1 -shl $index)) -ne 0
        $index++
        $flag = 'CINDER_' + $name.ToUpperInvariant()
        if ($enable) {
            $setting = if ($name -eq 'gpu_pools') { 'auto' } elseif ($name -eq 'sun_atlas') { 'on' } else { 'off' }
            $expected[$flag] = if ($setting -eq 'auto') { 'auto' } elseif ($setting -eq 'off') { '0' } else { '1' }
            $lines += "$name = $setting"
        } else { $expected[$flag] = $null }
    }
    [IO.File]::WriteAllLines($file, [string[]]$lines)
    . $parser
    $restore = @{}
    try {
        foreach ($flag in $expected.Keys) {
            $restore[$flag] = [Environment]::GetEnvironmentVariable($flag)
            [Environment]::SetEnvironmentVariable($flag,$null)
        }
        & $graphics
        foreach ($flag in $expected.Keys) {
            if ([Environment]::GetEnvironmentVariable($flag) -ne $expected[$flag]) { throw "Unexpected $flag for mask $mask" }
        }
    } finally {
        foreach ($flag in $restore.Keys) { [Environment]::SetEnvironmentVariable($flag,$restore[$flag]) }
    }
}
$retry = Get-TestSection 'if ($Recovery -and !$Preload -and !$Benchmark)' 'if ($DiagnoseGpu -and !$Preload -and !$Benchmark)'
$savedRetry = @{}
foreach ($match in [regex]::Matches($retry.ToString(), '\$env:(CINDER_[A-Z0-9_]+)')) {
    $k = $match.Groups[1].Value
    $savedRetry[$k] = [Environment]::GetEnvironmentVariable($k)
}
try {
    $env:CINDER_GPU_POOLS = 'auto'
    $env:CINDER_RT_SHADOWS = '0'
    $env:CINDER_SUN_ATLAS = '1'
    $env:CINDER_RETAIL_GUARDS = '1'
    $env:CINDER_DS_BLUETOOTH = 'speaker'
    $Preload = $Benchmark = $Recovery = $false
    & $retry
    if ($env:CINDER_RETAIL_GUARDS -ne '1') { throw 'Recovery leaked into normal play' }
    $Recovery = $true
    & $retry
    if ($env:CINDER_GPU_POOLS -ne 'off' -or $env:CINDER_RT_SHADOWS -ne '1' -or $env:CINDER_SUN_ATLAS -ne '0') { throw 'Graphics recovery overrides' }
    if ($env:CINDER_RETAIL_GUARDS -ne '0' -or $env:CINDER_DS_BLUETOOTH -ne 'off' -or $env:CINDER_NO_MODS -ne '1' -or $env:CINDER_TRAINER -ne '0') { throw 'Recovery overrides' }
} finally {
    foreach ($k in $savedRetry.Keys) { [Environment]::SetEnvironmentVariable($k, $savedRetry[$k]) }
    $Recovery = $false
}
foreach ($mode in 'auto', 'on', '1', 'haptics+speaker') {
    Test-Option "dualsense_bluetooth = $mode" $false
}
$bluetooth = Get-TestSection "if (`$opt['dualsense_bluetooth'] -ne 'off')" "if (`$opt['dualsense_triggers'] -eq 'on')"
$savedBluetooth = $env:CINDER_DS_BLUETOOTH
try {
    foreach ($line in 'dualsense_triggers = auto', 'dualsense_bluetooth = off', 'dualsense_bluetooth = HAPTICS', 'dualsense_bluetooth = speaker') {
        [IO.File]::WriteAllText($file, $line)
        . $parser
        $env:CINDER_DS_BLUETOOTH = $null
        & $bluetooth
        $expected = switch ($line) {
            'dualsense_bluetooth = HAPTICS' { 'haptics' }
            'dualsense_bluetooth = speaker' { 'speaker' }
        }
        if ($env:CINDER_DS_BLUETOOTH -cne $expected) { throw "Bluetooth environment mismatch: $line" }
    }
} finally { $env:CINDER_DS_BLUETOOTH = $savedBluetooth }
$Benchmark = $false
[IO.File]::WriteAllText((Join-Path $here 'user.env'), 'bad key=DO_NOT_ECHO')
$messages = (& $overrides 3>&1 | Out-String)
if ($messages -match 'DO_NOT_ECHO' -or $messages -notmatch 'line 1') { throw 'Bad line disclosure or missing warning' }
Write-Host 'PowerShell option validation, Bluetooth environment, quoted paths and redaction passed.'
