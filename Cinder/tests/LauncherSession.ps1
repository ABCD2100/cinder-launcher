# Windows PowerShell 5.1. Each run uses an isolated launcher copy and a stub runtime.
param([string]$Launcher, [string]$TestSettings)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
. (Join-Path $repo '..\packaging\Test-Wave6.ps1') -DesktopHelpersOnly
if ([CinderPrivateDesktop]::Name() -notmatch '^CinderTest[a-f0-9]{32}$') {
    $arguments = '-NoProfile -STA -NonInteractive -ExecutionPolicy Bypass -File "' + $PSCommandPath + '"'
    if ($Launcher) { $arguments += ' -Launcher "' + (Resolve-Path -LiteralPath $Launcher).Path + '"' }
    if ($TestSettings) { $arguments += ' -TestSettings "' + (Resolve-Path -LiteralPath $TestSettings).Path + '"' }
    Invoke-CinderDesktopTest "$PSHOME\powershell.exe" $arguments
    return
}
$root = Join-Path ([IO.Path]::GetTempPath()) ("cinder-session-" + [guid]::NewGuid().ToString('N'))
$bin = Join-Path $root 'Cinder\bin'
$data = Join-Path $root 'Cinder\data\7952987A'
$game = Join-Path $root 'stub game'
New-Item -ItemType Directory -Path $bin,$data,$game | Out-Null
$exe = Join-Path $root 'launcher.exe'
if ($Launcher) {
    Copy-Item -LiteralPath $Launcher -Destination $exe
} else {
    # Compile the current sources in the isolated fixture. Never run Main.
    $sources = 'CinderLauncher.cs','F10SettingsCatalog.cs','LauncherI18n.cs' |
        ForEach-Object { Join-Path (Split-Path -Parent $repo) $_ }
    & "$env:windir\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /langversion:5 /codepage:65001 /target:library /out:$exe /r:System.Xml.Linq.dll /r:System.Windows.Forms.dll /r:System.Drawing.dll @sources
    if ($LASTEXITCODE) { throw 'Session fixture build failed' }
}
Copy-Item -LiteralPath (Join-Path $repo 'bin\launch.ps1') -Destination $bin
$runtime = Join-Path $bin 'cinder.exe'
$source = @'
using System;
using System.IO;
using System.Threading;
using System.Windows.Forms;
class Stub {
    [System.Runtime.InteropServices.DllImport("user32.dll")]
    static extern IntPtr GetThreadDesktop(uint id);
    [System.Runtime.InteropServices.DllImport("kernel32.dll")]
    static extern uint GetCurrentThreadId();
    [System.Runtime.InteropServices.DllImport("user32.dll", CharSet=System.Runtime.InteropServices.CharSet.Unicode)]
    static extern bool GetUserObjectInformation(IntPtr handle,int kind,System.Text.StringBuilder text,int size,out int needed);
    [STAThread]
    static int Main(string[] args) {
        if (args.Length > 0 && args[0] == "other") { Thread.Sleep(20000); return 0; }
        Console.WriteLine("lowSpec=" + string.Join(",", Array.ConvertAll(
            new [] {"CINDER_NEAR_TEXTURE_PROTECT", "CINDER_PRELOAD_THREADS", "CINDER_PRELOAD_CPU",
                    "CINDER_D3D12_DRED", "CINDER_CRASH_DUMP", "CINDER_GPU_PROGRESS", "CINDER_GUARD_MESH_INDIRECT"},
            name => Environment.GetEnvironmentVariable(name) ?? "unset")));
        Console.WriteLine("stub " + string.Join(" ", args));
        Console.WriteLine("main="+Environment.GetEnvironmentVariable("CINDER_PRELOAD_SAFE_ENTRY")+" record="+Environment.GetEnvironmentVariable("CINDER_OPT_RECORD_PRIORITY")+" neighbour="+Environment.GetEnvironmentVariable("CINDER_AMD_NEIGHBOR_WARM")+" capture="+Environment.GetEnvironmentVariable("NEXT_CAPTURE"));
        Console.WriteLine("stage="+string.Join(",", Array.ConvertAll(
            new [] {"CINDER_OPT_SUBRENDER_TLS_CACHE", "CINDER_RECORD_PRIORITY_LEVEL", "CINDER_COPY_ENHANCED_BARRIER", "CINDER_OPT_RT_UPDATE_CACHE", "CINDER_STAGING_GPU_UPLOAD"},
            name => Environment.GetEnvironmentVariable(name) ?? "default")));
        Console.WriteLine("experiments=" + string.Join(",", Array.ConvertAll(
            new [] {"CINDER_CULL_AREA_F64", "CINDER_ENGINE_POOLS", "CINDER_ENGINE_FIXES", "CINDER_HAIR_TILE_SHADOWS", "CINDER_SMALL_LIGHT_OCCLUSION", "CINDER_NATIVE_JOBS", "CINDER_FENCE_POLLS", "CINDER_LIGHTING_FRONT"},
            name => Environment.GetEnvironmentVariable(name) ?? "default")));
        Console.WriteLine("recommended=" + string.Join(",", Array.ConvertAll(
            new [] {"CINDER_BACKGROUND_QUIET", "CINDER_PS_MUTE_MENU", "CINDER_PAD_AUTO_SWITCH", "CINDER_PAD_DISCONNECT",
                    "CINDER_PHOTO_HDR_COPY", "CINDER_FG_CAP_LOW_LATENCY", "CINDER_SMH_OPT", "CINDER_RDNA_OPT"},
            name => Environment.GetEnvironmentVariable(name) ?? "unset")));
        Console.WriteLine("taa_keep=" + (Environment.GetEnvironmentVariable("CINDER_UPSCALER_KEEP_TAA") ?? "default"));
        Console.WriteLine("lighting=" + string.Join(",", Array.ConvertAll(
            new [] {"CINDER_LIGHT_TRACE", "CINDER_LIGHT_TEST", "CINDER_FSR_AUTO_EXPOSURE", "CINDER_CONSOLE_PRESET"},
            name => Environment.GetEnvironmentVariable(name) ?? "unset")));
        Console.WriteLine("sdl_path=" + (Environment.GetEnvironmentVariable("CINDER_SDL_PATH") ?? "unset"));
        Console.WriteLine("spin=" + Environment.GetEnvironmentVariable("CINDER_WAIT_SPIN_US"));
        Console.WriteLine("proxy=" + Environment.GetEnvironmentVariable("CINDER_FSR_PROXY"));
        string slowSaveMarker = Environment.GetEnvironmentVariable("CINDER_TEST_SLOW_SAVE_MARKER");
        if (!string.IsNullOrEmpty(slowSaveMarker)) {
            var desktop = new System.Text.StringBuilder(128);
            int needed;
            if (!GetUserObjectInformation(GetThreadDesktop(GetCurrentThreadId()), 2, desktop, 256, out needed) ||
                !System.Text.RegularExpressions.Regex.IsMatch(desktop.ToString(), "^CinderTest[a-f0-9]{32}$")) return 19;
            var form = new Form {
                StartPosition = FormStartPosition.Manual,
                Left = -32000,
                Top = -32000,
                Width = 160,
                Height = 90,
                Text = "CinderStub"
            };
            form.FormClosing += delegate(object sender, FormClosingEventArgs e) {
                // Simulate a 4.2s suspend + async save drain (> old 3.5s kill timeout, < 10s graceful budget).
                Thread.Sleep(4200);
                File.WriteAllText(slowSaveMarker, "saved-after-wm-close");
            };
            Application.Run(form);
            return 0;
        }
        if (Environment.GetEnvironmentVariable("CINDER_PRELOAD") == "1") {
            if (Environment.GetEnvironmentVariable("CINDER_D3D12_DRED") == "1")
                Console.Error.WriteLine("device removal: DRED; a list stopped at command 2 of 3 (op 45); matched indexed list; last submission 9; DRED stop=Barrier window=0..3; command 1 (op 5): indirect dispatch [compute 0123456789abcdef]; command 2 (op 45): no marker");
            Console.Error.WriteLine("host GPU device removed (mock)");
            Thread.Sleep(400);
            return 7;
        }
        if (Environment.GetEnvironmentVariable("CINDER_SUBRENDER_WORKERS") == "6") Thread.Sleep(20000);
        Thread.Sleep(400);
        return 0;
    }
}
'@
Add-Type -TypeDefinition $source -ReferencedAssemblies System.Windows.Forms,System.Drawing -OutputAssembly $runtime -OutputType ConsoleApplication
$build="$root\Cinder\BUILD.txt"
& (Join-Path $PSScriptRoot 'MainlineFixture.ps1') -Bin $bin
$ini = Join-Path $data 'settings.ini'
$opt = Join-Path $root 'Cinder\options.ini'
$dirFile = Join-Path $root 'Cinder\game-dir.txt'
$state = Join-Path $root 'launcher-settings.xml'
$log = Join-Path $root 'Cinder\logs\play.log'
$script = Join-Path $bin 'launch.ps1'
[IO.File]::WriteAllText((Join-Path $game 'game_scarlett_master.exe'),'stub')
[IO.File]::WriteAllText($dirFile,$game)
[IO.File]::WriteAllText($state,('<launcher game="' + $game + '" mode="x" minimize_on_launch="false" />'))
[IO.File]::WriteAllLines($opt,@('wait_spin_us = 27','fsr_proxy = off','cpu_priority = abovenormal'))
if ($TestSettings) {
    Copy-Item -LiteralPath $TestSettings -Destination $ini
} else {
    [IO.File]::WriteAllLines($ini,@('[picture]','resolution = 3840x2160','frame_rate = 60','frame_generation = off','upscaler = fsr','upscaler_mode = quality','[untested]','object_detail_distance = 0.75','grass_lod = 0.75','small_cull_threshold = 2'))
}
function Assert-Check($ok, $message) { if (!$ok) {throw $message} }
function Get-Snapshot { (Get-FileHash -LiteralPath $ini,$opt,$state,$dirFile).Hash -join ',' }
function Start-StubScript([string]$extra) {
    $info = New-Object Diagnostics.ProcessStartInfo
    $info.FileName = "$PSHOME\powershell.exe"
    $info.Arguments = '-NoProfile -NonInteractive -ExecutionPolicy Bypass -File "' + $script + '" ' + $extra
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    $info.RedirectStandardError = $true
    [Diagnostics.Process]::Start($info)
}
# Every bad pair must be rejected before creating logs or starting the stub.
function Assert-Rejected([string]$path, [string]$replacement, [string]$reason, [string]$extra='') {
    $saved = [IO.File]::ReadAllBytes($path)
    try {
        [IO.File]::WriteAllText($path, $replacement)
        $child = Start-StubScript $extra
        try {
            Assert-Check ($child.WaitForExit(10000) -and $child.ExitCode -ne 0) "accepted $reason"
            $errorText = $child.StandardError.ReadToEnd()
            Assert-Check ($errorText.Contains($reason)) "unexpected rejection: $errorText"
            Assert-Check (!(Test-Path -LiteralPath $log)) 'created a log for a rejected pair'
        } finally { $child.Dispose() }
    } finally { [IO.File]::WriteAllBytes($path, $saved) }
}
$meta = [IO.File]::ReadAllText($build)
$commit = [regex]::Match($meta,'(?m)^CINDER_COMMIT: (?:v[0-9]+\.[0-9]+\.[0-9]+|next-r4-visual|next-r3-probe|next-r[0-9]+)(?=\r?$)').Value
$digest = [regex]::Match($meta,'(?m)^cinder\.exe SHA-256: [a-f0-9]{64}').Value
$pinFile = Join-Path $root 'Cinder\slot.py'
$slot = [IO.File]::ReadAllText($pinFile)
$catalog = Join-Path $root 'Cinder\package\hashes.json'
$nl = [Environment]::NewLine
Assert-Rejected $build ($meta.Replace($commit,'CINDER_COMMIT: next-r1')) 'Invalid mainline BUILD'
Assert-Rejected $build ($meta.Replace($commit,'CINDER_COMMIT: next-r999')) 'Invalid mainline BUILD' '-Preload'
Assert-Rejected $build ($meta + $nl + $commit) 'Invalid mainline BUILD'
Assert-Rejected $build ($meta + $nl + $digest) 'Invalid mainline BUILD' '-Preload'
Assert-Rejected $build ($meta.Replace($digest,'cinder.exe SHA-256: invalid')) 'Invalid mainline BUILD'
Assert-Rejected $build ($meta + $nl + 'modified metadata') 'Invalid mainline BUILD'
Assert-Rejected $pinFile ($slot + $nl + 'COMMIT = "next-r1"') 'Invalid mainline version declaration'
Assert-Rejected $pinFile ($slot + $nl + 'MANIFEST_SHA = "invalid"') 'Invalid mainline manifest declaration'
Assert-Rejected $catalog ([IO.File]::ReadAllText($catalog) + ' ') 'Invalid mainline manifest digest'
Assert-Rejected $opt 'input = sdl' 'SDL input needs'
Assert-Rejected $opt 'console_preset = default' 'LightTest requires' '-LightTest bvh-high'
Assert-Rejected $opt 'console_preset = ps5-pro' 'LightTest requires' '-LightTest baseline -Preload'
Write-Output 'PASS rejected stale, unknown, duplicate and invalid build identities in play and preload'
Add-Type -AssemblyName System.Windows.Forms
$asm = [Reflection.Assembly]::LoadFile([IO.Path]::GetFullPath($exe))
$window = $asm.GetType('CinderLauncher.MainWindow',$true)
# Satisfy launcher existence checks inside the stub tree only. No real SDK is loaded.
$relativeDlls = $window.GetField('ExternalDllFallbackList',[Reflection.BindingFlags]'NonPublic,Static').GetValue($null)
foreach ($rel in @($relativeDlls) + @('shader-replace/stub.dxil')) {
    $path = Join-Path $bin $rel
    [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($path))
    [IO.File]::WriteAllText($path,'fixture')
}
$flags = [Reflection.BindingFlags]'NonPublic,Instance'
$form = [Activator]::CreateInstance($window,$true)
function Get-ControlValue($name) { $window.GetField($name,$flags).GetValue($form) }
try {
    $null = $form.Handle
    $before = Get-Snapshot
    $readIni = $window.GetMethod('ReadSettingsIni',[Reflection.BindingFlags]'NonPublic,Static')
    $original = $readIni.Invoke($null,@($ini.ToString()))
    $window.GetMethod('SetSettingComboValue',$flags).Invoke($form,@('frame_generation','2x'))
    $window.GetMethod('SetSettingDirty',$flags).Invoke($form,@('frame_generation'))
    $decline = [Func[Collections.Generic.List[string],bool]]{param($risks) if ($risks.Count -lt 1) { throw 'missing risk' }; return $false }
    $saveSettings = $window.GetMethod('SaveSettings',$flags)
    $saveArgs = if ($saveSettings.GetParameters().Length -eq 2) { @($decline,$false) } else { @($decline) }
    $result = $saveSettings.Invoke($form,$saveArgs)
    Assert-Check (($result -eq $false) -and ((Get-Snapshot) -eq $before)) 'cancel changed files'
    $window.GetMethod('LoadAllSettings',$flags).Invoke($form,$null)
    $window.GetMethod('Launch',$flags).Invoke($form,$null)
    $timeout = [Diagnostics.Stopwatch]::StartNew()
    while ((Get-ControlValue 'runningProcess') -and $timeout.ElapsedMilliseconds -lt 15000) {
        [Windows.Forms.Application]::DoEvents()
        Start-Sleep -Milliseconds 30
    }
    Assert-Check ($null -eq (Get-ControlValue 'runningProcess')) 'launch did not finish'
    $text = Get-Content -LiteralPath $log -Raw
    Assert-Check ($text.Contains('stub run ') -and $text.Contains('spin=27') -and !$text.Contains('proxy=1') -and $text.Contains('priority_actual=AboveNormal exit=0')) $text
    Assert-Check ($text.Contains('lowSpec=unset,unset,unset,unset,unset,unset,unset')) 'normal run unexpectedly enabled diagnostics or texture protection'
    Assert-Check ($text.Contains('lighting=unset,unset,unset,unset')) 'unexpected lighting overrides on normal launch'
    Assert-Check ($text.Contains('main=1 record=on neighbour=0 capture=0')) 'Next defaults did not reach GUI launch'
    Assert-Check ((Get-Content $ini -Raw).Contains('object_detail_distance = ' + $original['object_detail_distance'])) 'manual setting lost'
    $values = $window.GetMethod('ReadSettingsIni',[Reflection.BindingFlags]'NonPublic,Static').Invoke($null,@($ini.ToString()))
    $expected = @{resolution='3840x2160';frame_rate='60';frame_generation='off';upscaler='fsr';upscaler_mode='quality';grass_lod='0.75';small_cull_threshold='2'}
    if ($TestSettings) { $expected = $original }
    foreach ($key in $expected.Keys) { Assert-Check ($values[$key] -eq $expected[$key]) "lost setting $key" }
    $archives = @(Get-ChildItem (Join-Path $root 'Cinder\logs\sessions') -Filter '*.log')
    Assert-Check ($archives.Count -eq 1 -and (Get-FileHash $archives[0].FullName).Hash -eq (Get-FileHash $log).Hash) 'archive mismatch'
    Write-Output 'PASS cancelled pending risk, launcher to script, custom settings, priority, archive'
    $gpuRetry = Get-ControlValue 'diagnoseGpu'
    Assert-Check (!$gpuRetry.Checked) 'diagnostics should start off'
    (Get-ControlValue 'crashDump').Checked = $false
    $gpuRetry.Checked = $true
    $window.GetMethod('Launch',$flags).Invoke($form,$null)
    Assert-Check (!$gpuRetry.Checked) 'one-shot GPU flag not consumed after process start'
    $timeout.Restart()
    while ((Get-ControlValue 'runningProcess') -and $timeout.ElapsedMilliseconds -lt 15000) {
        [Windows.Forms.Application]::DoEvents()
        Start-Sleep -Milliseconds 30
    }
    Assert-Check ($null -eq (Get-ControlValue 'runningProcess') -and
        [IO.File]::ReadAllText($log).Contains('lowSpec=unset,unset,unset,1,1,1,1')) 'launcher did not request a diagnostic session'
    Assert-Check (!(Get-ControlValue 'crashDump').Checked -and !(Get-ControlValue 'd3d12Dred').Checked -and
        ([IO.File]::ReadAllText($opt) -match '(?m)^crash_dump\s*=\s*off\s*$')) 'session override changed permanent settings'
    (Get-ControlValue 'crashDump').Checked = $true
    Write-Output 'PASS launcher one-shot GPU diagnostics and permanent settings restoration'
    $window.GetMethod('ShowPage',$flags).Invoke($form,@(1))
    $rate = Get-ControlValue 'rateRun'
    Assert-Check (!(Get-ControlValue 'settingCombos').ContainsKey('frame_rate')) 'duplicate picture cap'
    $rate.SelectedIndex = 4
    Assert-Check ($rate.SelectedItem.Value -eq '120') 'manual cap selection'
    $distances = @('object_detail_distance','grass_lod','small_cull_threshold')
    $readIni = $window.GetMethod('ReadSettingsIni',[Reflection.BindingFlags]'NonPublic,Static')
    $independent = @{resolution='1920x1080';upscaler='fsr';upscaler_mode='balanced';upscaler_sharpening='0.3';frame_generation='2x';frame_generator='fsr';language='en'}
    foreach ($key in $independent.Keys) {
        $window.GetMethod('SetSettingComboValue',$flags).Invoke($form,@($key,$independent[$key]))
        $window.GetMethod('SetSettingDirty',$flags).Invoke($form,@($key))
    }
    # Exercise resets for every managed key, including values absent from the sparse fixture.
    # The review UI is exercised by Wave6Tests. Here we accept all deltas and test disk round trips.
    $catalog = $asm.GetType('CinderLauncher.F10SettingsCatalog')
    foreach ($kv in $catalog.GetMethod('BuildRenderPreset').Invoke($null,@('default')).Values()) {
        (Get-ControlValue 'settingsValues')[$kv.Key] = 'invalid-fixture'
    }
    foreach ($preset in @('default','series-s','series-x','ps5','ps5-pro','default')) {
        # Start each case with explicit reduced distances, including the first two fields at 0.75.
        foreach ($key in $distances) {
            $testValue = if ($key -eq 'small_cull_threshold') { '2' } else { '0.75' }
            (Get-ControlValue 'settingsValues')[$key] = $testValue
        }
        Assert-Check ($window.GetMethod('ApplyRenderPreset',$flags).Invoke($form,@($preset,$false))) "no changes for $preset"
        $window.GetMethod('SaveAllSettings',$flags).Invoke($form,$null)
        $saved = $readIni.Invoke($null,@($ini.ToString()))
        foreach ($key in $distances) { Assert-Check ($saved[$key] -eq 'default') "$preset overrides $key" }
        $template = $asm.GetType('CinderLauncher.F10SettingsCatalog').GetMethod('BuildRenderPreset').Invoke($null,@($preset))
        $window.GetMethod('LoadAllSettings',$flags).Invoke($form,$null)
        foreach ($key in $independent.Keys) {
            Assert-Check (!$template.PictureValues.ContainsKey($key) -and $saved[$key] -eq $independent[$key]) "$preset changed $key"
            Assert-Check ((Get-ControlValue 'settingsValues')[$key] -eq $independent[$key]) "$preset lost $key after reload"
        }
        Assert-Check ($window.GetMethod('IsRenderPresetMatched',$flags).Invoke($form,@($preset))) "$preset not matched after reload"
        Assert-Check ((Get-ControlValue 'consolePreset').SelectedItem.Value -eq $preset) "$preset wrong console preset"
        Assert-Check (!$template.PictureValues.ContainsKey('frame_rate')) "$preset contains cap"
        Assert-Check ($saved['frame_rate'] -eq '120' -and $rate.SelectedItem.Value -eq '120') "$preset changed cap"
        Assert-Check ((Get-ControlValue 'pipelinePreviewMain').Text -notmatch 'FPS') 'cap in picture preview'
        foreach ($kv in $template.Values()) {
            $expectedValue = $kv.Value
            if ($preset -eq 'ps5-pro' -and $kv.Key -eq 'rt_local_shadows' -and $window.GetMethod('IsCleanShadowsEffective',$flags).Invoke($form,$null)) {
                $expectedValue = 'low'
            }
            Assert-Check ($saved[$kv.Key] -eq $expectedValue) "$preset lost $($kv.Key)"
        }
        if ($preset -ne 'default') {
            Assert-Check ($saved['tree_quality'] -eq 'default' -and $saved['imposter_quality'] -eq 'default') "$preset mismatched trees"
            Assert-Check ($saved['rt_dynamic_shadows'] -eq 'default' -and $saved['shadow_soft_shadows'] -eq 'default') "$preset native shadows"
            if ($preset -eq 'ps5-pro') {
                Assert-Check ($saved['rt_local_shadows'] -eq 'low' -and $saved['water_reflection_res_x'] -eq '1024' -and $saved['water_reflection_res_y'] -eq '512') 'Pro isolation'
                Assert-Check ($saved['bvh_quality'] -eq 'medium' -and $saved['local_shadow_quality'] -eq 'medium') "$preset shadow limits"
            } else {
                Assert-Check ($saved['rt_local_shadows'] -eq 'default' -and $saved['bvh_quality'] -eq 'default') "$preset inherit low local RT and native BVH"
            }
            if ($preset -eq 'series-s') {
                Assert-Check ($saved['texture_upgrades_a_frame'] -eq '2' -and $saved['water_reflection_res_x'] -eq '256') 'light profile'
            } elseif ($preset -eq 'series-x') {
                Assert-Check ($saved['reflection_quality'] -eq 'medium' -and $saved['ssro_sample_count'] -eq 'default') 'balanced profile'
            } else {
                if ($preset -eq 'ps5') { Assert-Check ($saved['water_reflection_res_x'] -eq '512' -and $saved['water_reflection_res_y'] -eq '256') 'PS5 water' }
                Assert-Check ($saved['reflection_quality'] -eq 'high' -and $saved['ssro_sample_count'] -eq '4' -and $saved['terrain_quality'] -eq 'high') "$preset detail profile"
            }
            Assert-Check ($saved['texture_detail'] -eq 'full' -and $saved['motion_blur'] -eq 'default') "$preset picture"
        }
    }
    $rate.SelectedIndex = 2
    $window.GetMethod('ResetPictureDefaults',$flags).Invoke($form,$null)
    $window.GetMethod('SaveAllSettings',$flags).Invoke($form,$null)
    $window.GetMethod('LoadAllSettings',$flags).Invoke($form,$null)
    Assert-Check ($rate.SelectedItem.Value -eq '40' -and $readIni.Invoke($null,@($ini.ToString()))['frame_rate'] -eq '40') 'cap lost after page reset and reload'
    Write-Output 'PASS independent manual cap, picture reset, save and reload'
    Assert-Check ($text.Contains('stage=default,default,default,default,0')) 'unexpected optimization defaults'
    Assert-Check ($text.Contains('experiments=0,0,0,0,0,0,0,0')) 'new experiment defaults were not passed'
    Assert-Check ($text.Contains('recommended=1,1,1,grace,1,1,1,1')) 'recommended launch defaults were not passed'
    Assert-Check ($text.Contains('taa_keep=0')) 'TAA keep escape hatch default was not passed'
    Assert-Check (!(Get-ControlValue 'stagingGpuUpload').Checked) 'staging must default to host upload'
    (Get-ControlValue 'stagingGpuUpload').Checked = $true
    $window.GetMethod('SaveAllSettings',$flags).Invoke($form,$null)
    $window.GetMethod('LoadAllSettings',$flags).Invoke($form,$null)
    Assert-Check ((Get-ControlValue 'stagingGpuUpload').Checked) 'explicit staging on lost during reload'
    foreach ($name in 'subrenderTlsCache','rtUpdateCache','stagingGpuUpload') {
        Assert-Check ((Get-ControlValue $name).Checked) "default off: $name"
        (Get-ControlValue $name).Checked = $false
    }
    (Get-ControlValue 'recordPriorityLevel').SelectedIndex = 1
    (Get-ControlValue 'copyEnhancedBarrier').SelectedIndex = 1
    (Get-ControlValue 'd3d12Dred').Checked = $true
    $window.GetMethod('SaveAllSettings',$flags).Invoke($form,$null)
    $window.GetMethod('LoadAllSettings',$flags).Invoke($form,$null)
    foreach ($name in 'subrenderTlsCache','rtUpdateCache','stagingGpuUpload') {
        Assert-Check (!(Get-ControlValue $name).Checked) "did not reload: $name"
    }
    foreach ($name in 'recordPriorityLevel','copyEnhancedBarrier') {
        Assert-Check ((Get-ControlValue $name).SelectedIndex -eq 1) "did not reload: $name"
    }
    Write-Output 'PASS five presets and default round-trip restore distances and preserve all seven independent settings'
} finally { $form.Dispose() }
$stub = Start-StubScript '-Preload'
Assert-Check ($stub.WaitForExit(10000) -and $stub.ExitCode -eq 7) 'wrong stub exit'
Assert-Check ((Get-Content (Join-Path $root 'Cinder\logs\last-gpu-hang.log') -Raw).Contains('host GPU device removed')) 'lost crash log'
$hang = Get-Content (Join-Path $root 'Cinder\logs\last-gpu-hang.log') -Raw
Assert-Check ($hang.Contains('DRED stop=Barrier') -and $hang.Contains('indirect dispatch [compute 0123456789abcdef]')) 'lost DRED task or DRED option'
Write-Output 'PASS DRED option and neighboring task retained in GPU failure archive'
$stub.Dispose()
Assert-Check ((Get-Content $log -Raw).Contains('main= record= neighbour=0 capture=0')) 'preload inherited play options'
Assert-Check ((Get-Content $log -Raw).Contains('stage=0,1,0,0,0')) 'saved optimization switches not passed to preload'
Write-Output 'PASS optimization defaults, changed controls, reload and stub environment'
$savedOpt = [IO.File]::ReadAllText($opt)
try {
    [IO.File]::AppendAllText($opt, "`r`nstaging_gpu_upload = on`r`ncull_area_f64 = on`r`nengine_pools = on`r`nengine_fixes = on`r`nhair_tile_shadows = on`r`nsmall_light_occlusion = on`r`nnative_jobs = on`r`nfence_polls = on`r`nlighting_front = on`r`nupscaler_keep_taa = on`r`n")
    $on = Start-StubScript ''
    Assert-Check ($on.WaitForExit(10000) -and $on.ExitCode -eq 0) 'explicit on launch failed'
    $onText = Get-Content -LiteralPath $log -Raw
    Assert-Check ($onText.Contains('stage=0,1,0,0,1')) 'explicit on did not enable staging options'
    Assert-Check ($onText.Contains('experiments=1,1,1,1,1,1,1,1')) 'explicit on did not enable new experiments'
    Assert-Check ($onText.Contains('taa_keep=1')) 'explicit TAA keep switch did not reach runtime'
    $on.Dispose()
    Assert-Check (@(Get-ChildItem (Join-Path $root 'Cinder\logs\sessions') -Filter '*.log').Count -eq 4) 'explicit on archive missing'
    foreach ($invalid in 'staging_gpu_upload','upscaler_keep_taa','near_texture_protect','preload_threads') {
        [IO.File]::WriteAllText($opt, $savedOpt + "`r`n$invalid = invalid`r`n")
        $bad = Start-StubScript ''
        try {
            Assert-Check ($bad.WaitForExit(10000) -and $bad.ExitCode -ne 0 -and $bad.StandardError.ReadToEnd().Contains($invalid)) "accepted invalid $invalid"
        } finally { $bad.Dispose() }
    }
    Write-Output 'PASS explicit on switches and TAA escape hatch'
} finally { [IO.File]::WriteAllText($opt, $savedOpt) }
Add-Content -LiteralPath $opt -Value 'wait_spin_us = 201'
$stub = Start-StubScript ''
Assert-Check ($stub.WaitForExit(10000) -and $stub.ExitCode -ne 0 -and $stub.StandardError.ReadToEnd().Contains('wait_spin_us')) 'accepted invalid spin'
$stub.Dispose()
Write-Output 'PASS failure archiving, invalid wait rejected'
[IO.File]::WriteAllText($opt,'wait_spin_us = 0')
[IO.File]::WriteAllText((Join-Path $root 'Cinder\user.env'),'CINDER_SUBRENDER_WORKERS=6')
$peer = Start-Process -FilePath $runtime -ArgumentList 'other' -WindowStyle Hidden -PassThru
try {
    $stub = Start-StubScript ''
    $native = $asm.GetType('CinderLauncher.NativeMethods')
    $timeout = [Diagnostics.Stopwatch]::StartNew()
    do {
        Start-Sleep -Milliseconds 100
        $ids = $native.GetMethod('GetDescendantProcessIds').Invoke($null,@($stub.Id))
        $child = @(if ($ids.Count) { Get-Process -Id @($ids) -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $runtime } })
    } while (!$child.Count -and $timeout.ElapsedMilliseconds -lt 8000)
    Assert-Check ($child.Count -eq 1) 'stub child missing'
    $asm.GetType('CinderLauncher.GameSession').GetMethod('Stop').Invoke($null,@($stub))
    Assert-Check ($stub.HasExited -and $child[0].HasExited -and !$peer.HasExited) 'stopped wrong session'
    Assert-Check (@(Get-ChildItem (Join-Path $root 'Cinder\logs\sessions') -Filter '*.log').Count -eq 5) 'forced stop archive missing'
    Write-Output 'PASS stopped only owned game, retained peer, script finished archive'
} finally {
    if (!$peer.HasExited) { $peer.Kill() }
    $peer.Dispose()
    $stub.Dispose()
}
# Graceful windowed stop: must wait >3.5s for slow async save flush on WM_CLOSE without force-killing.
$slowMarker = Join-Path $root 'slow-save.ok'
[IO.File]::WriteAllText((Join-Path $root 'Cinder\user.env'), "CINDER_TEST_SLOW_SAVE_MARKER=$slowMarker")
$stub = Start-StubScript ''
try {
    $native = $asm.GetType('CinderLauncher.NativeMethods')
    $timeout = [Diagnostics.Stopwatch]::StartNew()
    $child = @()
    do {
        Start-Sleep -Milliseconds 100
        $ids = $native.GetMethod('GetDescendantProcessIds').Invoke($null,@($stub.Id))
        $child = @(if ($ids.Count) { Get-Process -Id @($ids) -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $runtime -and $_.MainWindowHandle -ne [IntPtr]::Zero } })
    } while (!$child.Count -and $timeout.ElapsedMilliseconds -lt 8000)
    Assert-Check ($child.Count -eq 1) 'windowed slow-save stub missing'
    $asm.GetType('CinderLauncher.GameSession').GetMethod('Stop').Invoke($null,@($stub))
    Assert-Check ($stub.HasExited -and $stub.ExitCode -eq 0) "windowed slow-save stop forced or failed (exit=$($stub.ExitCode))"
    Assert-Check ((Test-Path -LiteralPath $slowMarker) -and ([IO.File]::ReadAllText($slowMarker) -eq 'saved-after-wm-close')) 'slow async save marker missing after graceful stop'
    Write-Output 'PASS graceful windowed stop waited for >3.5s async save flush without force-kill'
} finally {
    $stub.Dispose()
}

[IO.File]::WriteAllText((Join-Path $root 'Cinder\user.env'), 'CINDER_NEAR_TEXTURE_PROTECT=1')
[IO.File]::WriteAllLines($opt,@('near_texture_protect = on','preload_threads = 3','crash_dump = off'))
foreach ($case in '-DiagnoseGpu','-Recovery','') {
    if (!$case) { [IO.File]::WriteAllText((Join-Path $root 'Cinder\user.env'), '') }
    $stub = Start-StubScript $case
    try {
        Assert-Check ($stub.WaitForExit(12000) -and $stub.ExitCode -eq 0) "low-spec fixture $case"
        $expected = switch ($case) {
            '-DiagnoseGpu' { '1,3,unset,1,1,1,1' }
            '-Recovery' { 'unset,3,unset,unset,0,unset,unset' }
            default { '1,3,unset,unset,0,unset,unset' }
        }
        Assert-Check ([IO.File]::ReadAllText($log).Contains("lowSpec=$expected")) "low-spec/diagnostic environment $case"
    } finally { $stub.Dispose() }
}
Write-Output 'PASS low-spec runtime, one-shot DRED, crash dump and Recovery'

# Exercise the actual parameter and child environment with a stub, never the game.
[IO.File]::WriteAllText((Join-Path $root 'Cinder\user.env'), '')
[IO.File]::WriteAllText($opt, 'console_preset = ps5-pro')
$before = Get-Snapshot
foreach ($mode in 'baseline','bvh-high','sun-medium','gi-medium','no-auto-exposure','native') {
    $stub = Start-StubScript "-LightTest $mode"
    try {
        Assert-Check ($stub.WaitForExit(12000) -and $stub.ExitCode -eq 0) "failed lighting run $mode"
        $auto = if ($mode -eq 'no-auto-exposure') { '0' } else { 'unset' }
        Assert-Check ([IO.File]::ReadAllText($log).Contains("lighting=1,$mode,$auto,ps5-pro")) "wrong lighting environment $mode"
        Assert-Check ((Get-Snapshot) -eq $before) "lighting test changed saved settings $mode"
    } finally { $stub.Dispose() }
}
Write-Output 'PASS isolated PS5 Pro lighting controls, exposure and saved settings'

$sdlFolder = Join-Path $bin 'sdl'
$sdlDll = Join-Path $sdlFolder 'SDL3.dll'
[void][IO.Directory]::CreateDirectory($sdlFolder)
function Test-InputRoute([string]$mode, [string]$expected) {
    [IO.File]::WriteAllText($opt, "input = $mode")
    $child = Start-StubScript ''
    try {
        Assert-Check ($child.WaitForExit(12000) -and $child.ExitCode -eq 0) "input failed: $mode"
        Assert-Check ([IO.File]::ReadAllLines($log) -contains "sdl_path=$expected") "SDL path mismatch: $mode"
    } finally { $child.Dispose() }
}
[IO.File]::WriteAllText($sdlDll,'fixture')
foreach ($mode in 'playstation','auto','sdl') { Test-InputRoute $mode $sdlFolder }
foreach ($mode in 'mnk','xbox') { Test-InputRoute $mode 'unset' }
[IO.File]::WriteAllText((Join-Path $root 'Cinder\user.env'), "CINDER_SDL_PATH=$bin")
Test-InputRoute 'playstation' $bin
[IO.File]::WriteAllText((Join-Path $root 'Cinder\user.env'), '')
[IO.File]::Delete($sdlDll)
foreach ($mode in 'playstation','auto') { Test-InputRoute $mode 'unset' }
Write-Output 'PASS isolated input selection, fallback and user override'
