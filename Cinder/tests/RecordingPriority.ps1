# Exercise the main launcher environment -> launch.ps1 -> runtime chain with isolated stubs.
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$dir = Join-Path $env:TEMP ('lp-test-' + [guid]::NewGuid().ToString('N'))
$bin = Join-Path $dir 'Cinder\bin'
$game = Join-Path $dir 'stub game'
New-Item -ItemType Directory -Path $bin,$game | Out-Null
Copy-Item -LiteralPath "$repo\bin\launch.ps1" -Destination $bin
[IO.File]::WriteAllText("$dir\Cinder\game-dir.txt",$game)
[IO.File]::WriteAllText("$dir\Cinder\user.env","CINDER_SUBRENDER_WORKERS=6")
[IO.File]::WriteAllText("$game\game_scarlett_master.exe","stub")
$source = @'
using System;
using System.Diagnostics;
using System.IO;
class Stub {
    static int Main(string[] args) {
        string path = System.Reflection.Assembly.GetExecutingAssembly().Location;
        if (args.Length == 0) {
            var info = new ProcessStartInfo("powershell.exe", "-NoProfile -ExecutionPolicy Bypass -File Cinder\\bin\\launch.ps1");
            info.UseShellExecute = false;
            info.CreateNoWindow = true;
            var child = Process.Start(info);
            child.WaitForExit();
            File.WriteAllText("done", child.ExitCode.ToString());
            return child.ExitCode;
        }
        Console.WriteLine("stub=" + Path.GetFileName(path) + " mode=" + Environment.GetEnvironmentVariable("CINDER_OPT_RECORD_PRIORITY") + " workers=" + Environment.GetEnvironmentVariable("CINDER_SUBRENDER_WORKERS"));
        Console.WriteLine("warm=" + Environment.GetEnvironmentVariable("CINDER_AMD_NEIGHBOR_WARM"));
        if (Environment.GetEnvironmentVariable("CINDER_PRELOAD_SAFE_ENTRY") == "1") {
            if (Environment.GetEnvironmentVariable("CINDER_OPT_RECORD_PRIORITY") != "on" ||
                Environment.GetEnvironmentVariable("CINDER_AMD_NEIGHBOR_WARM") != "0" ||
                Path.GetFileName(path) != "cinder.exe") return 95;
            string choice = Environment.GetEnvironmentVariable("STUB_WARM_CASE");
            string count = Path.Combine(Path.GetDirectoryName(path), choice + ".txt");
            File.AppendAllText(count, "x");
            Console.Error.WriteLine("safe entry: menu driver calls complete=true wall_ms=90000 calls=123 slow=32");
            if (choice == "normal" || choice == "main" || (choice == "cold" && File.ReadAllText(count).Length == 2)) return 0;
            if (choice == "drain") return 74;
            if (choice != "unrelated") Console.Error.WriteLine("safe entry: cold hold drained before input made=1 driver_us="+(choice=="short"?"119999999":"120000000"));
            if (choice == "gpu") Console.Error.WriteLine("cinder: host GPU failure: test");
            return 73;
        }
        if (Environment.GetEnvironmentVariable("CINDER_OPT_RECORD_PRIORITY") == "ab")
            Console.Error.WriteLine("cinder: host GPU failure: a host command list did not reset (0x887A0005); device removed: (0x887A0006)");
        System.Threading.Thread.Sleep(250);
        return 0;
    }
}
'@
$launcher = Join-Path $dir 'CinderLauncher.exe'
Add-Type -TypeDefinition $source -OutputAssembly $launcher -OutputType ConsoleApplication
Copy-Item -LiteralPath $launcher -Destination "$bin\cinder.exe"
$build="$dir\Cinder\BUILD.txt"
& (Join-Path $PSScriptRoot 'MainlineFixture.ps1') -Bin $bin
$env:CPU4_WARM_TEST=$env:CPU3_RECORD_TEST=$null
$env:CINDER_OPT_RECORD_PRIORITY='off'
$env:STUB_WARM_CASE='main'
$log = "$dir\Cinder\logs\play.log"
foreach ($mode in @('ab','off','on','')) {
    $values="CINDER_SUBRENDER_WORKERS=6`n"
    if ($mode) { $values+="CINDER_OPT_RECORD_PRIORITY=$mode`nCINDER_PRELOAD_SAFE_ENTRY=0`n" }
    [IO.File]::WriteAllText("$dir\Cinder\user.env",$values)
    $priority = if ($mode) { $mode } else { 'on' }
    Start-Process -FilePath $launcher -WorkingDirectory $dir -WindowStyle Hidden -Wait
    $expected = "stub=cinder.exe mode=$priority workers=6"
    $limit = [Diagnostics.Stopwatch]::StartNew()
    while (!(Test-Path "$dir\done") -and $limit.ElapsedMilliseconds -lt 15000) { Start-Sleep -Milliseconds 100 }
    if ((Get-Content "$dir\done") -ne '0' -or !(Select-String -LiteralPath $log -SimpleMatch $expected -Quiet)) {
        throw "mode mismatch $expected"
    }
    Move-Item -LiteralPath "$dir\done" -Destination "$dir\done-$mode.txt"
    Write-Output "PASS $expected"
}
if (@(Get-ChildItem "$dir\Cinder\logs\sessions" -Filter '*.log').Count -ne 4) {throw 'bad archive count'}
$hang = Join-Path $dir 'Cinder\logs\last-gpu-hang.log'
if (!(Select-String -LiteralPath $hang -SimpleMatch 'a host command list did not reset' -Quiet)) {
    throw 'command-list reset failure not retained across successful launches'
}
Write-Output 'PASS GPU failure retained after subsequent sessions'
foreach ($name in 'CPU3_RECORD_TEST','CPU4_WARM_TEST') {
    Set-Item -LiteralPath "env:$name" -Value 'invalid'
    try {
        & "$bin\launch.ps1" *> $null
        throw "invalid selector accepted"
    } catch {
        if ($_.Exception.Message -notlike '*Retired CPU3/CPU4*') {throw}
    } finally { Remove-Item -LiteralPath "env:$name" }
}
Write-Output 'PASS retired modes rejected'
foreach ($value in '1','0') {
    [IO.File]::WriteAllText("$dir\Cinder\user.env","CINDER_SUBRENDER_WORKERS=6`nCINDER_PRELOAD_SAFE_ENTRY=0`nCINDER_AMD_NEIGHBOR_WARM=$value")
    Start-Process -FilePath $launcher -WorkingDirectory $dir -WindowStyle Hidden -Wait
    if ((Get-Content "$dir\done") -ne '0' -or
        !(Select-String -LiteralPath $log -SimpleMatch 'stub=cinder.exe mode=on workers=6' -Quiet) -or
        !(Select-String -LiteralPath $log -SimpleMatch "warm=$value" -Quiet)) { throw 'warm override mismatch' }
    Move-Item -LiteralPath "$dir\done" -Destination "$dir\done-warm-$value.txt"
}
[IO.File]::WriteAllText("$dir\Cinder\user.env","CINDER_SUBRENDER_WORKERS=6")
foreach ($test in @('normal','cold','twice','gpu','unrelated','drain','short')) {
    $env:STUB_WARM_CASE = $test
    $before = @(Get-ChildItem "$dir\Cinder\logs\sessions" -Filter '*.log').Count
    $p = Start-Process -FilePath $launcher -WorkingDirectory $dir -WindowStyle Hidden -PassThru
    if (!$p.WaitForExit(15000)) { throw 'main launcher timeout' }
    $limit = [Diagnostics.Stopwatch]::StartNew()
    while (!(Test-Path "$dir\done") -and $limit.ElapsedMilliseconds -lt 20000) { Start-Sleep -Milliseconds 100 }
    $code = if ($test -in @('normal','cold')) {0} elseif ($test -eq 'drain') {74} else {73}
    $expected = if ($test -in @('cold','twice')) {2} else {1}
    $after = @(Get-ChildItem "$dir\Cinder\logs\sessions" -Filter '*.log').Count
    if ((Get-Content "$dir\done") -ne "$code" -or (Get-Item "$bin\$test.txt").Length -ne $expected -or
        $after - $before -ne $expected) { throw "unexpected main session: $test" }
    Move-Item -LiteralPath "$dir\done" -Destination "$dir\done-$test.txt"
    Write-Output "PASS main $test starts=$expected exit=$code"
}


$all = @(Get-ChildItem "$dir\Cinder\logs\sessions" -File)
foreach ($part in 'session.txt','stdout.log','stderr.log') {
    if (@(Get-ChildItem "$dir\Cinder\logs\raw" -Recurse -Filter $part).Count -ne $all.Count) { throw "lost $part" }
}
[IO.File]::AppendAllText("$bin\cinder.exe","changed")
try {
    & "$bin\launch.ps1" *> $null
    throw 'edited main binary accepted'
} catch {
    if ($_.Exception.Message -notlike '*EXE and BUILD do not match*') {throw}
}
Write-Output "PASS $($all.Count) raw pairs and archives, changed runtime rejected"
