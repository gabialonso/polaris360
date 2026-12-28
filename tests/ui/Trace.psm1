# Records every step of a UI test: trace.json, pictures before and after, and the tree on failure.

$ErrorActionPreference = 'Stop'
$script:Run = $null

# Capture and Dump receive the path to write; Harness.psm1 gives the real ones.
function Start-Trace([string]$Name, [string]$Output, [scriptblock]$Capture, [scriptblock]$Dump) {
    New-Item -ItemType Directory -Force $Output | Out-Null
    $script:Run = @{
        Output  = (Resolve-Path $Output).Path
        Capture = $Capture
        Dump    = $Dump
        Trace   = [ordered]@{
            name    = $Name
            started = [DateTime]::UtcNow.ToString('o')
            result  = 'running'
            steps   = [Collections.Generic.List[object]]::new()
        }
    }
    Save-Trace
}

# Written after every step, so that a test cut short leaves what it did.
function Save-Trace {
    $path = Join-Path $script:Run.Output 'trace.json'
    $script:Run.Trace | ConvertTo-Json -Depth 5 | Set-Content -Encoding utf8 $path
}

# The name of the file, or null: evidence that cannot be saved must not hide the result.
function Save-Evidence([scriptblock]$Save, [string]$File) {
    try {
        & $Save (Join-Path $script:Run.Output $File) | Out-Null
        $File
    } catch {
        Write-Warning "could not save ${File}: $_"
        $null
    }
}

# Runs Body as one step and returns its value. A failure is recorded and thrown again.
function Invoke-Step([string]$Action, [string]$Selector, [scriptblock]$Body) {
    $number = $script:Run.Trace.steps.Count + 1
    $prefix = '{0:d2}-{1}' -f $number, $Action
    $step = [ordered]@{
        number     = $number
        action     = $Action
        selector   = $Selector
        result     = 'passed'
        durationMs = 0
        error      = $null
        before     = Save-Evidence $script:Run.Capture "$prefix-before.png"
        after      = $null
        tree       = $null
    }
    $failure = $null
    $watch = [Diagnostics.Stopwatch]::StartNew()
    try {
        $value = & $Body
    } catch {
        $failure = $_
    }
    $step.durationMs = $watch.ElapsedMilliseconds
    $step.after = Save-Evidence $script:Run.Capture "$prefix-after.png"
    if ($failure) {
        $step.result = 'failed'
        $step.error = $failure.Exception.Message
        $step.tree = Save-Evidence $script:Run.Dump "$prefix-tree.txt"
    }
    $script:Run.Trace.steps.Add($step)
    Save-Trace
    Write-Host ('{0,-6} {1} {2} ({3} ms) {4}' -f $step.result, $Action, $Selector, $step.durationMs, $step.error)
    if ($failure) { throw $failure }
    $value
}

function Format-Cell([string]$Text) {
    $Text -replace '\r?\n', ' ' -replace '\|', '\|'
}

# Closes the trace and adds it to the summary of the job. Failure is what stopped the test, if any.
function Complete-Trace($Failure) {
    $trace = $script:Run.Trace
    $trace.result = if ($Failure) { 'failed' } else { 'passed' }
    if ($Failure) { $trace.error = "$Failure" }
    Save-Trace
    if (-not $env:GITHUB_STEP_SUMMARY) { return }
    $lines = @("### $($trace.name): $($trace.result)", '')
    if ($Failure) { $lines += (Format-Cell "$Failure"), '' }
    $lines += '| # | Action | Selector | Result | ms | Error |', '|---|---|---|---|---|---|'
    foreach ($step in $trace.steps) {
        $cells = $step.number, $step.action, $step.selector, $step.result, $step.durationMs, $step.error
        $lines += '| ' + (($cells | ForEach-Object { Format-Cell "$_" }) -join ' | ') + ' |'
    }
    ($lines + '') | Add-Content -Encoding utf8 $env:GITHUB_STEP_SUMMARY
}

Export-ModuleMember Start-Trace, Invoke-Step, Complete-Trace
