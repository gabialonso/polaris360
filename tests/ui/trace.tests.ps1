<# ============================================================================================
   Tests of the trace
   --------------------------------------------------------------------------------------------
   Without any window, on any system: pwsh tests/ui/trace.tests.ps1
   ============================================================================================ #>

$ErrorActionPreference = 'Stop'
Import-Module (Join-Path $PSScriptRoot 'Trace.psm1') -Force

function Assert($Condition, [string]$What) {
    if (-not $Condition) { throw "failed: $What" }
}

$output = Join-Path ([IO.Path]::GetTempPath()) "polaris-trace-$PID"
$summary = $env:GITHUB_STEP_SUMMARY
try {
    New-Item -ItemType Directory $output | Out-Null
    $env:GITHUB_STEP_SUMMARY = Join-Path $output 'summary.md'
    $read = { Get-Content -Raw (Join-Path $output 'trace.json') | ConvertFrom-Json }
    $write = { param($path) Set-Content $path 'evidence' }

    Start-Trace 'sample' $output $write $write
    Assert ((& $read).steps.Count -eq 0) 'a trace starts empty'
    $value = Invoke-Step 'click' 'Name=Ñandú' { Start-Sleep -Milliseconds 30; 'value' }
    Assert ($value -eq 'value') 'a step returns only what its body returns'
    $trace = & $read
    $step = $trace.steps[0]
    Assert ($trace.result -eq 'running') 'the trace is not finished'
    Assert ($step.number -eq 1 -and $step.action -eq 'click' -and $step.selector -eq 'Name=Ñandú') 'what was done'
    Assert ($step.result -eq 'passed' -and $null -eq $step.error -and $null -eq $step.tree) 'it passed'
    Assert ($step.durationMs -ge 25 -and $step.durationMs -lt 5000) 'the duration is real'
    foreach ($file in $step.before, $step.after) {
        Assert (Test-Path (Join-Path $output $file)) "$file exists"
    }

    $thrown = $null
    try { Invoke-Step 'wait' 'Id=a|b' { throw "not`nthere" } } catch { $thrown = $_ }
    Assert ("$thrown" -eq "not`nthere") 'a failure reaches the test'
    $step = (& $read).steps[1]
    Assert ($step.result -eq 'failed' -and $step.error -eq "not`nthere") 'the failure is recorded'
    Assert ($step.after -and (Test-Path (Join-Path $output $step.tree))) 'a failure leaves a picture and the tree'

    Complete-Trace $thrown
    Assert ((& $read).result -eq 'failed') 'the trace failed'
    $text = Get-Content -Raw $env:GITHUB_STEP_SUMMARY
    Assert ($text.Contains('### sample: failed')) 'the summary has the result'
    Assert ($text.Contains('| 2 | wait | Id=a\|b | failed |')) 'the summary has the steps'
    Assert ($text.Contains('| not there |')) 'an error does not break the table'
    Start-Trace 'blind' $output { throw 'no screen' } $write
    Invoke-Step 'click' 'Id=a' {} 3> $null
    Complete-Trace
    $trace = & $read
    Assert ($trace.result -eq 'passed' -and $trace.steps[0].result -eq 'passed') 'it still passes'
    Assert ($null -eq $trace.steps[0].before) 'a missing picture is not listed'
} finally {
    $env:GITHUB_STEP_SUMMARY = $summary
    if (Test-Path $output) { Remove-Item -Recurse $output }
}
Write-Host 'trace: ok'
