# Parse only complete meter windows. NEXT_CAPTURE counts title presents, not generated frames.
function Get-BenchmarkReport([string]$Path) {
    $samples = New-Object 'Collections.Generic.List[int]'
    $pending = @()
    $draws = 0
    $peak = $hits = $misses = $compile = $code = $null
    $gpu = $cpu = $settings = ''
    $identity = ''
    $removed = $false
    $changed = $false
    $windows = 0
    foreach ($raw in [IO.File]::ReadLines($Path)) {
        $line = $raw -replace '\x1b\[[0-9;]*m',''
        if ($line -match '^gpu\s+(.+)$') { $gpu = ($Matches[1] -split ', \d+ MB')[0] }
        if ($line -match '^cpu\s+(.+)$') { $cpu = $Matches[1] }
        if ($line -match 'shader cache identity (.+)$') { $identity = $Matches[1] }
        if ($line -match '^settings\s+.*options set: (.+)$') { $settings = $Matches[1] }
        if ($line -match '^settings\s+menu:') { $changed = $true }
        if ($line -match 'host GPU (device removed|failure)|device removal:|0x887A000[567]|DXGI_ERROR_DEVICE_') { $removed = $true }
        if ($line -match 'launcher session: .* exit=(-?\d+)') { $code = [int]$Matches[1] }
        if ($line -match "card's own in use (\d+) MB") { $peak = [Math]::Max([int]$peak,[int]$Matches[1]) }
        if ($line -match 'shader_cache_hits=(\d+) shader_cache_misses=(\d+)') {
            $hits = [long]$Matches[1]
            $misses = [long]$Matches[2]
        }
        if ($line -match 'menu driver calls complete=true wall_ms=(\d+)') { $compile = [long]$Matches[1] }
        if ($line -match 'next sample: .* count=(\d+) .*intervals_us=\[([0-9, ]+)\]') {
            $count = [int]$Matches[1]
            $pending = [int[]]($Matches[2] -split ',\s*')
            if ($count -ne $pending.Length -or $pending -contains 0) { $pending = @() }
            $draws = 0
        }
        if ($line -match '(\d+) draws/frame;') { $draws = [int]$Matches[1] }
        if ($line -match 'record priority: previous window .*in_world=(true|false)') {
            if ($Matches[1] -eq 'true' -and $draws -ge 3000 -and $pending.Length) {
                $samples.AddRange([int[]]$pending)
                $windows++
            }
            $pending = @()
        }
    }
    $n = $samples.Count
    $avg = $low = $low01 = $p99 = $hit = $seconds = $null
    if ($n) {
        $samples.Sort()
        $seconds = ($samples | Measure-Object -Sum).Sum / 1000000
        $avg = [math]::Round($n / $seconds, 2)
        $p99 = [math]::Round($samples[[int][math]::Ceiling($n * 0.99) - 1] / 1000, 3)
        foreach ($denominator in 100,1000) {
            if ($n -lt $denominator) { continue }
            $k = [int][math]::Ceiling($n / $denominator)
            $sum = ($samples.GetRange(($n - $k),$k) | Measure-Object -Sum).Sum
            $rate = [math]::Round(1000000 * $k / $sum, 2)
            if ($denominator -eq 100) { $low = $rate } else { $low01 = $rate }
        }
    }
    if (($hits + $misses) -gt 0) { $hit = [math]::Round(100 * $hits / ($hits + $misses), 2) }
    [pscustomobject][ordered]@{
        Frames=$n; Windows=$windows; Seconds=$seconds; FPS=$avg; Low1=$low; Low01=$low01
        P99ms=$p99; PeakVramMB=$peak; MenuDriverMs=$compile; ShaderHits=$hits; ShaderMisses=$misses
        HitPct=$hit; DeviceRemoved=$removed; ExitCode=$code; ChangedInMenu=$changed
        Valid=($code -eq 0 -and !$removed -and !$changed -and $n -ge 100)
        GPU=$gpu; CPU=$cpu; Settings=$settings; CacheIdentity=$identity
    }
}
