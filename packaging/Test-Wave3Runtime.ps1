# Run in a fresh powershell.exe -NoProfile process. No game, GUI or DLL load.
$ErrorActionPreference = 'Stop'
$source = (Resolve-Path (Join-Path $PSScriptRoot '..\Cinder\bin\launch.ps1')).Path
$tokens=$null
$errors=$null
$tree=[System.Management.Automation.Language.Parser]::ParseFile($source,[ref]$tokens,[ref]$errors)
if ($errors) {throw ($errors | Out-String)}
foreach ($functionName in 'Test-CinderFsrFolder','Set-CinderRuntimeOptions','Set-CinderFsrPolicy') {
    $functionAst=$tree.Find({param($node) $node -is [System.Management.Automation.Language.FunctionDefinitionAst] -and $node.Name -eq $functionName},$false)
    if (!$functionAst) {throw "Missing $functionName"}
    . ([scriptblock]::Create($functionAst.Extent.Text))
}
# Execute only the defaults and ini parser against a disposable path.
$parser=$tree.EndBlock.Statements | Where-Object {
    $_.Extent.Text.StartsWith('$opt = @{') -or $_.Extent.Text.StartsWith('if (Test-Path -LiteralPath $ini) {')
}
if ($parser.Count -ne 2) {throw 'Unexpected option parser structure'}
$checks=0
function Assert-Policy([bool]$ok,[string]$message) {
    if (!$ok) {throw $message}
    $script:checks++
}
function Assert-Rejected([scriptblock]$action) {
    $rejected=$false
    try { & $action | Out-Null } catch { $rejected=$true }
    Assert-Policy $rejected 'Expected rejection'
}
$temp=[IO.Path]::GetFullPath([IO.Path]::GetTempPath())
$root=Join-Path $temp ('Cinder-Wave3-'+[guid]::NewGuid().ToString('N'))
$null=[IO.Directory]::CreateDirectory($root)
try {
    $folder=Join-Path $root 'test #1'
    $null=[IO.Directory]::CreateDirectory($folder)
    $ini=Join-Path $root 'test.ini'
    foreach ($statement in $parser) {. ([scriptblock]::Create($statement.Extent.Text))}
    $publicKeys = @(Get-Content (Join-Path $PSScriptRoot '..\Cinder\options.example.ini') |
        ForEach-Object { if ($_ -match '^(\w+)\s*=') { $Matches[1] } })
    Assert-Policy ($publicKeys.Count -eq 154 -and $opt.Count -eq 155 -and
        !(Compare-Object -CaseSensitive @($opt.Keys) ($publicKeys + 'drop_pause'))) 'Public/runtime key sets'
    Assert-Policy ($opt.near_texture_protect -ceq 'off') 'No default texture protection'
    foreach ($setting in 'on','off') {
        $opt.near_texture_protect = $setting
        Set-CinderRuntimeOptions $opt $false
        Assert-Policy ($env:CINDER_NEAR_TEXTURE_PROTECT -ceq $(if ($setting -eq 'on') {'1'} else {$null})) 'Texture pressure policy'
    }
    $opt.near_texture_protect = 'invalid'
    Assert-Rejected { Set-CinderRuntimeOptions $opt $false -ValidateOnly }
    $opt.near_texture_protect = 'off'
    $enabled='smh_opt','rdna_opt','fg_cap_low_latency','background_quiet'
    $experiments=$enabled + @('place_values','auto_vrr','uav_clear','heap_not_zeroed','external_pacing','lighting_diag','jitter_diag')
    Assert-Policy ($opt.smh_opt -eq 'on' -and $opt.rdna_opt -eq 'on') 'AMD pack defaults'
    Set-CinderRuntimeOptions $opt $false
    foreach ($key in $experiments) {
        $flag=if ($key -in $enabled) {'1'} else {'0'}
        Assert-Policy ([Environment]::GetEnvironmentVariable('CINDER_'+$key.ToUpperInvariant()) -ceq $flag) "Startup $key"
    }
    Assert-Policy ($opt.place_values -eq 'off') 'AMD value placement defaults off'
    $raw=@('place_values = ON ; FULL','smh_opt = ON ; hair','rdna_opt = on','auto_vrr = ON ; enabled','texevents_soft_mb = 128',('fsr_custom_path = "'+$folder+'" ; test'))
    [IO.File]::WriteAllLines($ini,[string[]]$raw)
    foreach ($statement in $parser) {. ([scriptblock]::Create($statement.Extent.Text))}
    Assert-Policy ($opt.fsr_custom_path -eq $folder -and $opt.auto_vrr -eq 'on') 'Quoted path parsing'
    Set-CinderRuntimeOptions $opt $false
    Assert-Policy ($env:CINDER_SMH_OPT -eq '1' -and $env:CINDER_RDNA_OPT -eq '1') 'Parse AMD options'
    Assert-Policy ($env:CINDER_PLACE_VALUES -eq '1') 'AMD value placement parsed and enabled'
    Set-CinderRuntimeOptions $opt $true
    Assert-Policy ($env:CINDER_PLACE_VALUES -eq '0') 'Recovery disables AMD value placement'
    $invalidPlacement=$opt.Clone()
    $invalidPlacement.place_values='auto'
    Assert-Rejected {Set-CinderRuntimeOptions $invalidPlacement $false -ValidateOnly}
    Assert-Policy ($env:CINDER_SMH_OPT -eq '0' -and $env:CINDER_RDNA_OPT -eq '0') 'Recovery disables both packs'
    $invalid=$opt.Clone()
    $invalid.smh_opt='stock'
    Assert-Rejected {Set-CinderRuntimeOptions $invalid $false -ValidateOnly}
    Set-CinderRuntimeOptions $opt $false
    Assert-Policy ($env:CINDER_AUTO_VRR -eq '1' -and $env:CINDER_TEXEVENTS_SOFT_MB -eq '128') 'Parse runtime options'
    Assert-Policy (!$env:CINDER_FG_CAR_FIX -and $env:CINDER_UAV_CLEAR -eq '0') 'Stock defaults'
    $defaults=Get-Content -LiteralPath (Join-Path $PSScriptRoot '..\Cinder\options.example.ini') -Raw
    foreach($switch in 'smh_opt','rdna_opt','place_values','auto_vrr','fg_cap_low_latency','external_pacing','uav_clear','background_quiet','heap_not_zeroed','lighting_diag','jitter_diag','fsr_disable_custom','fg_car_fix','fg_edge_fix') {
        $fixture=$opt.Clone()
        $fixture[$switch]='on'
        Set-CinderRuntimeOptions $fixture $false
        Assert-Policy ([Environment]::GetEnvironmentVariable('CINDER_'+$switch.ToUpperInvariant()) -eq '1') $switch
        $fixture[$switch]='off'
        Set-CinderRuntimeOptions $fixture $false
        Assert-Policy ([Environment]::GetEnvironmentVariable('CINDER_'+$switch.ToUpperInvariant()) -eq '0') "Explicit off $switch"
        $default=if ($switch -in 'fg_car_fix','fg_edge_fix') {'stock'} elseif ($switch -in $enabled) {'on'} else {'off'}
        Assert-Policy ($defaults -match "(?m)^$switch\s*=\s*$default\s*$") "Template $switch"
    }
    $normal=$opt
    $Recovery=$true
    [IO.File]::WriteAllText($ini,'fsr_custom_path = "broken')
    foreach ($statement in $parser) {. ([scriptblock]::Create($statement.Extent.Text))}
    Assert-Policy (!$opt.fsr_custom_path) 'Malformed custom path does not block Recovery'
    $Recovery=$false
    $opt=$normal
    Set-CinderRuntimeOptions $opt $false
    $bad=$opt.Clone();$bad.uav_clear='maybe'
    Assert-Rejected {Set-CinderRuntimeOptions $bad $false}
    $bad=$opt.Clone();$bad.texevents_soft_mb='-1'
    Assert-Rejected {Set-CinderRuntimeOptions $bad $false}
    Assert-Rejected {Test-CinderFsrFolder '..\test'}
    Assert-Rejected {Test-CinderFsrFolder ($folder+'\..\test #1')}
    foreach ($name in 'loader','upscaler','framegeneration') {
        Assert-Rejected {Test-CinderFsrFolder $folder}
        [IO.File]::WriteAllText((Join-Path $folder ('amd_fidelityfx_'+$name+'_dx12.dll')),'fixture')
    }
    Assert-Policy (!(Test-CinderFsrFolder $folder)) 'No proxy yet'
    $redirect=Join-Path $root 'redirect'
    $null=New-Item -ItemType Junction -Path $redirect -Target $folder
    try { Assert-Rejected {Test-CinderFsrFolder $redirect} }
    finally { [IO.Directory]::Delete($redirect) }
    [IO.File]::WriteAllText((Join-Path $folder 'rdna3_mlfg.ini'),'fixture')
    Assert-Policy (Test-CinderFsrFolder $folder) 'Proxy detection'
    $env:CINDER_FSR_CUSTOM_PATH=$folder
    $env:CINDER_FSR_PROXY='0'
    $env:CINDER_HDR='0'
    $env:CINDER_FRAME_GENERATOR='fsr'
    Assert-Rejected {Set-CinderFsrPolicy $opt $root $false}
    $opt.auto_vrr='off'
    $opt.fg_car_fix='off'
    $opt.fg_edge_fix='off'
    Set-CinderRuntimeOptions $opt $false
    $env:CINDER_FSR_PROXY='1'
    Assert-Policy ($env:CINDER_FG_CAP_LOW_LATENCY -eq '1') 'Missing low latency key inherits on'
    Assert-Rejected {Set-CinderFsrPolicy $opt $root $false}
    $opt.fg_cap_low_latency='off'
    Set-CinderRuntimeOptions $opt $false
    Set-CinderFsrPolicy $opt $root $false
    Assert-Policy ($env:CINDER_FG_CAR_FIX -eq '0' -and $env:CINDER_FG_EDGE_FIX -eq '0') 'Safe link'
    $env:CINDER_HDR='1'
    Assert-Rejected {Set-CinderFsrPolicy $opt $root $false}
    $env:CINDER_HDR='0'
    $env:CINDER_FRAME_GENERATOR='xess'
    Assert-Rejected {Set-CinderFsrPolicy $opt $root $false}
    foreach ($safe in $false,$true) {
        $opt.fsr_disable_custom=if ($safe) {'off'} else {'on'}
        $env:CINDER_FSR_DISABLE_CUSTOM='0'
        $env:CINDER_FSR_PATH='wrong'
        $env:CINDER_FSR_CUSTOM_PATH='wrong'
        $env:CINDER_FSR_PROXY='1'
        if ($safe) {
            $env:CINDER_NEAR_TEXTURE_PROTECT = '1'
            foreach ($key in $experiments) {
                $opt[$key]='on'
                [Environment]::SetEnvironmentVariable('CINDER_'+$key.ToUpperInvariant(),'1')
            }
        }
        Set-CinderFsrPolicy $opt $root $safe
        Assert-Policy (!$env:CINDER_FSR_CUSTOM_PATH -and $env:CINDER_FSR_DISABLE_CUSTOM -eq '1' -and
            $env:CINDER_FSR_PROXY -eq '0' -and $env:CINDER_FSR_PATH -eq (Join-Path $root 'fsr')) 'Official FSR'
    }
    foreach ($key in $experiments) {
        Assert-Policy ([Environment]::GetEnvironmentVariable('CINDER_'+$key.ToUpperInvariant()) -ceq '0') "Recovery disables $key after overrides"
    }
    Assert-Policy ($env:CINDER_TEXEVENTS_SOFT_MB -eq '256' -and !$env:CINDER_FG_CAR_FIX -and !$env:CINDER_FG_EDGE_FIX) 'Recovery defaults'
    Assert-Policy ($null -eq $env:CINDER_NEAR_TEXTURE_PROTECT) 'Recovery clears texture protection after overrides'
    Write-Output "launch.ps1 AST OK. $checks policy checks passed."
} finally {
    if ([IO.Path]::GetDirectoryName([IO.Path]::GetFullPath($root)) -eq $temp.TrimEnd('\') -and
        [IO.Path]::GetFileName($root) -match '^Cinder-Wave3-[0-9a-f]{32}$') {
        foreach ($name in 'loader','upscaler','framegeneration') {
            [IO.File]::Delete((Join-Path $folder ('amd_fidelityfx_'+$name+'_dx12.dll')))
        }
        [IO.File]::Delete((Join-Path $folder 'rdna3_mlfg.ini'))
        [IO.File]::Delete($ini)
        [IO.Directory]::Delete($folder)
        [IO.Directory]::Delete($root)
    }
}
