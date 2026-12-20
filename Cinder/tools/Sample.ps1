# Failure of this optional low-rate sampler never owns the game process or its wait.
param([int]$TargetId, [string]$Csv)
$ErrorActionPreference='Stop'
$p = Get-Process -Id $TargetId
try {
    'utc,cpu_ms,threads,ready,running,waiting,private_b' | Set-Content -LiteralPath $Csv -Encoding ASCII
    while (!$p.WaitForExit(1000)) {
        $p.Refresh()
        if ($p.HasExited) { break }
        $ready = $running = $waiting = 0
        $threads = $p.Threads
        foreach ($thread in $threads) {
            switch ([int]$thread.ThreadState) {
                1 { $ready++ }
                2 { $running++ }
                5 { $waiting++ }
            }
        }
        $utc = [DateTime]::UtcNow.ToString('o')
        $ms = [long]$p.TotalProcessorTime.TotalMilliseconds
        "$utc,$ms,$($threads.Count),$ready,$running,$waiting,$($p.PrivateMemorySize64)" | Add-Content -LiteralPath $Csv -Encoding ASCII
    }
} finally { $p.Dispose() }
