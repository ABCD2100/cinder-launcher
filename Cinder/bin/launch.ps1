# Main launcher: -SeriesS selects Series S instead of Series X.
# -Intro keeps the intro; -Preload warms known pipelines and exits.
# The launcher writes game-dir.txt. Defaults are read from options.ini.
# Saves and cache stay local. Raw streams are archived after process exit.
param(
    [switch]$Intro,
    [switch]$SeriesS,
    [ValidateSet('auto', 'mnk', 'sdl', 'xbox', 'playstation')][string]$InputMode,
    [ValidateSet('auto', 'keys', 'xbox', 'playstation')][string]$Prompts,
    [ValidateRange(1, 32)][int]$CompileThreads,
    [switch]$Preload,
    [switch]$Benchmark,
    [switch]$DiagnoseGpu,
    [switch]$Recovery,
    [ValidateSet('baseline','bvh-high','sun-medium','gi-medium','no-auto-exposure','native')]
    [string]$LightTest,
    [switch]$PrepareBenchmark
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
    smh_opt = 'on'
    rdna_opt = 'on'
    place_values = 'off'  # AMD compute. Toggling rebuilds the full shader cache.
    auto_vrr = 'off'
    fg_cap_low_latency = 'on'
    external_pacing = 'off'
    uav_clear = 'off'
    background_quiet = 'on'
    heap_not_zeroed = 'off'
    lighting_diag = 'off'
    jitter_diag = 'off'
    fsr_disable_custom = 'off'
    fg_car_fix = 'stock'
    fg_edge_fix = 'stock'
    texevents_soft_mb = '256'
    input = 'auto'
    prompts = 'auto'
    preload_threads = 'default'
    gpu_queue = 'single'
    low_ram_guard = 'off'
    near_texture_protect = 'off'
    even_pacing = 'on'
    d3d12_dred = 'off'
    pause_menu = 'off'
    physical_keys = 'off'
    large_pages = 'off'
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
    dualsense_bluetooth = 'off'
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
    console_preset = 'default'
    rain_fix = 'on'
    gi_downgrade_fix = 'on'
    water_disturber_order = 'on'
    heat_haze = 'on'
    opt_occlusion = 'auto'
    sound_threads = 'on'
    mip_bias = 'auto-soft'
    fsr_custom_path = ''
    dlss_preset = 'auto'
    dlss_bias_mask = 'auto'
    fg_camera_mode = 'real'
    mfg_unlocker = 'auto'
    fg_backend = 'auto'
    neural_rendering = 'off'
    nr_scale = '1.0'
    nr_reuse = '0'
    pager_decommit = 'on'
    tex_keep_hot = 'on'
    vram_reserve = 'auto'
    clean_shadows = 'auto'
    frame_latency = 'default'
    early_depth_recover = 'on'
    wave_uniform_opt = 'on'
    title_priority_max = 'off'
    remap_read_backoff = 'off'
    xmem_reject_small_2m = 'off'
    rdna3_wire_no_conservative = 'off'
    rdna3_lod_crossfade = 'off'
    tex_block_mb = 'default'
    sparse_retain = 'off'
    async_log = 'on'
    key_pedals = 'off'
    pad_awake = 'off'
    no_mods = 'off'
    retail_guards = 'off'
    drop_pause = $null  # Distinguish an explicit legacy off from a missing key.
    pad_disconnect = $null
    pad_auto_switch = 'on'
    ps_mute_menu = 'on'
    photo_hdr_copy = 'on'
    gpu_pools = 'off'
    rt_reflections = 'default'
    rt_lighting = 'default'
    rt_shadows = 'default'
    sun_atlas = 'off'
    cable_aa = 'off'
    rt_compact_prebuilt = 'off'
    alias_tiled_amd = 'off'
    alias_overlap_limit = 'default'
}
if (Test-Path -LiteralPath $ini) {
    foreach ($line in Get-Content -LiteralPath $ini -Encoding UTF8) {
        $trimmed = $line.Trim()
        if (-not $trimmed -or $trimmed -match '^[;#]') { continue }
        $parts = $trimmed -split '=', 2
        if ($parts.Count -lt 2) {
            Write-Warning "${ini}: skipped, not an option of this version: $line"
            continue
        }
        $k = $parts[0].Trim().ToLowerInvariant()
        $vRaw = $parts[1]
        if (-not $opt.ContainsKey($k)) {
            Write-Warning "${ini}: skipped, not an option of this version: $line"
            continue
        }
        if ($k -eq 'fsr_custom_path') {
            if ($Recovery) { $opt[$k]=''; continue }
            $v = $vRaw.Trim()
            if ($v -match '^"([^"]*)"\s*(?:[;#].*)?$') {
                $v = $Matches[1].Trim()
            } elseif ($v.Contains('"')) {
                throw "${ini}: invalid quotes in fsr_custom_path"
            }
        } else {
            $v = ($vRaw -replace '[;#].*$', '').Trim().ToLowerInvariant()
        }
        if ($k -eq 'frame_pacing') { $script:framePacingExplicit = $true }
        $opt[$k] = $v
    }
}
function Set-CinderRuntimeOptions([hashtable]$Options, [bool]$Safe, [switch]$ValidateOnly) {
    if (!$Safe -and $Options.near_texture_protect -notin 'on','off') {
        throw "${ini}: near_texture_protect must be on or off"
    }
    if (!$ValidateOnly) {
        $env:CINDER_NEAR_TEXTURE_PROTECT = if (!$Safe -and $Options.near_texture_protect -eq 'on') { '1' } else { $null }
    }
    foreach ($name in 'smh_opt','rdna_opt','place_values','auto_vrr','fg_cap_low_latency','external_pacing','uav_clear','background_quiet','heap_not_zeroed','lighting_diag','jitter_diag','fsr_disable_custom','fg_car_fix','fg_edge_fix') {
        $value = $Options[$name]
        if ($Safe) { $value = if ($name -in 'fg_car_fix','fg_edge_fix') {'stock'} else {'off'} }
        $key = 'CINDER_' + $name.ToUpperInvariant()
        if ($value -eq 'stock' -and $name -in 'fg_car_fix','fg_edge_fix') { $setting = $null }
        elseif ($value -eq 'on') { $setting = '1' }
        elseif ($value -eq 'off') { $setting = '0' }
        else { throw "$($ini) invalid option $name" }
        if (!$ValidateOnly) { [Environment]::SetEnvironmentVariable($key, $setting, 'Process') }
    }
    $mb = if ($Safe) { '256' } else { $Options['texevents_soft_mb'] }
    if ($mb -notmatch '^[0-9]{1,4}$' -or [int]$mb -lt 32 -or [int]$mb -gt 1024) { throw "$($ini) texevents_soft_mb must be 32..1024" }
    if (!$ValidateOnly) { $env:CINDER_TEXEVENTS_SOFT_MB = $mb }
}

function Test-CinderFsrFolder([string]$Folder) {
    if ($Folder -notmatch '^[a-zA-Z]:[\\/]' -or $Folder -match '[\x00-\x1F]|[. ]([\\/]|$)' -or $Folder.Substring(2).Contains(':')) {
        throw 'Choose an absolute local FSR directory without traversal.'
    }
    $dir = [IO.DirectoryInfo]::new($Folder)
    for ($p=$dir; $null -ne $p; $p=$p.Parent) {
        if (!$p.Exists -or ($p.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw 'Missing or redirected FSR directory.' }
    }
    foreach ($component in 'loader','upscaler','framegeneration') {
        $file = [IO.FileInfo]::new([IO.Path]::Combine($Folder, "amd_fidelityfx_$($component)_dx12.dll"))
        if (!$file.Exists -or $file.Length -eq 0 -or ($file.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw "Missing or redirected FSR component $component" }
    }
    $ini = [IO.Path]::Combine($Folder,'rdna3_mlfg.ini')
    if ([IO.Directory]::Exists($ini)) {throw 'Invalid proxy configuration.'}
    if (![IO.File]::Exists($ini)) {return $false}
    if ([IO.File]::GetAttributes($ini) -band [IO.FileAttributes]::ReparsePoint) {throw 'Redirected proxy configuration.'}
    return $true
}

function Set-CinderFsrPolicy([hashtable]$Options, [string]$BinFolder, [bool]$Safe) {
    if ($Safe) { Set-CinderRuntimeOptions $Options $true }
    if ($Safe -or $Options['fsr_disable_custom'] -eq 'on' -or $env:CINDER_FSR_DISABLE_CUSTOM -eq '1') {
        $env:CINDER_FSR_CUSTOM_PATH = $null
        $env:CINDER_FSR_PATH = Join-Path $BinFolder 'fsr'
        $env:CINDER_FSR_DISABLE_CUSTOM = '1'
        $env:CINDER_FSR_PROXY = '0'
        return
    }
    $folder = $env:CINDER_FSR_CUSTOM_PATH
    if (!$folder) { $folder = Join-Path $BinFolder 'fsr-custom'; if (![IO.Directory]::Exists($folder)) {return} }
    if (Test-CinderFsrFolder $folder) {
        Write-Warning 'External proxy: SDR only. Unrecognized cinder.exe may conflict with F8/F9/F10. Do not combine DittoSR, XeFG or double frame caps.'
        if ($env:CINDER_FSR_PROXY -ne '1' -or $env:CINDER_FG_CAR_FIX -ne '0' -or $env:CINDER_FG_EDGE_FIX -ne '0' -or
            $env:CINDER_HDR -in '1','on','true' -or $env:CINDER_FRAME_GENERATOR -in 'xess','ditto' -or
            $env:CINDER_AUTO_VRR -eq '1' -or $env:CINDER_FG_CAP_LOW_LATENCY -eq '1') {
            throw 'Use the launcher external FSR safety preset or restore official FSR.'
        }
    }
}

Set-CinderRuntimeOptions $opt ([bool]$Recovery) -ValidateOnly
if ($null -eq $opt['drop_pause']) {
    $opt['drop_pause'] = 'off'
    if ($null -eq $opt['pad_disconnect']) { $opt['pad_disconnect'] = 'grace' }
} elseif ($opt['drop_pause'] -notin 'on','off') {
    Write-Warning 'Invalid legacy drop_pause. Using off.'
    $opt['drop_pause'] = 'off'
}
if ($null -eq $opt['pad_disconnect']) {
    $opt['pad_disconnect'] = if ($opt['drop_pause'] -eq 'on') { 'pause' } else { 'normal' }
} elseif ($opt['pad_disconnect'] -notin 'normal','pause','grace') {
    Write-Warning 'Invalid pad_disconnect. Using normal.'
    $opt['pad_disconnect'] = 'normal'
} elseif ($opt['drop_pause'] -eq 'on' -and $opt['pad_disconnect'] -ne 'pause') {
    Write-Warning 'pad_disconnect takes precedence over legacy drop_pause.'
}
if ($opt['gpu_pools'] -notin 'off', 'auto') { throw "${ini}: gpu_pools must be off or auto" }
if ($opt['rt_reflections'] -notin 'default', 'off') { throw "${ini}: rt_reflections must be default or off" }
if ($opt['rt_lighting'] -notin 'default', 'off') { throw "${ini}: rt_lighting must be default or off" }
if ($opt['rt_shadows'] -notin 'default', 'off') { throw "${ini}: rt_shadows must be default or off" }
if ($opt['sun_atlas'] -notin 'off', 'on') { throw "${ini}: sun_atlas must be off or on" }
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
if ($Recovery) { $opt['fsr_proxy']='off' }
if ($opt['fsr_proxy'] -notin 'on', 'off') {
    throw "${ini}: fsr_proxy must be on or off"
}
if ($opt['input'] -notin 'auto', 'mnk', 'sdl', 'xbox', 'playstation') {
    throw "${ini}: input must be auto, mnk, sdl, xbox or playstation"
}
if ($opt['prompts'] -notin 'auto', 'keys', 'xbox', 'playstation') {
    throw "${ini}: prompts must be auto, keys, xbox or playstation"
}
if ($opt['preload_threads'] -notmatch '^(default|[1-9]|[12][0-9]|3[0-2])$') {
    throw "${ini}: preload_threads must be default or 1 to 32"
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
foreach ($k in 'placed_unmap_evict', 'record_pool', 'd16_depth_bias', 'mvfg_interface', 'xefg_unlock', 'xefg_pacing', 'crash_dump', 'pause_menu', 'physical_keys', 'rain_fix', 'gi_downgrade_fix', 'water_disturber_order', 'heat_haze', 'sound_threads', 'neural_rendering', 'pager_decommit', 'tex_keep_hot', 'early_depth_recover', 'wave_uniform_opt', 'remap_read_backoff', 'xmem_reject_small_2m', 'sparse_retain', 'async_log', 'key_pedals', 'pad_awake', 'retail_guards', 'no_mods', 'drop_pause', 'pad_auto_switch', 'ps_mute_menu', 'photo_hdr_copy', 'cable_aa', 'rt_compact_prebuilt') {
    if ($opt[$k] -notin 'on', 'off') {
        throw "${ini}: $k must be on or off"
    }
}
if ($opt['title_priority_max'] -notin 'off', 'auto', '0', '1') {
    throw "${ini}: title_priority_max must be off, auto, 0 or 1"
}
if ($opt['rdna3_wire_no_conservative'] -notin 'off', 'rdna3', 'auto', 'on') {
    throw "${ini}: rdna3_wire_no_conservative must be off, rdna3, auto or on"
}
if ($opt['rdna3_lod_crossfade'] -notin 'off', 'dissolve', 'nodrop') {
    throw "${ini}: rdna3_lod_crossfade must be off, dissolve or nodrop"
}
if ($opt['tex_block_mb'] -notin 'default', 'auto', '32', '64') {
    throw "${ini}: tex_block_mb must be default, auto, 32 or 64"
}
if ($opt['alias_tiled_amd'] -notin 'off', 'auto', 'on') {
    throw "${ini}: alias_tiled_amd must be off, auto or on"
}
if ($opt['alias_overlap_limit'] -notin 'default', 'off', '2', '4', '8') {
    throw "${ini}: alias_overlap_limit must be default, off, 2, 4 or 8"
}
if ($opt['large_pages'] -notin 'auto', 'on', 'off') {
    throw "${ini}: large_pages must be auto, on or off"
}
if ($opt['console_preset'] -notin 'default', 'series-s', 'series-x', 'ps5', 'ps5-pro') {
    throw "${ini}: console_preset must be default, series-s, series-x, ps5 or ps5-pro"
}
if ($opt['opt_occlusion'] -notin 'auto', 'on', 'off') {
    throw "${ini}: opt_occlusion must be auto, on or off"
}
if ($opt['dlss_bias_mask'] -notin 'auto', 'title', 'fallback', 'off') {
    throw "${ini}: dlss_bias_mask must be auto, title, fallback or off"
}
if ($opt['fg_camera_mode'] -notin 'projection', 'synced', 'real') {
    throw "${ini}: fg_camera_mode must be projection, synced or real"
}
if ($opt['mfg_unlocker'] -notin 'auto', 'on', 'off') {
    throw "${ini}: mfg_unlocker must be auto, on or off"
}
if ($opt['fg_backend'] -notin 'auto', 'ngx', 'streamline') {
    throw "${ini}: fg_backend must be auto, ngx or streamline"
}
if ($opt['vram_reserve'] -notin 'auto', 'on', 'off') {
    throw "${ini}: vram_reserve must be auto, on or off"
}
if ($opt['clean_shadows'] -notin 'auto', 'on', 'off') {
    throw "${ini}: clean_shadows must be auto, on or off"
}
if ($opt['frame_latency'] -notin 'default', '1', '2', '3') {
    throw "${ini}: frame_latency must be default, 1, 2 or 3"
}
if ($opt['mip_bias'] -notin 'default', 'off', 'auto', 'auto-soft') {
    $mipBiasVal = 0.0
    if (-not [double]::TryParse($opt['mip_bias'], [Globalization.NumberStyles]::Float, [Globalization.CultureInfo]::InvariantCulture, [ref]$mipBiasVal) -or
        [double]::IsNaN($mipBiasVal) -or [double]::IsInfinity($mipBiasVal) -or
        $mipBiasVal -lt -16.0 -or $mipBiasVal -gt 15.99) {
        throw "${ini}: mip_bias must be default, off, auto, auto-soft or a number in [-16.0, 15.99], not $($opt['mip_bias'])"
    }
}
if ($opt['dlss_preset'] -notmatch '^(auto|default|[a-o]|[0-9]|1[0-5])$') {
    throw "${ini}: dlss_preset must be auto, default, a-o or 0-15, not $($opt['dlss_preset'])"
}
$nrScaleVal = 0.0
if (-not [double]::TryParse($opt['nr_scale'], [Globalization.NumberStyles]::Float, [Globalization.CultureInfo]::InvariantCulture, [ref]$nrScaleVal) -or
    [double]::IsNaN($nrScaleVal) -or [double]::IsInfinity($nrScaleVal) -or
    $nrScaleVal -lt 0.5 -or $nrScaleVal -gt 1.0) {
    throw "${ini}: nr_scale must be a number in [0.5, 1.0], not $($opt['nr_scale'])"
}
if ($opt['nr_reuse'] -notin '0', '1', '2', '3') {
    throw "${ini}: nr_reuse must be 0, 1, 2 or 3, not $($opt['nr_reuse'])"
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
if ($opt['dualsense_bluetooth'] -notin 'off', 'haptics', 'speaker') {
    throw "${ini}: dualsense_bluetooth must be off, haptics or speaker"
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
foreach ($inheritedLp in 'MIMALLOC_ALLOW_LARGE_OS_PAGES', 'MIMALLOC_PURGE_DELAY', 'LARP_LARGE_PAGES') {
    Remove-Item -LiteralPath "env:$inheritedLp" -ErrorAction SilentlyContinue
}
if ($LightTest) {
    if ($Preload -or $Benchmark -or $PrepareBenchmark -or $opt['console_preset'] -ne 'ps5-pro') {
        throw 'LightTest requires a saved PS5 Pro preset and a normal play session.'
    }
    # Explicit comparison runs only. user.env may still override this diagnostic.
    $env:CINDER_LIGHT_TRACE = '1'
}
$env:NEXT_PSO_OBSERVE = '0'
$env:CPU5_DIAG_MODE = 'control'
# Daily play and preload both leave measurement off. Raw logs are independent.
$env:NEXT_CAPTURE = if ($Benchmark) { '1' } else { '0' }
$env:CINDER_AMD_NEIGHBOR_WARM = '0'
if (!$Preload) {
    $env:CINDER_OPT_RECORD_PRIORITY = 'on'
    $env:CINDER_PRELOAD_SAFE_ENTRY = '1'
}
# AMD Radeon workaround for the world-entry device hang. Capture DRED when enabled.
if ($opt['gpu_queue'] -eq 'single') { $env:CINDER_ONE_QUEUE = '1' }
# Discard inherited DRED requests in this child only. Explicit options,
# user overrides and one-session GPU diagnosis are applied afterwards.
foreach ($name in [Environment]::GetEnvironmentVariables().Keys) {
    if ($name -match '^(?:.+_DRED|D3D12_ENABLE_DRED(?:_.*)?)$') {
        [Environment]::SetEnvironmentVariable($name, $null, 'Process')
    }
}
if ($opt['d3d12_dred'] -eq 'on') { $env:CINDER_D3D12_DRED = '1' }
if ($opt['pause_menu'] -eq 'on') { $env:CINDER_PAUSE_MENU = '1' }
if ($opt['physical_keys'] -eq 'on') { $env:CINDER_PHYSICAL_KEYS = '1' }
if ($opt['large_pages'] -eq 'on') {
    $env:CINDER_LARGE_PAGES = '1'
    $env:MIMALLOC_ALLOW_LARGE_OS_PAGES = '1'
    $env:MIMALLOC_PURGE_DELAY = '100'
} elseif ($opt['large_pages'] -eq 'auto') {
    $env:CINDER_LARGE_PAGES = 'auto'
    $env:MIMALLOC_PURGE_DELAY = '100'
}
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
if ($opt['console_preset'] -ne 'default') { $env:CINDER_CONSOLE_PRESET = $opt['console_preset'] }
if ($opt['rain_fix'] -eq 'off') { $env:CINDER_RAIN_FIX = '0' }
if ($opt['gi_downgrade_fix'] -eq 'off') { $env:CINDER_GI_DOWNGRADE_FIX = '0' }
if ($opt['water_disturber_order'] -eq 'off') { $env:CINDER_WATER_DISTURBER_ORDER = '0' }
if ($opt['heat_haze'] -eq 'off') { $env:CINDER_HEAT_HAZE = '0' }
if ($opt['opt_occlusion'] -eq 'off') { $env:CINDER_OPT_OCCLUSION = '0' }
elseif ($opt['opt_occlusion'] -eq 'on') { $env:CINDER_OPT_OCCLUSION = '1' }
if ($opt['sound_threads'] -eq 'off') { $env:CINDER_SOUND_THREADS = '0' }
if ($opt['mip_bias'] -notin 'default', 'off', '') { $env:CINDER_MIP_BIAS = $opt['mip_bias'] }
Set-CinderRuntimeOptions $opt ([bool]$Recovery)
$env:CINDER_FSR_CUSTOM_PATH = $opt['fsr_custom_path']
if ($opt['dlss_preset'] -notin 'auto', 'default', '') { $env:CINDER_DLSS_PRESET = $opt['dlss_preset'] }
if ($opt['dlss_bias_mask'] -ne 'auto') { $env:CINDER_DLSS_BIAS_MASK = $opt['dlss_bias_mask'] }
if ($opt['fg_camera_mode'] -ne 'real') { $env:CINDER_FG_CAMERA_MODE = $opt['fg_camera_mode'] }
if ($opt['mfg_unlocker'] -eq 'on') { $env:CINDER_MFG_UNLOCKER = '1' }
elseif ($opt['mfg_unlocker'] -eq 'off') { $env:CINDER_MFG_UNLOCKER = '0' }
if ($opt['fg_backend'] -ne 'auto') { $env:CINDER_FG_BACKEND = $opt['fg_backend'] }
if ($opt['neural_rendering'] -eq 'on') { $env:CINDER_NEURAL_RENDERING = '1' }
if ($nrScaleVal -ne 1.0) { $env:CINDER_NR_SCALE = $opt['nr_scale'] }
if ($opt['nr_reuse'] -ne '0') { $env:CINDER_NR_REUSE = $opt['nr_reuse'] }
if ($opt['pager_decommit'] -eq 'off') { $env:CINDER_PAGER_DECOMMIT = '0' }
if ($opt['tex_keep_hot'] -eq 'off') { $env:CINDER_TEX_KEEP_HOT = '0' }
if ($opt['vram_reserve'] -eq 'on') { $env:CINDER_VRAM_RESERVE = '1' }
elseif ($opt['vram_reserve'] -eq 'off') { $env:CINDER_VRAM_RESERVE = '0' }
if ($opt['clean_shadows'] -eq 'on') { $env:CINDER_CLEAN_SHADOWS = '1' }
elseif ($opt['clean_shadows'] -eq 'off') { $env:CINDER_CLEAN_SHADOWS = '0' }
if ($opt['frame_latency'] -ne 'default') { $env:CINDER_FRAME_LATENCY = $opt['frame_latency'] }
if ($opt['early_depth_recover'] -eq 'off') { $env:CINDER_EARLY_DEPTH_RECOVER = '0' }
if ($opt['wave_uniform_opt'] -eq 'off') { $env:CINDER_WAVE_UNIFORM_OPT = '0' }
# Top-10 active switches: leave env unset on default/off to avoid unnecessary manifest/cache churn.
if ($opt['title_priority_max'] -ne 'off') { $env:CINDER_TITLE_PRIORITY_MAX = $opt['title_priority_max'] }
if ($opt['remap_read_backoff'] -eq 'on') { $env:CINDER_REMAP_READ_BACKOFF = '1' }
if ($opt['xmem_reject_small_2m'] -eq 'on') { $env:CINDER_XMEM_REJECT_SMALL_2M = '1' }
if ($opt['rdna3_wire_no_conservative'] -ne 'off') { $env:CINDER_RDNA3_WIRE_NO_CONSERVATIVE = $opt['rdna3_wire_no_conservative'] }
if ($opt['rdna3_lod_crossfade'] -ne 'off') { $env:CINDER_RDNA3_LOD_CROSSFADE = $opt['rdna3_lod_crossfade'] }
if ($opt['gpu_pools'] -eq 'auto') { $env:CINDER_GPU_POOLS = 'auto' }
if ($opt['rt_reflections'] -eq 'off') { $env:CINDER_RT_REFLECTIONS = '0' }
if ($opt['rt_lighting'] -eq 'off') { $env:CINDER_RT_LIGHTING = '0' }
if ($opt['rt_shadows'] -eq 'off') { $env:CINDER_RT_SHADOWS = '0' }
if ($opt['sun_atlas'] -eq 'on') { $env:CINDER_SUN_ATLAS = '1' }
if ($opt['cable_aa'] -eq 'on') { $env:CINDER_CABLE_AA = '1' }
if ($opt['tex_block_mb'] -ne 'default') { $env:CINDER_TEX_BLOCK_MB = $opt['tex_block_mb'] }
if ($opt['sparse_retain'] -eq 'on') { $env:CINDER_SPARSE_RETAIN = '1' }
if ($opt['async_log'] -eq 'off') { $env:CINDER_LOG_ASYNC = '0' }
if ($opt['key_pedals'] -eq 'on') { $env:CINDER_KEY_PEDALS = '1' }
if ($opt['pad_awake'] -eq 'on') { $env:CINDER_PAD_AWAKE = '1' }
if ($opt['retail_guards'] -eq 'on') { $env:CINDER_RETAIL_GUARDS = '1' }
if ($opt['no_mods'] -eq 'on') { $env:CINDER_NO_MODS = '1' }
$env:CINDER_DROP_PAUSE = $null
$env:CINDER_PAD_DISCONNECT = $opt['pad_disconnect']
$env:CINDER_PAD_AUTO_SWITCH = if ($opt['pad_auto_switch'] -eq 'on') { '1' } else { '0' }
$env:CINDER_PS_MUTE_MENU = if ($opt['ps_mute_menu'] -eq 'on') { '1' } else { '0' }
$env:CINDER_PHOTO_HDR_COPY = if ($opt['photo_hdr_copy'] -eq 'on') { '1' } else { '0' }
if ($opt['rt_compact_prebuilt'] -eq 'on') { $env:CINDER_RT_COMPACT_PREBUILT = '1' }
if ($opt['alias_tiled_amd'] -ne 'off') { $env:CINDER_ALIAS_TILED_AMD = $opt['alias_tiled_amd'] }
if ($opt['alias_overlap_limit'] -ne 'default') { $env:CINDER_ALIAS_OVERLAP_LIMIT = $opt['alias_overlap_limit'] }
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
if ($Benchmark) {
    if ((Split-Path $here -Leaf) -notmatch '^(cold|warm)$' -or
        (Split-Path (Split-Path $here -Parent) -Leaf) -notmatch '^pair-[a-f0-9]{32}$') {
        throw 'Benchmark must be run from a separate benchmark pair.'
    }
    $env:CINDER_CACHE_DIR = Join-Path (Split-Path $here -Parent) 'cache'
}
$env:CINDER_DATA_DIR = Join-Path $here 'data'
if ($opt['frame_rate'] -ne 'default') { $env:CINDER_FRAME_RATE = $opt['frame_rate'] }
$env:CINDER_DLSS_PATH = Join-Path $bin 'dlss'
$env:CINDER_FSR_PATH = Join-Path $bin 'fsr'
if ($opt['dualsense_bluetooth'] -ne 'off') { $env:CINDER_DS_BLUETOOTH = $opt['dualsense_bluetooth'] }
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
    elseif ($opt[$key] -eq 'off' -and $key -ne 'gpu_progress') { Set-Item -LiteralPath "env:CINDER_$($key.ToUpperInvariant())" -Value '0' }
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
$env:CINDER_TRAINER = if ($opt['no_mods'] -eq 'on') { '0' } else { '1' }
if ($opt['fsr_fg_version'] -ne 'default') { $env:CINDER_FSR_FG_VERSION = $opt['fsr_fg_version'] }
$env:CINDER_FSR_PROXY = if ($opt['fsr_proxy'] -eq 'on') { '1' } else { '0' }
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
        $env:CINDER_DUALSENSE = '0'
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
        if (Test-Path -LiteralPath (Join-Path $sdlDir 'SDL3.dll') -PathType Leaf) {
            $env:CINDER_SDL_PATH = $sdlDir
        }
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
if (!$Benchmark -and (Test-Path -LiteralPath $userEnv -PathType Leaf)) {
    Write-Host "user.env: $userEnv"
    try {
        $userLineNumber = 0
        foreach ($userLine in Get-Content -LiteralPath $userEnv -Encoding UTF8) {
            $userLineNumber++
            $userText = $userLine.Trim()
            if (-not $userText -or $userText -match '^[#;]') { continue }
            if ($userText -notmatch '^([A-Za-z_][A-Za-z0-9_]*)\s*=\s*(.*)$') {
                Write-Warning "user.env line ${userLineNumber}: expected NAME=value"
                continue
            }
            $userName = $Matches[1]
            $userValue = $Matches[2].Trim()
            if ($userValue.Length -ge 2 -and (($userValue[0] -eq '"' -and $userValue[$userValue.Length - 1] -eq '"') -or ($userValue[0] -eq "'" -and $userValue[$userValue.Length - 1] -eq "'"))) {
                $userValue = $userValue.Substring(1, $userValue.Length - 2)
            }
            if ($userValue) { Set-Item -LiteralPath "env:$userName" -Value $userValue }
            elseif (Test-Path -LiteralPath "env:$userName") { Remove-Item -LiteralPath "env:$userName" }
        }
    } catch {
        Write-Warning "user.env: could not load overrides at line $userLineNumber."
    }
}
$userPs1 = Join-Path $here 'user.ps1'
if (!$Benchmark -and (Test-Path -LiteralPath $userPs1 -PathType Leaf)) {
    Write-Host "user.ps1: $userPs1"
    try {
        . $userPs1
    } catch {
        Write-Warning "user.ps1, line $($_.InvocationInfo.ScriptLineNumber): $($_.Exception.Message) The game starts all the same."
    }
    $ErrorActionPreference = 'Stop'
    Set-Location -LiteralPath $here
}
if ($LightTest) {
    if ($env:CINDER_CONSOLE_PRESET -ne 'ps5-pro') { throw 'Conflicting console preset override.' }
    $env:CINDER_LIGHT_TEST = $LightTest.ToLowerInvariant()
    if ($LightTest -eq 'no-auto-exposure') { $env:CINDER_FSR_AUTO_EXPOSURE = '0' }
    Write-Host "PS5 Pro lighting test (session only): $env:CINDER_LIGHT_TEST"
}
if ($env:CINDER_DATA_DIR -ne (Join-Path $here 'data')) {
    Write-Host "Data root override: $env:CINDER_DATA_DIR (launcher tools use the package data directory)"
}

Set-CinderFsrPolicy $opt $bin ([bool]$Recovery)
if ($Benchmark) {
    $env:CINDER_NO_MODS = '1'
    $env:CINDER_TRAINER = '0'
    if ($PrepareBenchmark) { return }
}
if ($Recovery -and !$Preload -and !$Benchmark) {
    # Session-only, applied after overrides. Keep custom data paths and the selected preset.
    $env:CINDER_NO_MODS = '1'
    $env:CINDER_TRAINER = '0'
    $env:CINDER_DS_BLUETOOTH = 'off'
    $env:CINDER_SPARSE_RETAIN = '0'
    $env:CINDER_GPU_POOLS = 'off'
    $env:CINDER_RT_REFLECTIONS = '1'
    $env:CINDER_RT_LIGHTING = '1'
    $env:CINDER_RT_SHADOWS = '1'
    $env:CINDER_SUN_ATLAS = '0'
    $env:CINDER_RETAIL_GUARDS = '0'
    $env:CINDER_AMDX64_BIT35_GUARD = '0'
    $env:CINDER_AUDIO_RING_BLOCKS = '4'
    $env:CINDER_JOB_WORKER_CAP = '0'
    $env:CINDER_POOL_FLOOR_TRIM_MB = '0'
    $env:CINDER_BACKGROUND_FPS = '0'
    $env:CINDER_DROP_PAUSE = '0'
    $env:CINDER_PAD_DISCONNECT = 'normal'
    $env:CINDER_PAD_AUTO_SWITCH = '0'
    $env:CINDER_PS_MUTE_MENU = '0'
    $env:CINDER_PHOTO_HDR_COPY = '0'
    $env:CINDER_MFG_UNLOCKER = '0'
    $env:CINDER_XEFG_UNLOCK = '0'
    $env:CINDER_RDNA3_WIRE_NO_CONSERVATIVE = $null
    $env:CINDER_RDNA3_LOD_CROSSFADE = $null
    $env:CINDER_RT_COMPACT_PREBUILT = $null
    $env:CINDER_ALIAS_TILED_AMD = $null
    Write-Host 'Recovery session: Cinder mods, trainer, Bluetooth audio, sparse retention and experimental rendering overrides disabled.'
}
if ($DiagnoseGpu -and !$Preload -and !$Benchmark) {
    $env:CINDER_D3D12_DRED = '1'
    $env:CINDER_CRASH_DUMP = '1'
    $env:CINDER_GPU_PROGRESS = '1'
    if (!$env:CINDER_GUARD_MESH_INDIRECT) { $env:CINDER_GUARD_MESH_INDIRECT = '1' }
    Write-Host "GPU retry: DRED=1, crash dump=1, progress=1, mesh guard=$env:CINDER_GUARD_MESH_INDIRECT (one session)"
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
Write-Host "GPU queue mode: $($opt['gpu_queue']); low-RAM guard: $($opt['low_ram_guard']), frame pacing: $effectivePacing, DRED: $(if ($env:CINDER_D3D12_DRED -eq '1') {'on'} else {'off'}), pack_copies: $($opt['pack_copies']), owned_slab: $($opt['owned_slab']), HDR: $($opt['hdr']), session_watch: $($opt['session_watch']), residency_alias_pool: $($opt['residency_alias_pool']), display mode: $($opt['display_mode']), CPU priority: $($opt['cpu_priority'])"
Write-Host "frame stability: pipeline_wait_ms=$($opt['pipeline_wait_ms']), keep_world_load=$($opt['keep_world_load']), wait_spin_us=$($opt['wait_spin_us']), audio_lock=$($opt['audio_lock']), dstorage_staging_mb=$($opt['dstorage_staging_mb']), kept_mips_mb=$($opt['kept_mips_mb']), hide_pipeline_banner=$($opt['hide_pipeline_banner'])"
Write-Host "stage 2-6 switches: subrender_tls_cache=$($opt['subrender_tls_cache']), record_priority_level=$($opt['record_priority_level']), copy_enhanced_barrier=$($opt['copy_enhanced_barrier']), rt_update_cache=$($opt['rt_update_cache']), staging_gpu_upload=$($opt['staging_gpu_upload'])"
Write-Host "PengVIn experiments: cull_area_f64=$($opt['cull_area_f64']), engine_pools=$($opt['engine_pools']), engine_fixes=$($opt['engine_fixes']), hair_tile_shadows=$($opt['hair_tile_shadows']), small_light_occlusion=$($opt['small_light_occlusion']), native_jobs=$($opt['native_jobs']), fence_polls=$($opt['fence_polls']), lighting_front=$($opt['lighting_front']), upscaler_keep_taa=$($opt['upscaler_keep_taa'])"
Write-Host "amd/cpu/shader switches: amd_fast_fp=$($opt['amd_fast_fp']), native_fp16=$($opt['native_fp16']), retire_hold_heaps=$($opt['retire_hold_heaps']), dstorage_priority=$($opt['dstorage_priority']), subrender_order=$($opt['subrender_order']), async_gamesave=$($opt['async_gamesave']), warm_compute=$($opt['warm_compute']), gi_reflect_fix=$($opt['gi_reflect_fix']), amd_plain_branches=$($opt['amd_plain_branches']), mesh_link=$($opt['mesh_link']), heap_nonuniform=$($opt['heap_nonuniform'])"
Write-Host "dualsense switches: bluetooth=$($opt['dualsense_bluetooth']), triggers=$($opt['dualsense_triggers']), style=$($opt['dualsense_trigger_style']), haptics=$($opt['dualsense_haptics']), speaker=$($opt['dualsense_speaker']), speaker_db=$($opt['dualsense_speaker_db']), police_radio=$($opt['dualsense_police_radio']), lowpass=$($opt['dualsense_lowpass']), speed_limiter=$($opt['dualsense_speed_limiter']), trigger_l2=$($opt['dualsense_trigger_l2']), trigger_r2=$($opt['dualsense_trigger_r2']), anisotropy=$($opt['anisotropy'])"
Write-Host "diagnostic/debug environment: tree_trace=$env:CINDER_TREE_TRACE, tree_handoff=$env:CINDER_TREE_HANDOFF, tree_lod_scale=$env:CINDER_TREE_LOD_SCALE, tree_request_margin=$env:CINDER_TREE_REQUEST_MARGIN, gpu_progress=$env:CINDER_GPU_PROGRESS, stream_trace=$env:CINDER_STREAM_TRACE, precompile_guard=$env:CINDER_PRECOMPILE_GUARD, dstorage_budget=$env:CINDER_DSTORAGE_BUDGET, staging_pool_mb=$env:CINDER_STAGING_POOL_MB, staging_threshold_mb=$env:CINDER_STAGING_THRESHOLD_MB (empty = runtime default)"
Write-Host "top10/wave6 switches: console_preset=$($opt['console_preset']), title_priority_max=$($opt['title_priority_max']), remap_read_backoff=$($opt['remap_read_backoff']), xmem_reject_small_2m=$($opt['xmem_reject_small_2m']), rdna3_wire_no_conservative=$($opt['rdna3_wire_no_conservative']), rdna3_lod_crossfade=$($opt['rdna3_lod_crossfade']), tex_block_mb=$($opt['tex_block_mb']), rt_compact_prebuilt=$($opt['rt_compact_prebuilt']), alias_tiled_amd=$($opt['alias_tiled_amd']), alias_overlap_limit=$($opt['alias_overlap_limit'])"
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
    # Parsers require the exit code to be the final field.
    $diagnosticField = if ($DiagnoseGpu) { ' diagnostic_retry=1' } else { '' }
    $session = "launcher session: utc=$runStamp pid=$($p.Id)$diagnosticField priority_requested=$($opt['cpu_priority']) priority_actual=$actualPriority exit=$($p.ExitCode)"
    $gpuConfirmed = $false
    # Keep the last GPU failure even when the next launch overwrites play.log.
    try {
        # A reset failure is also reported as "cinder: host GPU failure: ...".
        $gpuFailure = Select-String -LiteralPath $log -Encoding UTF8 -Pattern 'host GPU (device removed|failure)|device removal:|device removed:|0x887A000[567]|0x887A0020|DXGI_ERROR_DEVICE_' -Quiet -ErrorAction Stop
        $gpuConfirmed = $gpuFailure
    } catch {
        Write-Warning "Could not inspect GPU failure log: $($_.Exception.Message)"
    }
    try {
        $sessions = Join-Path $logs 'sessions'
        New-Item -ItemType Directory -Force -Path $sessions | Out-Null
        $archive = Join-Path $sessions "play-$runStamp-$($p.Id).log"
        [IO.File]::AppendAllText($log, $session + [Environment]::NewLine, [Text.UTF8Encoding]::new($false))
        Copy-Item -LiteralPath $log -Destination $archive -ErrorAction Stop
        if ((Get-FileHash -LiteralPath $archive).Hash -ne (Get-FileHash -LiteralPath $log).Hash) { throw 'session digest mismatch' }
        [IO.File]::WriteAllText((Join-Path $raw 'session.txt'),$session)
        $saved = $true
    } catch {
        Write-Warning "Could not archive session log: $($_.Exception.Message)"
    }
    if ($gpuConfirmed) {
        try {
            Copy-Item -LiteralPath $log -Destination (Join-Path $logs 'last-gpu-hang.log') -Force -ErrorAction Stop
        } catch {
            Write-Warning "Could not retain GPU failure log: $($_.Exception.Message)"
        }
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
