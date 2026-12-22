# Main launcher: -SeriesS selects Series S instead of Series X.
# -Intro keeps the intro; -Preload warms known pipelines and exits.
# The launcher writes game-dir.txt. Defaults are read from options.ini.
# Saves and cache stay local. Raw streams are archived after process exit.
param(
    [switch]$Intro,
    [switch]$SeriesS,
    [ValidateSet('auto', 'mnk', 'sdl', 'xbox', 'playstation')][string]$InputMode,
    [ValidateSet('auto', 'keys', 'xbox', 'playstation')][string]$Prompts,
    [ValidateRange(1, 8)][int]$CompileThreads,
    [switch]$Preload
)
$ErrorActionPreference = 'Stop'
$bin = $PSScriptRoot
$here = Split-Path -Parent $bin

$gameFile = Join-Path $here 'game-dir.txt'
if (-not (Test-Path -LiteralPath $gameFile)) { throw 'no game-dir.txt: select a game folder in the main launcher first' }
$gameDir = ([string](Get-Content -LiteralPath $gameFile -Encoding UTF8 -TotalCount 1)).Trim()
if (-not [System.IO.Path]::IsPathRooted($gameDir)) { $gameDir = [System.IO.Path]::GetFullPath((Join-Path $here $gameDir)) }
$title = Join-Path $gameDir 'game_scarlett_master.exe'
if (-not (Test-Path -LiteralPath $title -PathType Leaf)) { throw "no game at ${title}: check the game folder in the main launcher" }

# options.ini: `key = value` lines, `;` starts a comment. A key left out keeps the value below.
$ini = Join-Path $here 'options.ini'
$framePacingExplicit = $false
$opt = @{
    frame_rate = 'default'
    stream_budget = 'default'
    card_budget = 'default'
    fsr_fg_version = 'default'
    fsr_proxy = 'off'
    input = 'auto'
    prompts = 'auto'
    preload_threads = 'default'
    gpu_queue = 'single'
    low_ram_guard = 'off'
    even_pacing = 'on'
    d3d12_dred = 'off'
    pack_copies = 'off'
    owned_slab = 'on'
    hdr = 'off'
    session_watch = 'off'
    residency_alias_pool = 'off'
    cpu_priority = 'abovenormal'
    display_mode = 'borderless'
    pipeline_wait_ms = '8'
    keep_world_load = 'on'
    wait_spin_us = '50'
    audio_lock = 'on'
    dstorage_staging_mb = '128'
    kept_mips_mb = 'default'
    hide_pipeline_banner = 'off'
    subrender_tls_cache = 'on'
    record_priority_level = '2'
    copy_enhanced_barrier = 'auto'
    rt_update_cache = 'on'
    staging_gpu_upload = 'off'
    cull_area_f64 = 'off'
    engine_pools = 'off'
    engine_fixes = 'off'
    hair_tile_shadows = 'off'
    small_light_occlusion = 'off'
    native_jobs = 'off'
    fence_polls = 'off'
    lighting_front = 'off'
    upscaler_keep_taa = 'off'
    amd_fast_fp = 'auto'
    native_fp16 = 'auto'
    retire_hold_heaps = 'auto'
    dstorage_priority = 'auto'
    subrender_order = 'on'
    async_gamesave = 'on'
    warm_compute = 'on'
    gi_reflect_fix = 'on'
    amd_plain_branches = 'on'
    mesh_link = 'on'
    heap_nonuniform = 'default'
    dualsense_triggers = 'auto'
    dualsense_trigger_style = 'auto'
    dualsense_haptics = 'auto'
    dualsense_speaker = 'auto'
    dualsense_speaker_db = 'auto'
    dualsense_police_radio = 'auto'
    dualsense_lowpass = 'auto'
    dualsense_speed_limiter = 'auto'
    anisotropy = 'default'
    dualsense_trigger_l2 = 'same'
    dualsense_trigger_r2 = 'same'
    tree_trace = 'off'
    tree_handoff = 'off'
    tree_lod_scale = '1'
    tree_request_margin = 'auto'
    gpu_progress = 'off'
    stream_trace = 'off'
    precompile_guard = 'auto'
    dstorage_budget = 'auto'
    staging_pool_mb = 'auto'
    staging_threshold_mb = 'auto'
    frame_pacing = 'adaptive'
    swapchain_buffers = '3'
    rt_stage_post_build = 'auto'
    placed_unmap_evict = 'on'
    record_pool = 'on'
    d16_depth_bias = 'on'
    mvfg_interface = 'off'
    xefg_mult = '2'
    xefg_unlock = 'off'
    xefg_pacing = 'off'
    fsr_version = 'auto'
    driver_cache_warm = 'auto'
    crash_dump = 'on'
}
if (Test-Path -LiteralPath $ini) {
    foreach ($line in Get-Content -LiteralPath $ini -Encoding UTF8) {
        $t = ($line -replace '[;#].*$', '').Trim()
        if (-not $t) { continue }
        $k, $v = $t -split '=', 2 | ForEach-Object { $_.Trim().ToLowerInvariant() }
        if ($null -eq $v -or -not $opt.ContainsKey($k)) {
            Write-Warning "${ini}: skipped, not an option of this version: $line"
            continue
        }
        if ($k -eq 'frame_pacing') { $script:framePacingExplicit = $true }
        $opt[$k] = $v
    }
}
if ($opt['frame_rate'] -notin 'default', '30', '40', '60', '120', '240') {
    throw "${ini}: frame_rate is default, 30, 40, 60, 120 or 240, not $($opt['frame_rate'])"
}
foreach ($key in 'stream_budget', 'card_budget') {
    $budget = $opt[$key]
    if ($budget -ne 'default' -and ($budget -notmatch '^[1-9][0-9]{0,6}$' -or [int]$budget -gt 1048576)) {
        throw "${ini}: $key must be default or 1 to 1048576 MiB, not $budget"
    }
}
if ($opt['fsr_fg_version'] -notmatch '^(default|[0-9]+(\.[0-9]+){0,2})$') {
    throw "${ini}: fsr_fg_version is default or a version (as 3.1), not $($opt['fsr_fg_version'])"
}
if ($opt['fsr_proxy'] -notin 'on', 'off') {
    throw "${ini}: fsr_proxy must be on or off"
}
if ($opt['input'] -notin 'auto', 'mnk', 'sdl', 'xbox', 'playstation') {
    throw "${ini}: input must be auto, mnk, sdl, xbox or playstation"
}
if ($opt['prompts'] -notin 'auto', 'keys', 'xbox', 'playstation') {
    throw "${ini}: prompts must be auto, keys, xbox or playstation"
}
if ($opt['preload_threads'] -notmatch '^(default|[1-8])$') {
    throw "${ini}: preload_threads must be default or 1 to 8"
}
if ($opt['gpu_queue'] -notin 'single', 'default') {
    throw "${ini}: gpu_queue must be single or default"
}
if ($opt['low_ram_guard'] -notin 'on', 'off') {
    throw "${ini}: low_ram_guard must be on or off"
}
if ($opt['even_pacing'] -notin 'on', 'off') {
    throw "${ini}: even_pacing must be on or off"
}
if ($opt['frame_pacing'] -notin 'adaptive', 'even', 'off') {
    throw "${ini}: frame_pacing must be adaptive, even or off"
}
if ($opt['swapchain_buffers'] -notin '2', '3', '4') {
    throw "${ini}: swapchain_buffers must be 2, 3 or 4"
}
if ($opt['rt_stage_post_build'] -notin 'auto', 'on', 'off') {
    throw "${ini}: rt_stage_post_build must be auto, on or off"
}
foreach ($k in 'placed_unmap_evict', 'record_pool', 'd16_depth_bias', 'mvfg_interface', 'xefg_unlock', 'xefg_pacing', 'crash_dump') {
    if ($opt[$k] -notin 'on', 'off') {
        throw "${ini}: $k must be on or off"
    }
}
if ($opt['xefg_mult'] -notin '2', '3', '4', '6') {
    throw "${ini}: xefg_mult must be 2, 3, 4 or 6"
}
if ($opt['fsr_version'] -notin 'auto', '3', '4') {
    throw "${ini}: fsr_version must be auto, 3 or 4"
}
if ($opt['driver_cache_warm'] -notin 'auto', 'on', 'off') {
    throw "${ini}: driver_cache_warm must be auto, on or off"
}
if ($opt['d3d12_dred'] -notin 'on', 'off') {
    throw "${ini}: d3d12_dred must be on or off"
}
if ($opt['pack_copies'] -notin 'default', 'on', 'off') {
    throw "${ini}: pack_copies must be default, on or off"
}
if ($opt['owned_slab'] -notin 'on', 'off') {
    throw "${ini}: owned_slab must be on or off"
}
if ($opt['hdr'] -notin 'on', 'off') {
    throw "${ini}: hdr must be on or off"
}
if ($opt['session_watch'] -notin 'on', 'off') {
    throw "${ini}: session_watch must be on or off"
}
if ($opt['residency_alias_pool'] -notin 'on', 'off') {
    throw "${ini}: residency_alias_pool must be on or off"
}
if ($opt['cpu_priority'] -notin 'normal', 'abovenormal', 'high') {
    throw "${ini}: cpu_priority must be normal, abovenormal or high"
}
if ($opt['display_mode'] -notin 'default', 'borderless', 'windowed') {
    throw "${ini}: display_mode must be default, borderless or windowed"
}
if ($opt['pipeline_wait_ms'] -notmatch '^(0|[1-9][0-9]{0,3})$') {
    throw "${ini}: pipeline_wait_ms must be 0 or a positive integer (ms)"
}
if ($opt['keep_world_load'] -notin 'on', 'off') {
    throw "${ini}: keep_world_load must be on or off"
}
if ($opt['wait_spin_us'] -notmatch '^(0|[1-9][0-9]{0,2})$' -or [int]$opt['wait_spin_us'] -gt 200) {
    throw "${ini}: wait_spin_us must be 0 to 200"
}
if ($opt['audio_lock'] -notin 'on', 'off') {
    throw "${ini}: audio_lock must be on or off"
}
if ($opt['dstorage_staging_mb'] -ne 'default' -and ($opt['dstorage_staging_mb'] -notmatch '^[1-9][0-9]{0,2}$' -or [int]$opt['dstorage_staging_mb'] -lt 16 -or [int]$opt['dstorage_staging_mb'] -gt 512)) {
    throw "${ini}: dstorage_staging_mb must be default or 16 to 512"
}
if ($opt['kept_mips_mb'] -ne 'default' -and ($opt['kept_mips_mb'] -notmatch '^(0|[1-9][0-9]{0,4})$' -or [int]$opt['kept_mips_mb'] -gt 16384)) {
    throw "${ini}: kept_mips_mb must be default or 0 to 16384"
}
if ($opt['hide_pipeline_banner'] -notin 'on', 'off') {
    throw "${ini}: hide_pipeline_banner must be on or off"
}
if ($opt['subrender_tls_cache'] -notin 'on', 'off') {
    throw "${ini}: subrender_tls_cache must be on or off"
}
if ($opt['record_priority_level'] -notin '2', '1') {
    throw "${ini}: record_priority_level must be 2 or 1"
}
if ($opt['copy_enhanced_barrier'] -notin 'auto', 'off', 'on') {
    throw "${ini}: copy_enhanced_barrier must be auto, off or on"
}
if ($opt['rt_update_cache'] -notin 'on', 'off') {
    throw "${ini}: rt_update_cache must be on or off"
}
if ($opt['staging_gpu_upload'] -notin 'on', 'off') {
    throw "${ini}: staging_gpu_upload must be on or off"
}
if ($opt['amd_fast_fp'] -notin 'auto', 'safe', 'full', 'off') {
    throw "${ini}: amd_fast_fp must be auto, safe, full or off"
}
if ($opt['native_fp16'] -notin 'auto', 'on', 'fast', 'off') {
    throw "${ini}: native_fp16 must be auto, on, fast or off"
}
if ($opt['retire_hold_heaps'] -notin 'auto', 'on', 'off') {
    throw "${ini}: retire_hold_heaps must be auto, on or off"
}
if ($opt['dstorage_priority'] -notin 'auto', 'normal', 'below') {
    throw "${ini}: dstorage_priority must be auto, normal or below"
}
if ($opt['subrender_order'] -notin 'on', 'off') {
    throw "${ini}: subrender_order must be on or off"
}
if ($opt['async_gamesave'] -notin 'on', 'off') {
    throw "${ini}: async_gamesave must be on or off"
}
if ($opt['warm_compute'] -notin 'on', 'off') {
    throw "${ini}: warm_compute must be on or off"
}
if ($opt['gi_reflect_fix'] -notin 'on', 'off') {
    throw "${ini}: gi_reflect_fix must be on or off"
}
if ($opt['amd_plain_branches'] -notin 'on', 'off') {
    throw "${ini}: amd_plain_branches must be on or off"
}
if ($opt['mesh_link'] -notin 'on', 'off') {
    throw "${ini}: mesh_link must be on or off"
}
if ($opt['heap_nonuniform'] -notmatch '^(default|on|off|((default|(0x)?[0-9a-f]{16})(\s*,\s*(default|(0x)?[0-9a-f]{16}))*))$') {
    throw "${ini}: heap_nonuniform must be default, on, off, or comma-separated 16-hex-digit hashes"
}
if ($opt['dualsense_triggers'] -notin 'auto', 'on', 'off') {
    throw "${ini}: dualsense_triggers must be auto, on or off"
}
if ($opt['dualsense_trigger_style'] -notin 'auto', 'enhanced', 'game', 'off') {
    throw "${ini}: dualsense_trigger_style must be auto, enhanced, game or off"
}
if ($opt['dualsense_haptics'] -notin 'auto', 'on', 'off') {
    throw "${ini}: dualsense_haptics must be auto, on or off"
}
if ($opt['dualsense_speaker'] -notin 'auto', 'on', 'off') {
    throw "${ini}: dualsense_speaker must be auto, on or off"
}
if ($opt['dualsense_speaker_db'] -notin 'auto', '-12', '-6', '-3', '0', '3', '6') {
    throw "${ini}: dualsense_speaker_db must be auto, -12, -6, -3, 0, 3 or 6"
}
if ($opt['dualsense_police_radio'] -notin 'auto', 'on', 'off') {
    throw "${ini}: dualsense_police_radio must be auto, on or off"
}
if ($opt['dualsense_lowpass'] -notin 'auto', 'on', 'off') {
    throw "${ini}: dualsense_lowpass must be auto, on or off"
}
if ($opt['dualsense_speed_limiter'] -notin 'auto', 'on', 'off') {
    throw "${ini}: dualsense_speed_limiter must be auto, on or off"
}
if ($opt['anisotropy'] -notin 'default', 'off', '2x', '4x', '8x', '16x', '2', '4', '8', '16') {
    throw "${ini}: anisotropy must be default, off, 2x, 4x, 8x or 16x"
}
foreach ($key in 'dualsense_trigger_l2', 'dualsense_trigger_r2') {
    if ($opt[$key] -notin 'same', 'strong', 'medium', 'weak', 'off') {
        throw "${ini}: $key must be same, strong, medium, weak or off"
    }
}
foreach ($key in 'tree_trace', 'tree_handoff', 'gpu_progress', 'stream_trace') {
    if ($opt[$key] -notin 'on', 'off') {
        throw "${ini}: $key must be on or off"
    }
}
if ($opt['precompile_guard'] -notin 'auto', 'on', 'off') {
    throw "${ini}: precompile_guard must be auto, on or off"
}
if ($opt['tree_lod_scale'] -notmatch '^(?:[1-9]|10)$') {
    throw "${ini}: tree_lod_scale must be an integer from 1 to 10"
}
$margin = $opt['tree_request_margin']
if ($margin -ne 'auto' -and ($margin -notmatch '^(?:0|[1-9][0-9]?)(?:\.[0-9]+)?$' -or
        [double]::Parse($margin, [Globalization.CultureInfo]::InvariantCulture) -gt 20)) {
    throw "${ini}: tree_request_margin must be auto or a number from 0 to 20 metres"
}
if ($opt['dstorage_budget'] -notin 'auto', '3', '4') {
    throw "${ini}: dstorage_budget must be auto, 3 or 4"
}
if ($opt['staging_pool_mb'] -notin 'auto', '16', '32') {
    throw "${ini}: staging_pool_mb must be auto, 16 or 32 MiB"
}
if ($opt['staging_threshold_mb'] -notin 'auto', '4', '16') {
    throw "${ini}: staging_threshold_mb must be auto, 4 or 16 MiB"
}
foreach ($key in 'cull_area_f64', 'engine_pools', 'engine_fixes', 'hair_tile_shadows', 'small_light_occlusion', 'native_jobs', 'fence_polls', 'lighting_front', 'upscaler_keep_taa') {
    if ($opt[$key] -notin 'on', 'off') { throw "${ini}: $key must be on or off" }
}
if (-not $InputMode) { $InputMode = $opt['input'] }
if (-not $Prompts) { $Prompts = $opt['prompts'] }
$workers = if ($CompileThreads) { [string]$CompileThreads } else { $opt['preload_threads'] }

$sdlDir = Join-Path $bin 'sdl'
if ($InputMode -eq 'sdl' -and -not (Test-Path -LiteralPath (Join-Path $sdlDir 'SDL3.dll') -PathType Leaf)) {
    throw 'SDL input needs bin\sdl\SDL3.dll from the official Windows x64 SDL 3.4 release.'
}

# Never select an old sibling by inherited launcher variables.
if ($env:CPU3_RECORD_TEST -or $env:CPU4_WARM_TEST) { throw 'Retired CPU3/CPU4 selection. Use the main launcher.' }
$buildFile = Join-Path $here 'BUILD.txt'
$runtime = Join-Path $bin 'cinder.exe'
function Assert-Mainline {
    if (!(Test-Path -LiteralPath $buildFile -PathType Leaf)) { throw 'missing mainline BUILD' }
    # Use the same pinned build identity as diagnostics without executing Python.
    # Only the two canonical literal assignments are accepted; no rN fallback.
    $slot = Get-Content -LiteralPath (Join-Path $here 'slot.py') -Encoding UTF8
    $versions = @($slot | Where-Object { $_ -match '^\s*COMMIT\b' })
    $pins = @($slot | Where-Object { $_ -match '^\s*MANIFEST_SHA\b' })
    if ($versions.Count -ne 1 -or $versions[0] -cnotmatch '^COMMIT = "(v[0-9]+\.[0-9]+\.[0-9]+|next-r[1-9][0-9]*|next-r3-probe|next-r4-visual)"$') {
        throw 'Invalid mainline version declaration.'
    }
    $version = $Matches[1]
    if ($pins.Count -ne 1 -or $pins[0] -cnotmatch '^MANIFEST_SHA = "([a-f0-9]{64})"$') {
        throw 'Invalid mainline manifest declaration.'
    }
    $pin = $Matches[1]
    $manifest = Join-Path $here 'package\hashes.json'
    if ((Get-FileHash -LiteralPath $manifest -Algorithm SHA256).Hash -ne $pin) {
        throw 'Invalid mainline manifest digest.'
    }
    $pair = (Get-Content -LiteralPath $manifest -Raw -Encoding UTF8 | ConvertFrom-Json).next
    if ($pair.runtime -isnot [string] -or $pair.build -isnot [string] -or
        $pair.runtime -cnotmatch '^[a-f0-9]{64}$' -or $pair.build -cnotmatch '^[a-f0-9]{64}$') {
        throw 'Invalid mainline file pair.'
    }
    $metadata = Get-Content -LiteralPath $buildFile -Encoding UTF8
    $commits = @($metadata | Where-Object { $_ -match '^\s*CINDER_COMMIT\b' })
    $digests = @($metadata | Where-Object { $_ -match '^\s*cinder\.exe\s+SHA-256\b' })
    if ($commits.Count -ne 1 -or $commits[0] -cne "CINDER_COMMIT: $version" -or
        $digests.Count -ne 1 -or $digests[0] -cne "cinder.exe SHA-256: $($pair.runtime)" -or
        (Get-FileHash -LiteralPath $buildFile -Algorithm SHA256).Hash -ne $pair.build) {
        throw 'Invalid mainline BUILD.'
    }
    if ((Get-FileHash -LiteralPath $runtime -Algorithm SHA256).Hash -ne $pair.runtime) {
        throw 'Mainline EXE and BUILD do not match. No game started.'
    }
}
Assert-Mainline
# Apply defaults before loading user.env and user.ps1.
Get-ChildItem env:CINDER_* | ForEach-Object { Remove-Item "env:$($_.Name)" }
$env:NEXT_PSO_OBSERVE = '0'
$env:CPU5_DIAG_MODE = 'control'
# Daily play and preload both leave measurement off. Raw logs are independent.
$env:NEXT_CAPTURE = '0'
$env:CINDER_AMD_NEIGHBOR_WARM = '0'
if (!$Preload) {
    $env:CINDER_OPT_RECORD_PRIORITY = 'on'
    $env:CINDER_PRELOAD_SAFE_ENTRY = '1'
}
# AMD Radeon workaround for the world-entry device hang. Capture DRED when enabled.
if ($opt['gpu_queue'] -eq 'single') { $env:CINDER_ONE_QUEUE = '1' }
if ($opt['d3d12_dred'] -eq 'on') { $env:CINDER_D3D12_DRED = '1' }
if ($opt['low_ram_guard'] -eq 'on') { $env:CINDER_KEEP_DRAWN_PIPELINES = '0' }
$effectivePacing = $opt['frame_pacing']
if (-not $script:framePacingExplicit -and $opt['even_pacing'] -eq 'off') { $effectivePacing = 'off' }
if ($effectivePacing -eq 'even') {
    $env:CINDER_FRAME_PACING = 'even'
    $env:CINDER_EVEN_PACING = '1'
} elseif ($effectivePacing -eq 'off') {
    $env:CINDER_FRAME_PACING = 'off'
} else {
    $env:CINDER_FRAME_PACING = 'adaptive'
}
if ($opt['swapchain_buffers'] -ne '3') { $env:CINDER_SWAPCHAIN_BUFFERS = $opt['swapchain_buffers'] }
if ($opt['rt_stage_post_build'] -eq 'on') { $env:CINDER_RT_STAGE_POST_BUILD = '1' }
elseif ($opt['rt_stage_post_build'] -eq 'off') { $env:CINDER_RT_STAGE_POST_BUILD = '0' }
if ($opt['placed_unmap_evict'] -eq 'off') { $env:CINDER_PLACED_UNMAP_EVICT = '0' }
if ($opt['record_pool'] -eq 'off') { $env:CINDER_RECORD_POOL = '0' }
# Leave CINDER_D16_DEPTH_BIAS unset when on so default launches keep Cache: NONE.
if ($opt['d16_depth_bias'] -eq 'off') { $env:CINDER_D16_DEPTH_BIAS = '0' }
if ($opt['mvfg_interface'] -eq 'on') { $env:CINDER_MVFG_INTERFACE = '1' }
if ($opt['xefg_mult'] -ne '2') { $env:CINDER_XEFG_MULT = $opt['xefg_mult'] }
$env:CINDER_XEFG_UNLOCK = if ($opt['xefg_unlock'] -eq 'on') { '1' } else { '0' }
$env:CINDER_XEFG_PACING = if ($opt['xefg_pacing'] -eq 'on') { '1' } else { '0' }
if ($opt['fsr_version'] -ne 'auto') { $env:CINDER_FSR_VERSION = $opt['fsr_version'] }
if ($opt['driver_cache_warm'] -eq 'on') { $env:CINDER_DRIVER_CACHE_WARM = '1' }
elseif ($opt['driver_cache_warm'] -eq 'off') { $env:CINDER_DRIVER_CACHE_WARM = '0' }
if ($opt['crash_dump'] -eq 'off') { $env:CINDER_CRASH_DUMP = '0' }
if ($opt['pack_copies'] -eq 'off') { $env:CINDER_PACK_COPIES = '0' }
elseif ($opt['pack_copies'] -eq 'on') { $env:CINDER_PACK_COPIES = '1' }
if ($opt['owned_slab'] -eq 'off') { $env:CINDER_OWNED_SLAB = '0' }
if ($opt['hdr'] -eq 'on') { $env:CINDER_HDR = '1' }
if ($opt['display_mode'] -ne 'default') { $env:CINDER_DISPLAY_MODE = $opt['display_mode'] }
if ($opt['session_watch'] -eq 'off') { $env:CINDER_SESSION_WATCH = '0' }
if ($opt['residency_alias_pool'] -eq 'off') { $env:CINDER_RESIDENCY_ALIAS_POOL = '0' }
if ($opt['pipeline_wait_ms'] -ne '0') { $env:CINDER_PIPELINE_WAIT_MS = $opt['pipeline_wait_ms'] }
if ($opt['keep_world_load'] -eq 'on') { $env:CINDER_KEEP_WORLD_LOAD = '1' }
if ($opt['wait_spin_us'] -ne '0') { $env:CINDER_WAIT_SPIN_US = $opt['wait_spin_us'] }
if ($opt['audio_lock'] -eq 'on') { $env:CINDER_AUDIO_LOCK = '1' }
if ($opt['dstorage_staging_mb'] -ne 'default') { $env:CINDER_DSTORAGE_STAGING_MB = $opt['dstorage_staging_mb'] }
if ($opt['kept_mips_mb'] -ne 'default') { $env:CINDER_KEPT_MIPS_MB = $opt['kept_mips_mb'] }
if ($opt['hide_pipeline_banner'] -eq 'on') { $env:CINDER_HIDE_PIPELINE_BANNER = '1' }
if ($opt['subrender_tls_cache'] -eq 'off') { $env:CINDER_OPT_SUBRENDER_TLS_CACHE = '0' }
if ($opt['record_priority_level'] -eq '1') { $env:CINDER_RECORD_PRIORITY_LEVEL = '1' }
if ($opt['copy_enhanced_barrier'] -eq 'off') { $env:CINDER_COPY_ENHANCED_BARRIER = '0' }
elseif ($opt['copy_enhanced_barrier'] -eq 'on') { $env:CINDER_COPY_ENHANCED_BARRIER = '1' }
if ($opt['rt_update_cache'] -eq 'off') { $env:CINDER_OPT_RT_UPDATE_CACHE = '0' }
if ($opt['staging_gpu_upload'] -eq 'on') { $env:CINDER_STAGING_GPU_UPLOAD = '1' }
else { $env:CINDER_STAGING_GPU_UPLOAD = '0' }
foreach ($key in 'cull_area_f64', 'engine_pools', 'engine_fixes', 'hair_tile_shadows', 'small_light_occlusion', 'native_jobs', 'fence_polls', 'lighting_front', 'upscaler_keep_taa') {
    $envName = 'CINDER_' + $key.ToUpperInvariant()
    $envValue = if ($opt[$key] -eq 'on') { '1' } else { '0' }
    Set-Item -LiteralPath "env:$envName" -Value $envValue
}
if ($opt['amd_fast_fp'] -eq 'safe') { $env:CINDER_AMD_FAST_FP = 'safe' }
elseif ($opt['amd_fast_fp'] -eq 'full') { $env:CINDER_AMD_FAST_FP = 'full' }
elseif ($opt['amd_fast_fp'] -eq 'off') { $env:CINDER_AMD_FAST_FP = '0' }
if ($opt['native_fp16'] -eq 'on') { $env:CINDER_NATIVE_FP16 = 'on' }
elseif ($opt['native_fp16'] -eq 'fast') { $env:CINDER_NATIVE_FP16 = 'fast' }
elseif ($opt['native_fp16'] -eq 'off') { $env:CINDER_NATIVE_FP16 = '0' }
if ($opt['retire_hold_heaps'] -eq 'on') { $env:CINDER_RETIRE_HOLD_HEAPS = '1' }
elseif ($opt['retire_hold_heaps'] -eq 'off') { $env:CINDER_RETIRE_HOLD_HEAPS = '0' }
if ($opt['dstorage_priority'] -ne 'auto') { $env:CINDER_DSTORAGE_PRIORITY = $opt['dstorage_priority'] }
if ($opt['subrender_order'] -eq 'off') { $env:CINDER_SUBRENDER_ORDER = '0' }
if ($opt['async_gamesave'] -eq 'off') { $env:CINDER_ASYNC_GAMESAVE = '0' }
if ($opt['warm_compute'] -eq 'off') { $env:CINDER_WARM_COMPUTE = '0' }
if ($opt['gi_reflect_fix'] -eq 'off') { $env:CINDER_GI_REFLECT_FIX = '0' }
if ($opt['amd_plain_branches'] -eq 'off') { $env:CINDER_AMD_PLAIN_BRANCHES = '0' }
if ($opt['mesh_link'] -eq 'off') { $env:CINDER_MESH_LINK = '0' }
if ($opt['heap_nonuniform'] -ne 'default') { $env:CINDER_HEAP_NONUNIFORM = $opt['heap_nonuniform'] }
$env:CINDER_CACHE_DIR = Join-Path $here 'cache'
$env:CINDER_DATA_DIR = Join-Path $here 'data'
if ($opt['frame_rate'] -ne 'default') { $env:CINDER_FRAME_RATE = $opt['frame_rate'] }
$env:CINDER_DLSS_PATH = Join-Path $bin 'dlss'
$env:CINDER_FSR_PATH = Join-Path $bin 'fsr'
if ($opt['dualsense_triggers'] -eq 'on') { $env:CINDER_DS_TRIGGERS = '1' }
elseif ($opt['dualsense_triggers'] -eq 'off') { $env:CINDER_DS_TRIGGERS = '0' }
if ($opt['dualsense_trigger_style'] -ne 'auto') { $env:CINDER_DS_TRIGGER_STYLE = $opt['dualsense_trigger_style'] }
if ($opt['dualsense_haptics'] -eq 'on') { $env:CINDER_DS_HAPTICS = '1' }
elseif ($opt['dualsense_haptics'] -eq 'off') { $env:CINDER_DS_HAPTICS = '0' }
if ($opt['dualsense_speaker'] -eq 'on') { $env:CINDER_DS_SPEAKER = '1' }
elseif ($opt['dualsense_speaker'] -eq 'off') { $env:CINDER_DS_SPEAKER = '0' }
if ($opt['dualsense_speaker_db'] -ne 'auto') { $env:CINDER_DS_SPEAKER_GAIN_DB = $opt['dualsense_speaker_db'] }
if ($opt['dualsense_police_radio'] -eq 'on') { $env:CINDER_DS_POLICE_RADIO = '1' }
elseif ($opt['dualsense_police_radio'] -eq 'off') { $env:CINDER_DS_POLICE_RADIO = '0' }
if ($opt['dualsense_lowpass'] -eq 'on') { $env:CINDER_HAPTICS_LOWPASS = '1' }
elseif ($opt['dualsense_lowpass'] -eq 'off') { $env:CINDER_HAPTICS_LOWPASS = '0' }
if ($opt['dualsense_speed_limiter'] -eq 'on') { $env:CINDER_DS_SPEED_LIMITER = '1' }
elseif ($opt['dualsense_speed_limiter'] -eq 'off') { $env:CINDER_DS_SPEED_LIMITER = '0' }
if ($opt['anisotropy'] -ne 'default') { $env:CINDER_ANISOTROPY = $opt['anisotropy'] }
if ($opt['dualsense_trigger_l2'] -ne 'same') { $env:CINDER_DS_TRIGGER_STRENGTH_L2 = $opt['dualsense_trigger_l2'] }
if ($opt['dualsense_trigger_r2'] -ne 'same') { $env:CINDER_DS_TRIGGER_STRENGTH_R2 = $opt['dualsense_trigger_r2'] }
# Diagnostics and experiments. auto deliberately leaves the runtime default untouched.
foreach ($key in 'tree_trace', 'gpu_progress', 'stream_trace') {
    if ($opt[$key] -eq 'on') { Set-Item -LiteralPath "env:CINDER_$($key.ToUpperInvariant())" -Value '1' }
    elseif ($opt[$key] -eq 'off') { Set-Item -LiteralPath "env:CINDER_$($key.ToUpperInvariant())" -Value '0' }
}
if ($opt['precompile_guard'] -eq 'on') { $env:CINDER_PRECOMPILE_GUARD = '1' }
elseif ($opt['precompile_guard'] -eq 'off') { $env:CINDER_PRECOMPILE_GUARD = '0' }
$env:CINDER_TREE_LOD_SCALE = $opt['tree_lod_scale']
$env:CINDER_TREE_HANDOFF = '0'
if ($opt['tree_handoff'] -eq 'on' -and [int]$opt['tree_lod_scale'] -gt 1) {
    $env:CINDER_TREE_HANDOFF = '1'
    if ($opt['tree_request_margin'] -ne 'auto') { $env:CINDER_TREE_REQUEST_MARGIN = $opt['tree_request_margin'] }
}
if ($opt['dstorage_budget'] -ne 'auto') { $env:CINDER_DSTORAGE_BUDGET = $opt['dstorage_budget'] }
if ($opt['staging_pool_mb'] -ne 'auto') { $env:CINDER_STAGING_POOL_MB = $opt['staging_pool_mb'] }
if ($opt['staging_threshold_mb'] -ne 'auto') { $env:CINDER_STAGING_THRESHOLD_MB = $opt['staging_threshold_mb'] }
$env:CINDER_PROMPTS = 'auto'
$env:CINDER_TRAINER = '1'
if ($opt['fsr_fg_version'] -ne 'default') { $env:CINDER_FSR_FG_VERSION = $opt['fsr_fg_version'] }
if ($opt['fsr_proxy'] -eq 'on') { $env:CINDER_FSR_PROXY = '1' }
switch ($InputMode) {
    'auto' {
        $env:CINDER_PROMPTS = 'auto'
        if (Test-Path -LiteralPath (Join-Path $sdlDir 'SDL3.dll') -PathType Leaf) {
            $env:CINDER_SDL_PATH = $sdlDir
        }
    }
    'mnk' {
        $env:CINDER_CONTROLS = 'mnk'
        $env:CINDER_PROMPTS = 'keys'
    }
    'sdl' {
        $env:CINDER_CONTROLS = 'pad'
        $env:CINDER_PROMPTS = 'xbox'
        $env:CINDER_DS_TRIGGERS = '0'
        $env:CINDER_SDL_PATH = $sdlDir
    }
    'xbox' {
        $env:CINDER_CONTROLS = 'pad'
        $env:CINDER_PROMPTS = 'xbox'
        $env:CINDER_DUALSENSE = '0'
        $env:CINDER_DS_TRIGGERS = '0'
    }
    'playstation' {
        $env:CINDER_CONTROLS = 'pad'
        $env:CINDER_PROMPTS = 'playstation'
        $env:CINDER_DUALSENSE = '1'
    }
}
if ($Prompts -ne 'auto') {
    $env:CINDER_PROMPTS = $Prompts
}
if ($workers -ne 'default') { $env:CINDER_PRELOAD_THREADS = $workers }
if ($Preload) { $env:CINDER_PRELOAD = '1' }
# Optional: uncomment to enable MFGUnlocker (DLSS FG on RTX 30-series):
# $env:CINDER_MFG_UNLOCKER = '1'

$logs = Join-Path $here 'logs'
New-Item -ItemType Directory -Force $env:CINDER_CACHE_DIR, $env:CINDER_DATA_DIR, $logs | Out-Null
$log = Join-Path $logs 'play.log'
Set-Location $here

# v1.0.0: load optional user.env and user.ps1 beside options.ini so user overrides survive updates.
$userEnv = Join-Path $here 'user.env'
if (Test-Path -LiteralPath $userEnv -PathType Leaf) {
    Write-Host "user.env: $userEnv"
    try {
        foreach ($userLine in Get-Content -LiteralPath $userEnv -Encoding UTF8) {
            $userText = $userLine.Trim()
            if (-not $userText -or $userText -match '^[#;]') { continue }
            if ($userText -notmatch '^([A-Za-z_][A-Za-z0-9_]*)\s*=\s*(.*)$') {
                Write-Warning "user.env: skipped, not NAME=value: $userLine"
                continue
            }
            $userName = $Matches[1]
            $userValue = $Matches[2]
            if ($userValue -match '^"(.*)"$' -or $userValue -match "^'(.*)'$") { $userValue = $Matches[1] }
            if ($userValue) { Set-Item -LiteralPath "env:$userName" -Value $userValue }
            elseif (Test-Path -LiteralPath "env:$userName") { Remove-Item -LiteralPath "env:$userName" }
        }
    } catch {
        Write-Warning "user.env: $($_.Exception.Message) The game starts all the same."
    }
}
$userPs1 = Join-Path $here 'user.ps1'
if (Test-Path -LiteralPath $userPs1 -PathType Leaf) {
    Write-Host "user.ps1: $userPs1"
    try {
        . $userPs1
    } catch {
        Write-Warning "user.ps1, line $($_.InvocationInfo.ScriptLineNumber): $($_.Exception.Message) The game starts all the same."
    }
    $ErrorActionPreference = 'Stop'
    Set-Location -LiteralPath $here
}

$args_ = @('run', "`"$title`"", '--execute')
if ($SeriesS) { $args_ += @('--console', 'series-s') }
if ($opt['stream_budget'] -ne 'default') { $args_ += @('--stream-budget', $opt['stream_budget']) }
if ($opt['card_budget'] -ne 'default') { $args_ += @('--card-budget', $opt['card_budget']) }
$args_ += '--'
if (-not $Intro) { $args_ += '-skipToIIS' }
# The normal launcher, preloader and isolated tools share a single runtime.
$safeEntry = !$Preload -and $env:CINDER_PRELOAD_SAFE_ENTRY -eq '1'
Write-Host (Get-Content -LiteralPath $buildFile -TotalCount 1)
Write-Host "game: $title, as an Xbox Series $(if ($SeriesS) { 'S' } else { 'X' })"
Write-Host "options.ini: $($opt['frame_rate']) frames a second, stream budget $($opt['stream_budget']), card budget $($opt['card_budget']), FSR frame generation version $($opt['fsr_fg_version']), FSR proxy swap chain $($opt['fsr_proxy']) (CINDER_FSR_PROXY=$(if ($env:CINDER_FSR_PROXY) { $env:CINDER_FSR_PROXY } else { 'unset' }))"
$workerSetting = if ($env:CINDER_PRELOAD_THREADS) { $env:CINDER_PRELOAD_THREADS } elseif ($env:CINDER_PRELOAD_CPU) { $env:CINDER_PRELOAD_CPU } else { 'auto (runtime)' }
Write-Host "input: $InputMode, prompts: $($env:CINDER_PROMPTS), pipeline workers: $workerSetting, preload and exit: $($Preload.IsPresent)"
Write-Host "GPU queue mode: $($opt['gpu_queue']); low-RAM guard: $($opt['low_ram_guard']), frame pacing: $effectivePacing, DRED: $($opt['d3d12_dred']), pack_copies: $($opt['pack_copies']), owned_slab: $($opt['owned_slab']), HDR: $($opt['hdr']), session_watch: $($opt['session_watch']), residency_alias_pool: $($opt['residency_alias_pool']), display mode: $($opt['display_mode']), CPU priority: $($opt['cpu_priority'])"
Write-Host "frame stability: pipeline_wait_ms=$($opt['pipeline_wait_ms']), keep_world_load=$($opt['keep_world_load']), wait_spin_us=$($opt['wait_spin_us']), audio_lock=$($opt['audio_lock']), dstorage_staging_mb=$($opt['dstorage_staging_mb']), kept_mips_mb=$($opt['kept_mips_mb']), hide_pipeline_banner=$($opt['hide_pipeline_banner'])"
Write-Host "stage 2-6 switches: subrender_tls_cache=$($opt['subrender_tls_cache']), record_priority_level=$($opt['record_priority_level']), copy_enhanced_barrier=$($opt['copy_enhanced_barrier']), rt_update_cache=$($opt['rt_update_cache']), staging_gpu_upload=$($opt['staging_gpu_upload'])"
Write-Host "PengVIn experiments: cull_area_f64=$($opt['cull_area_f64']), engine_pools=$($opt['engine_pools']), engine_fixes=$($opt['engine_fixes']), hair_tile_shadows=$($opt['hair_tile_shadows']), small_light_occlusion=$($opt['small_light_occlusion']), native_jobs=$($opt['native_jobs']), fence_polls=$($opt['fence_polls']), lighting_front=$($opt['lighting_front']), upscaler_keep_taa=$($opt['upscaler_keep_taa'])"
Write-Host "amd/cpu/shader switches: amd_fast_fp=$($opt['amd_fast_fp']), native_fp16=$($opt['native_fp16']), retire_hold_heaps=$($opt['retire_hold_heaps']), dstorage_priority=$($opt['dstorage_priority']), subrender_order=$($opt['subrender_order']), async_gamesave=$($opt['async_gamesave']), warm_compute=$($opt['warm_compute']), gi_reflect_fix=$($opt['gi_reflect_fix']), amd_plain_branches=$($opt['amd_plain_branches']), mesh_link=$($opt['mesh_link']), heap_nonuniform=$($opt['heap_nonuniform'])"
Write-Host "dualsense switches: triggers=$($opt['dualsense_triggers']), style=$($opt['dualsense_trigger_style']), haptics=$($opt['dualsense_haptics']), speaker=$($opt['dualsense_speaker']), speaker_db=$($opt['dualsense_speaker_db']), police_radio=$($opt['dualsense_police_radio']), lowpass=$($opt['dualsense_lowpass']), speed_limiter=$($opt['dualsense_speed_limiter']), trigger_l2=$($opt['dualsense_trigger_l2']), trigger_r2=$($opt['dualsense_trigger_r2']), anisotropy=$($opt['anisotropy'])"
Write-Host "diagnostic/debug environment: tree_trace=$env:CINDER_TREE_TRACE, tree_handoff=$env:CINDER_TREE_HANDOFF, tree_lod_scale=$env:CINDER_TREE_LOD_SCALE, tree_request_margin=$env:CINDER_TREE_REQUEST_MARGIN, gpu_progress=$env:CINDER_GPU_PROGRESS, stream_trace=$env:CINDER_STREAM_TRACE, precompile_guard=$env:CINDER_PRECOMPILE_GUARD, dstorage_budget=$env:CINDER_DSTORAGE_BUDGET, staging_pool_mb=$env:CINDER_STAGING_POOL_MB, staging_threshold_mb=$env:CINDER_STAGING_THRESHOLD_MB (empty = runtime default)"
Write-Host "log:  $log"
# Only the dedicated pre-input exit may request a second process. Archive
# both sessions. A failed launch, crash, manual close or failed archive ends it.
for ($attempt = 0; $attempt -lt 2; $attempt++) {
    if ($attempt -gt 0) { Assert-Mainline }
    $gpuFailure = $true
    $saved = $false
    $runStamp = [DateTime]::UtcNow.ToString('yyyyMMdd-HHmmss-fff')
    $actualPriority = 'unknown'
    # Separate files survive a failed merge, retry or interrupted script.
    $raw = Join-Path $logs ("raw\" + $runStamp + '-' + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $raw -ErrorAction Stop | Out-Null
    $stdout = Join-Path $raw 'stdout.log'
    $stderr = Join-Path $raw 'stderr.log'
    $p = Start-Process -FilePath $runtime -ArgumentList $args_ -NoNewWindow -PassThru `
        -RedirectStandardOutput $stdout -RedirectStandardError $stderr
    $null = $p.Handle
    try {
        switch ($opt['cpu_priority']) {
            'high'        { $p.PriorityClass = [System.Diagnostics.ProcessPriorityClass]::High }
            'abovenormal' { $p.PriorityClass = [System.Diagnostics.ProcessPriorityClass]::AboveNormal }
            default       { $p.PriorityClass = [System.Diagnostics.ProcessPriorityClass]::Normal }
        }
    } catch {
        Write-Warning "Could not set game process priority: $($_.Exception.Message)"
    }
    try {
        $p.Refresh()
        $actualPriority = $p.PriorityClass.ToString()
    } catch {
        Write-Warning "Could not read game process priority: $($_.Exception.Message)"
    }
    $p.WaitForExit()
    $merged = Join-Path $raw 'merged.tmp'
    $stream = [IO.File]::Open($merged,'CreateNew','Write','None')
    try {
        foreach ($name in $stdout,$stderr) {
            $reader = [IO.File]::OpenRead($name)
            try {
                $reader.CopyTo($stream)
                if ($reader.Length -gt 0) {
                    $reader.Position = $reader.Length - 1
                    if ($reader.ReadByte() -ne 10) { $stream.WriteByte(10) }
                }
            } finally { $reader.Dispose() }
        }
    } finally { $stream.Dispose() }
    [IO.File]::Copy($merged,$log,$true)
    [IO.File]::Delete($merged)
    # Keep the last GPU failure even when the next launch overwrites play.log.
    try {
        # A reset failure is also reported as "cinder: host GPU failure: ...".
        $gpuFailure = Select-String -LiteralPath $log -Encoding UTF8 -Pattern 'host GPU (device removed|failure)|device removal:|device removed:|0x887A000[567]|0x887A0020|DXGI_ERROR_DEVICE_' -Quiet
        if ($gpuFailure) {
            Copy-Item -LiteralPath $log -Destination (Join-Path $logs 'last-gpu-hang.log') -Force
        }
    } catch {
        Write-Warning "Could not retain GPU failure log: $($_.Exception.Message)"
    }
    try {
        $sessions = Join-Path $logs 'sessions'
        New-Item -ItemType Directory -Force -Path $sessions | Out-Null
        $archive = Join-Path $sessions "play-$runStamp-$($p.Id).log"
        $session = "launcher session: utc=$runStamp pid=$($p.Id) priority_requested=$($opt['cpu_priority']) priority_actual=$actualPriority exit=$($p.ExitCode)"
        [IO.File]::AppendAllText($log, $session + [Environment]::NewLine, [Text.UTF8Encoding]::new($false))
        Copy-Item -LiteralPath $log -Destination $archive -ErrorAction Stop
        if ((Get-FileHash -LiteralPath $archive).Hash -ne (Get-FileHash -LiteralPath $log).Hash) { throw 'session digest mismatch' }
        [IO.File]::WriteAllText((Join-Path $raw 'session.txt'),$session)
        $saved = $true
    } catch {
        Write-Warning "Could not archive session log: $($_.Exception.Message)"
    }
    if (!$safeEntry -or $p.ExitCode -ne 73 -or !$saved -or $gpuFailure) { break }
    $plain = [IO.File]::ReadAllText($log) -replace '\x1b\[[0-9;?]*[A-Za-z]',''
    $cold = [regex]::Matches($plain,'safe entry: cold hold drained before input[^\r\n]*?\bdriver_us=(\d+)\b')
    $menu = [regex]::Matches($plain,'safe entry: menu driver calls complete=true wall_ms=(\d+)[^\r\n]*?\bslow=(\d+)\b')
    if ($cold.Count -ne 1 -or $menu.Count -ne 1 -or $cold[0].Index -le $menu[0].Index -or
        [long]$cold[0].Groups[1].Value -lt 120000000 -or [long]$menu[0].Groups[1].Value -lt 90000 -or
        [long]$menu[0].Groups[2].Value -lt 32 -or $plain -match 'in_world=true|preload drain timed out') { break }
    if ($attempt -ge 1) {
        [Console]::Error.WriteLine('Both starts had sustained slow driver creation. Stopped before world entry. See logs/sessions.')
        break
    }
    $p.Dispose()
    Write-Host 'Driver warm-up finished. Starting one fresh session before world entry.'
}
Write-Host "exit $($p.ExitCode)"
exit $p.ExitCode
