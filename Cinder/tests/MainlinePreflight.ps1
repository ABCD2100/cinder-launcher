# Read-only identity checks. Does not start the launcher, runtime or any child
# process. Run from PowerShell with: & .\tests\MainlinePreflight.ps1
$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $PSScriptRoot
$bin = Join-Path $here 'bin'
$runtime = Join-Path $bin 'cinder.exe'
$buildFile = Join-Path $here 'BUILD.txt'
$slotFile = Join-Path $here 'slot.py'
$tokens = $errors = $null
$ast = [Management.Automation.Language.Parser]::ParseFile((Join-Path $bin 'launch.ps1'), [ref]$tokens, [ref]$errors)
if ($errors) { throw "Invalid launch.ps1 syntax: $errors" }
# Do not dot-source launch.ps1. Evaluate only its read-only top-level guard.
$guard = @($ast.EndBlock.Statements | Where-Object {
    $_ -is [Management.Automation.Language.FunctionDefinitionAst] -and $_.Name -ceq 'Assert-Mainline'
})
if ($guard.Count -ne 1) { throw 'Expected a single Assert-Mainline function.' }
$body = $guard[0].Body
$allowed = 'Join-Path','Test-Path','Get-Content','Get-FileHash','Where-Object','ConvertFrom-Json'
$unsafe = $body.FindAll({ param($item)
    ($item -is [Management.Automation.Language.CommandAst] -and $item.GetCommandName() -notin $allowed) -or
    $item -is [Management.Automation.Language.InvokeMemberExpressionAst] -or
    $item -is [Management.Automation.Language.RedirectionAst]
}, $true)
if ($unsafe.Count) { throw 'Review the changed guard before running a read-only preflight.' }
$check = $body.GetScriptBlock()
& $check
Write-Output 'PASS installed slot, manifest, BUILD and EXE'
$slotLines = Get-Content -LiteralPath $slotFile -Encoding UTF8
$buildLines = Get-Content -LiteralPath $buildFile -Encoding UTF8
$commit = @($buildLines -cmatch '^CINDER_COMMIT: ')[0]
$digest = @($buildLines -cmatch '^cinder\.exe SHA-256: ')[0]
# Only change the lines seen by the guard. Original file digests still match,
# so the tests detect a missing version or duplicate-field check independently.
function Assert-Rejected($label, $reason, $declarations=$slotLines, $metadata=$buildLines, [switch]$wrongFile) {
    function Get-Content([string]$LiteralPath, [string]$Encoding, [switch]$Raw) {
        if ($LiteralPath -eq $slotFile) { return $declarations }
        if ($LiteralPath -eq $buildFile) { return $metadata }
        Microsoft.PowerShell.Management\Get-Content @PSBoundParameters
    }
    if ($wrongFile) { $runtime = $buildFile }
    try { & $check } catch {
        if ($_.Exception.Message -notlike "$reason*") { throw }
        Write-Output "PASS rejected $label"
        return
    }
    throw "Unexpectedly accepted $label"
}
$badBuild = 'Invalid mainline BUILD'
$other = if ($commit -ceq 'CINDER_COMMIT: next-r1') { 'next-r2' } else { 'next-r1' }
Assert-Rejected 'wrong version' $badBuild -metadata ($buildLines -creplace '^CINDER_COMMIT: .*$', "CINDER_COMMIT: $other")
Assert-Rejected 'duplicate version' $badBuild -metadata ($buildLines + $commit)
Assert-Rejected 'duplicate digest' $badBuild -metadata ($buildLines + $digest)
Assert-Rejected 'malformed digest' $badBuild -metadata ($buildLines -creplace '^cinder\.exe SHA-256: .*$', 'cinder.exe SHA-256: invalid')
Assert-Rejected 'duplicate slot version' 'Invalid mainline version declaration' -declarations ($slotLines + 'COMMIT = "next-r1"')
Assert-Rejected 'duplicate manifest pin' 'Invalid mainline manifest declaration' -declarations ($slotLines + 'MANIFEST_SHA = "invalid"')
Assert-Rejected 'unregistered version suffix' 'Invalid mainline version declaration' -declarations ($slotLines -creplace '^COMMIT = .*$', 'COMMIT = "next-r3-probe-copy"')
Assert-Rejected 'incorrect build suffix' $badBuild -metadata ($buildLines -creplace '^CINDER_COMMIT: .*$', 'CINDER_COMMIT: next-r3-probe-copy')
$badPin = 'MANIFEST_SHA = "' + ('0' * 64) + '"'
Assert-Rejected 'incorrect manifest pin' 'Invalid mainline manifest digest' -declarations ($slotLines -creplace '^MANIFEST_SHA = .*$', $badPin)
Assert-Rejected 'changed executable' 'Mainline EXE and BUILD do not match' -wrongFile
