<# ============================================================================================
   Start inside Windows
   --------------------------------------------------------------------------------------------
   Runs when the user logs in, with the PowerShell that Windows brings. It fetches the current one, which
   the harness needs, runs the test and sends back what it left.
   ============================================================================================ #>

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$from = 'http://10.0.2.2:8000'
$work = Join-Path $env:USERPROFILE 'polaris-test'

try {
    $null = New-Item -ItemType Directory $work
    foreach ($file in 'pwsh.zip', 'tests.zip', 'Polaris360-Setup.exe') {
        Invoke-WebRequest "$from/$file" -UseBasicParsing -OutFile "$work\$file"
    }
    Expand-Archive "$work\pwsh.zip" "$work\pwsh"
    Expand-Archive "$work\tests.zip" "$work\tests"
    $ErrorActionPreference = 'Continue'
    $log = & "$work\pwsh\pwsh.exe" -NoProfile -ExecutionPolicy Bypass -File "$work\tests\usb\guest.ps1" `
        -Setup "$work\Polaris360-Setup.exe" -Output "$work\out" 2>&1 | Out-String
} catch {
    $log = "$log`n$_"
}
$null = Invoke-WebRequest "$from/log" -Method Post -Body ([Text.Encoding]::UTF8.GetBytes($log)) -UseBasicParsing
if (Test-Path "$work\out") {
    Compress-Archive "$work\out\*" "$work\out.zip"
    $null = Invoke-WebRequest "$from/results" -Method Post -InFile "$work\out.zip" -UseBasicParsing
}
$null = Invoke-WebRequest "$from/done" -Method Post -UseBasicParsing
