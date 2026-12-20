# Run the six offline compiler/regression commands after the Release build.
param([string]$Label='rust', [string]$Python='python')
$ErrorActionPreference='Stop'
$root=Split-Path -Parent $PSScriptRoot
$groups=[ordered]@{
    diagnostics='check --offline --locked -p cinder-gpu --features diagnostics'
    game='test --offline --locked -p cinder-game --lib'
    gpu='test --offline --locked -p cinder-gpu --lib'
    patch='test --offline --locked -p cinder-gpu --test build_patch'
    hle='test --offline --locked -p cinder-hle --lib'
    bins='test --offline --locked -p cinder --bins'
}
$bad=@()
foreach($key in $groups.Keys){
    $arguments=$groups[$key].Split(' ')
    $out=Join-Path $root "qa\$Label-$key.log"
    if(Test-Path -LiteralPath $out){ throw "Use a new label: $out" }
    $prevEap=$ErrorActionPreference
    $ErrorActionPreference='Continue'
    try{
        & $Python -E -s -B -X utf8 "$PSScriptRoot\build.py" @arguments *> $out
        $code=$LASTEXITCODE
    }finally{
        $ErrorActionPreference=$prevEap
    }
    $matches_=Get-Content -LiteralPath $out | Select-String 'test result:|legacy_windows_blobs_are_ignored_and_incomplete_identity_reuses_only_memory|Finished .*profile|^error'
    Write-Output "$key exit=$code"
    Write-Output $matches_.Line
    if($code -ne 0 -or ($key -ne 'diagnostics' -and !($matches_.Line -match 'test result: ok. [1-9]'))){ $bad+=$key }
    if($key -eq 'gpu' -and !($matches_.Line -match 'legacy_windows_blobs_are_ignored_and_incomplete_identity_reuses_only_memory \.\.\. ok')){ $bad+='scope' }
}
if($bad.Count){ throw "Regressions failed: $bad" }
