# Windows offline regression suite. No launcher entry point, game, or user configuration is executed.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$out = Join-Path ([IO.Path]::GetTempPath()) ("wave6-ui-" + [guid]::NewGuid().ToString('N'))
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
foreach ($InputMode in 'auto','sdl','xbox','playstation','mnk') {
    $env:CINDER_DUALSENSE = $env:CINDER_SDL_PATH = $null
    & $padMode
    if (($InputMode -in 'auto','sdl','playstation') -ne [bool]$env:CINDER_SDL_PATH) { throw "SDL backend: $InputMode" }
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
$public = @($keys | ForEach-Object { $_.Groups[1].Value })
if ($public.Count -ne 153 -or ($public | Sort-Object -Unique).Count -ne 153 -or $public -contains 'drop_pause') { throw 'Unexpected public INI keys' }
if ($runtimeKeys.Count -ne 154 -or ($runtimeKeys | Sort-Object -Unique).Count -ne 154 -or
    (Compare-Object -CaseSensitive $runtimeKeys ($public + 'drop_pause'))) { throw 'INI and launch.ps1 key sets differ' }
# Expected values come from the public INI, independently of the runtime parser.
$missing = 'gpu_pools','rt_reflections','rt_lighting','rt_shadows','sun_atlas','cable_aa',
           'sparse_retain','async_log','key_pedals','pad_awake','retail_guards','no_mods',
           'smh_opt','rdna_opt','place_values','auto_vrr','fg_cap_low_latency','external_pacing',
           'uav_clear','background_quiet','heap_not_zeroed','lighting_diag','jitter_diag',
           'fsr_disable_custom','fg_car_fix','fg_edge_fix','texevents_soft_mb','pad_disconnect',
           'pad_auto_switch','ps_mute_menu','photo_hdr_copy'
$legacy = @($defaults -split '\r?\n' | Where-Object { $_ -match '^(\w+)\s*=' -and $Matches[1] -notin $missing }) + 'drop_pause = off'
if ($legacy.Count -ne 123) { throw 'Unexpected legacy fixture key count' }
$expectedDefaults = @{drop_pause='off'}
foreach ($line in $defaults -split '\r?\n') {
    if ($line -match '^(\w+)\s*=\s*(.*)$') { $expectedDefaults[$Matches[1]] = $Matches[2].Trim() }
}
$recommended = 'smh_opt','rdna_opt','fg_cap_low_latency','background_quiet','pad_auto_switch','ps_mute_menu','photo_hdr_copy'
foreach ($name in $recommended) {
    if ($expectedDefaults[$name] -cne 'on') { throw "Expected on: $name" }
}
if ($expectedDefaults.pad_disconnect -cne 'grace') { throw 'Expected grace by default' }
[IO.File]::Delete($file)
. $parser
foreach ($key in $expectedDefaults.Keys) {
    if (!$opt.ContainsKey($key) -or $opt[$key] -cne $expectedDefaults[$key]) { throw "Missing INI fallback: $key" }
}
$inputEnv = Get-TestSection '$env:CINDER_DROP_PAUSE = $null' "if (`$opt['rt_compact_prebuilt'] -eq"
& $inputEnv
if ($env:CINDER_PAD_DISCONNECT -cne 'grace' -or $env:CINDER_DROP_PAUSE -or
    $env:CINDER_PS_MUTE_MENU -cne '1' -or $env:CINDER_PAD_AUTO_SWITCH -cne '1' -or $env:CINDER_PHOTO_HDR_COPY -cne '1') {
    throw 'Input and HDR launch defaults'
}
foreach ($old in 'absent','on','off','invalid') {
    foreach ($new in 'absent','normal','pause','grace','invalid') {
        $fixture = @()
        if ($old -ne 'absent') { $fixture += "drop_pause = $old" }
        if ($new -ne 'absent') { $fixture += "pad_disconnect = $new" }
        [IO.File]::WriteAllLines($file, [string[]]$fixture)
        . $parser
        $want = if ($new -eq 'absent' -and $old -eq 'absent') {'grace'} elseif ($new -eq 'absent' -and $old -eq 'on') {'pause'} elseif ($new -in 'pause','grace') {$new} else {'normal'}
        if ($opt.pad_disconnect -cne $want -or $opt.drop_pause -cne $(if ($old -eq 'on') {'on'} else {'off'})) { throw "Disconnect precedence $old/$new" }
    }
}
[IO.File]::WriteAllLines($file, [string[]]$legacy)
. $parser
$legacyExpected = $expectedDefaults.Clone()
$legacyExpected.pad_disconnect = 'normal' # Explicit drop_pause=off preserves the original behavior.
foreach ($key in $legacyExpected.Keys) {
    if (!$opt.ContainsKey($key) -or $opt[$key] -cne $legacyExpected[$key]) {
        throw "Legacy fallback differs for $key"
    }
}
Write-Host '153 public keys, 154 runtime keys, 123-key legacy fixture and disconnect precedence passed.'
foreach ($key in $keys) {
    $name = $key.Groups[1].Value
    if ($name -eq 'pad_disconnect') {
        [IO.File]::WriteAllText($file, "drop_pause = on`npad_disconnect =")
        . $parser
        if ($opt.pad_disconnect -cne 'normal') { throw 'Empty disconnect mode must override legacy and normalize to normal' }
    } else {
        Test-Option "$name =" ($name -eq 'fsr_custom_path')
    }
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
foreach ($name in 'retail_guards','no_mods','pad_awake','key_pedals','sparse_retain','async_log','cable_aa','pad_auto_switch','ps_mute_menu','photo_hdr_copy') {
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
# Include the actual post-override FSR policy call. No real user files are read.
$retry = Get-TestSection '$userEnv = Join-Path' 'if ($DiagnoseGpu -and !$Preload -and !$Benchmark)'
$bin = $out
$LightTest = ''
$env:CINDER_DATA_DIR = Join-Path $here 'data'
$forced = 'SMH_OPT','RDNA_OPT','PLACE_VALUES','FG_CAP_LOW_LATENCY','BACKGROUND_QUIET','AUTO_VRR','UAV_CLEAR',
          'HEAP_NOT_ZEROED','EXTERNAL_PACING','LIGHTING_DIAG','JITTER_DIAG'
[IO.File]::WriteAllLines((Join-Path $out 'user.env'), [string[]]($forced | ForEach-Object { "CINDER_$_=1" }))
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
    $env:CINDER_FSR_CUSTOM_PATH = $null
    & $retry
    if ($env:CINDER_RETAIL_GUARDS -ne '1') { throw 'Recovery leaked into normal play' }
    foreach ($key in $forced) {
        if ([Environment]::GetEnvironmentVariable("CINDER_$key") -cne '1') { throw "Missing user override: $key" }
    }
    $Recovery = $true
    & $retry
    foreach ($key in $forced) {
        if ([Environment]::GetEnvironmentVariable("CINDER_$key") -cne '0') { throw "Recovery leaked user override: $key" }
    }
    Write-Host 'Recovery cleared all 11 runtime overrides after user.env.'
    if ($env:CINDER_PAD_DISCONNECT -cne 'normal' -or $env:CINDER_DROP_PAUSE -cne '0' -or
        $env:CINDER_PS_MUTE_MENU -cne '0' -or $env:CINDER_PAD_AUTO_SWITCH -cne '0' -or $env:CINDER_PHOTO_HDR_COPY -cne '0') {
        throw 'Recovery input and HDR overrides'
    }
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
