# Windows offline regression suite. No launcher entry point, game, or user configuration is executed.
param([switch]$DesktopHelpersOnly)
$ErrorActionPreference = 'Stop'

# Bind the whole process (including WinForms cleanup/finalizer threads) before
# .NET starts. Never switch the input desktop or fall back to an interactive one.
if (!('CinderPrivateDesktop' -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Text;
using System.IO;
public static class CinderPrivateDesktop {
    [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)]
    struct Startup {
        public int Size;
        public string Reserved, Desktop, Title;
        public int X,Y,Width,Height,Cols,Rows,Fill,Flags;
        public short Show,ReservedSize;
        public IntPtr Buffer,Input,Output,Error;
    }
    [StructLayout(LayoutKind.Sequential)]
    struct Child { public IntPtr Process,Thread; public int Id,ThreadId; }
    [DllImport("user32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
    static extern IntPtr CreateDesktop(string name,IntPtr device,IntPtr mode,int flags,int access,IntPtr security);
    [DllImport("user32.dll")] static extern bool CloseDesktop(IntPtr desktop);
    [DllImport("user32.dll")] static extern IntPtr GetThreadDesktop(uint id);
    [DllImport("kernel32.dll")] static extern uint GetCurrentThreadId();
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    static extern bool GetUserObjectInformation(IntPtr handle,int kind,StringBuilder text,int size,out int needed);
    [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
    static extern bool CreateProcess(string path,StringBuilder args,IntPtr processSecurity,IntPtr threadSecurity,
        bool inherit,int flags,IntPtr environment,string cwd,ref Startup info,out Child child);
    [DllImport("kernel32.dll")] static extern uint WaitForSingleObject(IntPtr handle,uint ms);
    [DllImport("kernel32.dll")] static extern bool GetExitCodeProcess(IntPtr handle,out int code);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr handle);
    [DllImport("kernel32.dll")] static extern bool TerminateProcess(IntPtr handle,uint code);
    public static string Name() {
        var name = new StringBuilder(128);
        int needed;
        if (!GetUserObjectInformation(GetThreadDesktop(GetCurrentThreadId()),2,name,256,out needed))
            throw new InvalidOperationException("Cannot verify test desktop");
        return name.ToString();
    }
    public static int Run(string path,string args,string log) {
        string name="CinderTest"+Guid.NewGuid().ToString("N");
        IntPtr desktop=CreateDesktop(name,IntPtr.Zero,IntPtr.Zero,0,0x1ff,IntPtr.Zero);
        if (desktop==IntPtr.Zero) throw new Win32Exception();
        try {
            using (var output = new FileStream(log, FileMode.CreateNew, FileAccess.Write, FileShare.Read | FileShare.Inheritable)) {
                var start = new Startup { Size=Marshal.SizeOf(typeof(Startup)), Desktop=name, Flags=0x101,
                    Output=output.SafeFileHandle.DangerousGetHandle(), Error=output.SafeFileHandle.DangerousGetHandle() };
                Child child;
                var line = new StringBuilder("\""+path+"\" "+args);
                if (!CreateProcess(path,line,IntPtr.Zero,IntPtr.Zero,true,0x08000000,IntPtr.Zero,null,ref start,out child))
                    throw new Win32Exception();
                try {
                    if (WaitForSingleObject(child.Process,300000)!=0) {
                        TerminateProcess(child.Process,1);
                        WaitForSingleObject(child.Process,5000);
                        throw new TimeoutException("Private desktop test timed out");
                    }
                    int code;
                    if (!GetExitCodeProcess(child.Process,out code)) throw new Win32Exception();
                    return code;
                } finally { CloseHandle(child.Thread); CloseHandle(child.Process); }
            }
        } finally { CloseDesktop(desktop); }
    }
}
"@
}
function Invoke-CinderDesktopTest([string]$Path, [string]$Arguments) {
    $temp = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
    $sandbox = Join-Path $temp ('CinderTest-' + [guid]::NewGuid().ToString('N'))
    $log = Join-Path $sandbox 'test.log'
    $savedTemp = $env:TEMP
    $savedTmp = $env:TMP
    $null = New-Item -ItemType Directory -Path $sandbox
    try {
        $env:TEMP = $env:TMP = $sandbox
        $code = [CinderPrivateDesktop]::Run($Path,$Arguments,$log)
        if ($code) { throw "Private desktop test exited $code" }
    } finally {
        $env:TEMP = $savedTemp
        $env:TMP = $savedTmp
        if (Test-Path -LiteralPath $log) { Get-Content -LiteralPath $log }
        if ([IO.Path]::GetDirectoryName([IO.Path]::GetFullPath($sandbox)) -eq $temp -and
            [IO.Path]::GetFileName($sandbox) -match '^CinderTest-[a-f0-9]{32}$') {
            Remove-Item -LiteralPath $sandbox -Recurse -Force
        }
    }
}
if ($DesktopHelpersOnly) { return }
$root = Split-Path -Parent $PSScriptRoot
$out = Join-Path ([IO.Path]::GetTempPath()) ("wave6-ui-" + [guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Path $out
try {
$exe = Join-Path $out 'tests.exe'
$sources = 'CinderLauncher.cs','F10SettingsCatalog.cs','LauncherI18n.cs','packaging\Wave6Tests.cs' |
    ForEach-Object { Join-Path $root $_ }
& "$env:windir\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /langversion:5 /warn:4 /warnaserror+ /codepage:65001 /target:exe /main:CinderLauncher.Wave6Tests /out:$exe /r:System.Xml.Linq.dll /r:System.Windows.Forms.dll /r:System.Drawing.dll @sources
if ($LASTEXITCODE) { throw 'Launcher test build failed' }
Invoke-CinderDesktopTest $exe ('"' + (Join-Path $root 'Cinder\options.example.ini') + '"')

# Match both the public keys and their order. F10's resident row uses a special marker.
$catalog = [IO.File]::ReadAllText((Join-Path $root 'F10SettingsCatalog.cs'))
$layout = [IO.File]::ReadAllText((Join-Path $root 'Cinder\src\crates\cinder-hle\src\settings\look.rs'))
$catalogKeys = @([regex]::Matches($catalog, '\b(?:P|L|U|US|UR)\("(\w+)"') | ForEach-Object { $_.Groups[1].Value })
$layout = $layout.Substring($layout.IndexOf('const LAYOUT:'), $layout.IndexOf('pub(super) fn catalog_order') - $layout.IndexOf('const LAYOUT:'))
$layoutKeys = @([regex]::Matches($layout.Replace('"*resident"','"keep_graphics_pipelines"'), '"(\w+)"') |
    ForEach-Object { $_.Groups[1].Value } | Where-Object { $_ -notlike 'trigger_*' })
if ($catalogKeys.Count -ne 128 -or ($catalogKeys | Sort-Object -Unique).Count -ne 128 -or
    ($catalogKeys -join ',') -cne ($layoutKeys -join ',')) { throw 'F10 shared keys or order changed' }
Write-Host '128/128 shared F10 keys in identical order.'

# Select offline launch script sections and supply isolated fixtures.
$source = [IO.File]::ReadAllText((Join-Path $root 'Cinder\bin\launch.ps1'))
function Get-TestSection([string]$start, [string]$stop) {
    $i = $source.IndexOf($start, [StringComparison]::Ordinal)
    $j = $source.IndexOf($stop, [StringComparison]::Ordinal)
    if ($i -lt 0 -or $j -le $i) { throw "Cannot find section $start" }
    [scriptblock]::Create($source.Substring($i, $j - $i))
}
$dredSection = Get-TestSection '# Discard inherited DRED requests' "if (`$opt['pause_menu'] -eq"
$inherited = 'CINDER_D3D12_DRED','LARP_D3D12_DRED','D3D12_ENABLE_DRED','D3D12_ENABLE_DRED_AUTO_BREADCRUMBS'
$beforeDred = [Environment]::GetEnvironmentVariables()
try {
    foreach ($name in $inherited) { [Environment]::SetEnvironmentVariable($name,'1','Process') }
    $opt = @{ d3d12_dred = 'off' }
    . $dredSection
    foreach ($name in $inherited) {
        if ([Environment]::GetEnvironmentVariable($name)) { throw "Inherited DRED survived $name" }
    }
    $opt.d3d12_dred = 'on'
    . $dredSection
    if ($env:CINDER_D3D12_DRED -ne '1') { throw 'Explicit DRED disabled' }
} finally {
    foreach ($name in ($inherited + @($beforeDred.Keys | Where-Object { $_ -match '^(?:.+_DRED|D3D12_ENABLE_DRED(?:_.*)?)$' }))) {
        [Environment]::SetEnvironmentVariable($name,$beforeDred[$name],'Process')
    }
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
if ($public.Count -ne 154 -or ($public | Sort-Object -Unique).Count -ne 154 -or $public -contains 'drop_pause') { throw 'Unexpected public INI keys' }
if ($runtimeKeys.Count -ne 155 -or ($runtimeKeys | Sort-Object -Unique).Count -ne 155 -or
    (Compare-Object -CaseSensitive $runtimeKeys ($public + 'drop_pause'))) { throw 'INI and launch.ps1 key sets differ' }
# Expected values come from the public INI, independently of the runtime parser.
$missing = 'near_texture_protect','gpu_pools','rt_reflections','rt_lighting','rt_shadows','sun_atlas','cable_aa',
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
Write-Host '154 public keys, 155 runtime keys, 123-key legacy fixture and disconnect precedence passed.'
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
foreach ($threads in '1','3','8','9','16','32','0','33','3.5','-1') {
    Test-Option "preload_threads = $threads" ($threads -in '1','3','8','9','16','32')
}
foreach ($name in 'near_texture_protect','retail_guards','no_mods','pad_awake','key_pedals','sparse_retain','async_log','cable_aa','pad_auto_switch','ps_mute_menu','photo_hdr_copy') {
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
    $env:CINDER_NEAR_TEXTURE_PROTECT = '1'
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
    if ($null -ne $env:CINDER_NEAR_TEXTURE_PROTECT) { throw 'Recovery left near texture protection active' }
    Write-Host 'Recovery cleared all 11 runtime overrides after user.env.'
    if ($env:CINDER_PAD_DISCONNECT -cne 'normal' -or $env:CINDER_DROP_PAUSE -cne '0' -or
        $env:CINDER_PS_MUTE_MENU -cne '0' -or $env:CINDER_PAD_AUTO_SWITCH -cne '0' -or $env:CINDER_PHOTO_HDR_COPY -cne '0') {
        throw 'Recovery input and HDR overrides'
    }
    if ($env:CINDER_GPU_POOLS -ne 'off' -or $env:CINDER_RT_SHADOWS -ne '1' -or $env:CINDER_SUN_ATLAS -ne '0') { throw 'Graphics recovery overrides' }
    if ($env:CINDER_AMDX64_BIT35_GUARD -ne '0' -or $env:CINDER_AUDIO_RING_BLOCKS -ne '4' -or
        $env:CINDER_JOB_WORKER_CAP -ne '0' -or $env:CINDER_POOL_FLOOR_TRIM_MB -ne '0' -or
        $env:CINDER_BACKGROUND_FPS -ne '0') { throw 'Recovery retained runtime overrides' }
    if ($env:CINDER_RETAIL_GUARDS -ne '0' -or $env:CINDER_DS_BLUETOOTH -ne 'off' -or $env:CINDER_NO_MODS -ne '1' -or $env:CINDER_TRAINER -ne '0') { throw 'Recovery overrides' }
} finally {
    foreach ($k in $savedRetry.Keys) { [Environment]::SetEnvironmentVariable($k, $savedRetry[$k]) }
    $Recovery = $false
}
$diagnostic = Get-TestSection 'if ($DiagnoseGpu -and !$Preload -and !$Benchmark)' '$args_ = @('
foreach ($case in 'normal','diagnose','preload','benchmark') {
    $DiagnoseGpu = $case -ne 'normal'
    $Preload = $case -eq 'preload'
    $Benchmark = $case -eq 'benchmark'
    $flags = 'CINDER_D3D12_DRED','CINDER_CRASH_DUMP','CINDER_GPU_PROGRESS','CINDER_GUARD_MESH_INDIRECT'
    foreach ($flag in $flags) { [Environment]::SetEnvironmentVariable($flag,$null) }
    & $diagnostic
    foreach ($flag in $flags) {
        $want = if ($case -eq 'diagnose') { '1' } else { $null }
        if ([Environment]::GetEnvironmentVariable($flag) -cne $want) { throw "GPU diagnostics $case $flag" }
    }
}
$Preload = $Benchmark = $DiagnoseGpu = $false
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
} finally {
    if ([IO.Path]::GetDirectoryName([IO.Path]::GetFullPath($out)) -eq [IO.Path]::GetTempPath().TrimEnd('\') -and
        [IO.Path]::GetFileName($out) -match '^wave6-ui-[a-f0-9]{32}$') {
        Remove-Item -LiteralPath $out -Recurse -Force
    }
}
