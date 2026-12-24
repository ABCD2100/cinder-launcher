# Windows PowerShell 5.1, isolated stub only. No game or SDK required.
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$root = Join-Path ([IO.Path]::GetTempPath()) ('cinder-bench-' + [guid]::NewGuid().ToString('N'))
$bin = Join-Path $root 'bin'
$tool = Join-Path $root 'tools\Benchmark.ps1'
$daily = Join-Path $root 'data\7952987A'
$results = Join-Path $root 'runs\benchmarks'
function Check($ok, $message) { if (!$ok) { throw $message } }
function Invoke-Stub([string[]]$Flags, [bool]$ExpectSuccess, [string]$ScriptPath=$tool) {
    $info = New-Object Diagnostics.ProcessStartInfo
    $info.FileName = Join-Path $PSHOME 'powershell.exe'
    $info.Arguments = '-NoProfile -NonInteractive -ExecutionPolicy Bypass -File "' + $ScriptPath + '" ' + ($Flags -join ' ')
    $info.WorkingDirectory = $root
    $info.UseShellExecute = $false
    $info.RedirectStandardError = $true
    $info.CreateNoWindow = $true
    $proc = [Diagnostics.Process]::Start($info)
    try {
        $errText = $proc.StandardError.ReadToEnd()
        $proc.WaitForExit()
        Check (($proc.ExitCode -eq 0) -eq $ExpectSuccess) "Unexpected exit $($proc.ExitCode) $Flags $errText"
    } finally { $proc.Dispose() }
}
try {
    foreach ($path in "$bin\shader-replace","$root\tools",$daily,"$root\cache","$root\game") {
        [void][IO.Directory]::CreateDirectory($path)
    }
    Copy-Item -LiteralPath "$repo\tools\Benchmark.ps1","$repo\tools\BenchmarkReport.ps1" -Destination "$root\tools"
    Copy-Item -LiteralPath "$repo\bin\launch.ps1" -Destination $bin
    foreach ($path in "$daily\save","$daily\settings.ini","$bin\shader-replace\file.views","$bin\shader-replace\file.interface","$root\game\game_scarlett_master.exe") {
        [IO.File]::WriteAllText($path,'stub')
    }
    [IO.File]::WriteAllText("$root\game-dir.txt","$root\game")
    $config = "pause_menu = on" + [Environment]::NewLine + "physical_keys = on" + [Environment]::NewLine + "large_pages = on"
    [IO.File]::WriteAllText("$root\options.ini",$config)
    $source = @'
using System;
using System.IO;
using System.Linq;
public class Stub {
    static string Env(string s) { return Environment.GetEnvironmentVariable(s); }
    public static int Main() {
        if(Env("CINDER_PAUSE_MENU")!="1" || Env("CINDER_PHYSICAL_KEYS")!="1" || Env("CINDER_LARGE_PAGES")!="1") return 9;
        if(Env("NEXT_CAPTURE")!="1") {
            Console.WriteLine("retry="+Env("CINDER_D3D12_DRED")+Env("CINDER_GPU_PROGRESS")+Env("CINDER_GUARD_MESH_INDIRECT"));
            return 0;
        }
        if(Env("CINDER_NO_MODS")!="1" || Env("CINDER_TRAINER")!="0") return 8;
        var wd=Directory.GetCurrentDirectory();
        var data=Env("CINDER_DATA_DIR");
        if(data!=Path.Combine(wd,"data") || File.Exists(Path.Combine(data,@"7952987A\save"))) return 7;
        if(!File.Exists(@"bin\shader-replace\file.views") || !File.Exists(@"bin\shader-replace\file.interface")) return 6;
        File.WriteAllText(Path.Combine(data,@"7952987A\settings.ini"),"isolated");
        var marker=Path.Combine(Env("CINDER_CACHE_DIR"),"marker");
        if(File.Exists(marker)!=wd.EndsWith("warm")) return 5;
        File.WriteAllText(marker,"ok");
        Console.WriteLine("gpu    Sample GPU, 8000 MB");
        Console.WriteLine("cpu    Sample CPU");
        Console.WriteLine("shader cache identity status=warm");
        Console.WriteLine("shader_cache_hits=90 shader_cache_misses=10");
        Console.WriteLine("menu driver calls complete=true wall_ms=750");
        Console.WriteLine("card's own in use 7000 MB");
        foreach(bool world in new[]{false,true}) {
            Console.WriteLine("next sample: pid=1 end_us=0 count=1000 sizes=[] intervals_us=["+
                string.Join(", ",Enumerable.Repeat("10000",999))+", 20000]");
            Console.WriteLine("5000 draws/frame; dropped per frame: 0");
            Console.WriteLine("record priority: previous window (requested) in_world="+world.ToString().ToLower());
        }
        return 0;
    }
}
'@
    Add-Type -TypeDefinition $source -OutputAssembly "$bin\cinder.exe" -OutputType ConsoleApplication
    & "$PSScriptRoot\MainlineFixture.ps1" -Bin $bin
    Invoke-Stub @('-Phase','warm') $false
    Invoke-Stub @('-Phase','cold') $true
    # A synthetic historical result is sufficient to exercise comparison.
    # The real control executable must still match the distribution hash.
    $sample = (Get-ChildItem -Path "$results\pair-*\cold\result.json" -File).FullName
    $control = [IO.File]::ReadAllText($sample) | ConvertFrom-Json
    $control.Build = 'control'
    $control.Pair = 'pair-' + [guid]::NewGuid().ToString('N')
    $control.FPS = 90
    $control.P99ms = 12
    $history = Join-Path $results "$($control.Pair)\cold"
    [void][IO.Directory]::CreateDirectory($history)
    [IO.File]::WriteAllText("$history\result.json",($control | ConvertTo-Json))
    [IO.File]::WriteAllText("$daily\settings.ini",'changed')
    Invoke-Stub @('-Phase','warm') $false
    [IO.File]::WriteAllText("$daily\settings.ini",'stub')
    Invoke-Stub @('-Phase','warm') $true
    Invoke-Stub @('-Phase','warm') $false
    $rows = @(Import-Csv "$results\summary.csv" | Where-Object Build -eq 'candidate')
    Check ($rows.Count -eq 2 -and $rows[0].Pair -eq $rows[1].Pair) 'cold/warm mismatch'
    Check ([double]$rows[0].FpsDeltaPct -eq 11 -and [double]$rows[0].P99DeltaMs -eq -2 -and !$rows[1].ControlPair) 'wrong comparison'
    $dir = Join-Path $results $rows[0].Pair
    $item = [IO.File]::ReadAllText("$dir\cold\result.json") | ConvertFrom-Json
    Check ($item.Valid -and $item.Frames -eq 1000 -and $item.FPS -eq 99.9 -and $item.Low1 -eq 90.91 -and $item.Low01 -eq 50 -and $item.P99ms -eq 10) 'unexpected timing'
    Check ($item.HitPct -eq 90 -and $item.MenuDriverMs -eq 750 -and $item.PeakVramMB -eq 7000 -and $item.CacheIdentity -eq 'status=warm') 'bad counters'
    Check ([IO.File]::ReadAllText("$daily\settings.ini") -eq 'stub' -and !(Test-Path "$root\cache\marker") -and !(Test-Path "$root\logs")) 'touched daily data'
    . "$root\tools\BenchmarkReport.ps1"
    $log = "$dir\cold\logs\play.log"
    [IO.File]::AppendAllText($log,"device removal: 0x887A0006" + [Environment]::NewLine)
    Check (!(Get-BenchmarkReport $log).Valid) 'accepted device loss'
    Invoke-Stub @('-DiagnoseGpu') $true "$bin\launch.ps1"
    $log = "$root\logs\play.log"
    Check ((Select-String -LiteralPath $log 'retry=111' -Quiet) -and (Select-String -LiteralPath $log 'diagnostic_retry=1' -Quiet)) 'missing diagnostics'
    Invoke-Stub @() $true "$bin\launch.ps1"
    Check (!(Select-String -LiteralPath $log 'retry=111|diagnostic_retry=1' -Quiet)) 'diagnostics leaked'
    [IO.File]::WriteAllText("$root\options.ini","physical_keys = invalid")
    Invoke-Stub @() $false "$bin\launch.ps1"
    Write-Host 'Benchmark isolation, invalid input, metrics and one-shot diagnostics passed.'
} finally {
    if ((Test-Path -LiteralPath $root) -and (Resolve-Path -LiteralPath $root).Path -eq $root -and
        (Split-Path $root -Parent) -eq ([IO.Path]::GetTempPath()).TrimEnd('\') -and (Split-Path $root -Leaf) -match '^cinder-bench-[a-f0-9]{32}$') {
        Remove-Item -LiteralPath $root -Recurse -Force
    }
}
