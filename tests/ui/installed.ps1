<# ============================================================================================
   The installed app
   --------------------------------------------------------------------------------------------
   pwsh tests/ui/installed.ps1 -Setup target/installer/Polaris360-Setup.exe

   Installs it as a user would, checks that it only needs what it brings, operates the real window with
   an empty list and uninstalls it. PATH keeps only Windows itself, to resemble a clean computer. The
   data goes to a new folder.
   ============================================================================================ #>

param([Parameter(Mandatory)][string]$Setup, [string]$Output = 'target/ui-tests/installed')

$ErrorActionPreference = 'Stop'
Import-Module (Join-Path $PSScriptRoot 'Harness.psm1') -Force

$python = (Get-Command python).Source
$Setup = Resolve-Path $Setup
$installed = Join-Path $env:LOCALAPPDATA 'Programs\Polaris360'
$scheme = 'HKCU:\Software\Classes\polaris360'
$work = Join-Path ([IO.Path]::GetTempPath()) "polaris-installed-$PID"
$null = New-Item -ItemType Directory "$work\web", "$work\data", "$work\games"
$env:XDG_DATA_HOME = "$work\data"
$env:PATH = "$env:SystemRoot\System32;$env:SystemRoot"

function Invoke-Setup([string]$Path) {
    $done = Start-Process $Path '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -PassThru
    if (-not $done.WaitForExit(120000)) { throw 'it did not finish in 2 minutes' }
    if ($done.ExitCode) { throw "it ended with code $($done.ExitCode)" }
}

function Invoke-Polaris([string[]]$Arguments) {
    $text = & "$installed\polaris.exe" @Arguments 2>&1 | Out-String
    if ($LASTEXITCODE) { throw "polaris $Arguments ended with code ${LASTEXITCODE}: $text" }
    $text
}

Start-UiTest 'installed' $Output
$failure = $null
$web = $null
try {
    Invoke-Step 'install' (Split-Path -Leaf $Setup) {
        Invoke-Setup $Setup
        if ([Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes("$installed\polaris360.exe")) -match 'VCRUNTIME140') {
            throw 'it needs the Visual C++ runtime, which a clean Windows does not have'
        }
    }
    Invoke-Step 'run' 'polaris doctor' {
        $text = Invoke-Polaris 'doctor'
        if ($text -notmatch 'aria2c' -or $text -notmatch '7z' -or $text -match 'FALTA|no abre RAR') { throw $text }
    }
    Invoke-Step 'run' 'polaris add: download and extract a ZIP' {
        Set-Content "$work\web\note.txt" 'hello'
        Compress-Archive "$work\web\note.txt" "$work\web\demo.zip"
        $script:web = Start-Process $python '-m', 'http.server', '8765', '--bind', '127.0.0.1' `
            -WorkingDirectory "$work\web" -PassThru -WindowStyle Hidden
        $watch = [Diagnostics.Stopwatch]::StartNew()
        while (-not (Test-Connection 127.0.0.1 -TcpPort 8765 -Quiet)) {
            if ($watch.Elapsed.TotalSeconds -gt 30) { throw 'the local server did not start' }
            Start-Sleep -Milliseconds 200
        }
        $text = & "$installed\polaris.exe" add --dir "$work\games" http://127.0.0.1:8765/demo.zip 2>&1 | Out-String
        $note = Get-ChildItem "$work\games" -Recurse -Filter note.txt
        if (-not $note -or (Get-Content $note) -ne 'hello') { throw "nothing was extracted: $text" }
    }

    Start-UiApp "$installed\polaris360.exe" @() (Join-Path $Output 'app.log')
    Invoke-Step 'open' 'polaris360:https://example.org/homebrew.7z' {
        Start-Process 'polaris360:https://example.org/homebrew.7z'
    }
    Wait-UiElement @{ Name = 'https://example.org/homebrew.7z' }
    Invoke-Step 'assert' 'a single window' {
        Start-Sleep 2
        $count = @(Get-Process polaris360).Count
        if ($count -ne 1) { throw "$count copies are open" }
    }

    Invoke-UiClick @{ Id = 'section-4'; Name = 'Ajustes' }
    Invoke-UiClick @{ Role = 'Button'; Name = 'Cambiar' }
    Wait-UiElement @{ Role = 'Window'; Name = 'Carpeta de descarga' }
    Invoke-UiClick @{ Id = '2'; Role = 'Button' }
    Wait-UiElement @{ Role = 'Window'; Name = 'Carpeta de descarga' } -Gone
    Stop-UiApp

    Invoke-Step 'uninstall' 'Polaris360' {
        Invoke-Setup "$installed\unins000.exe"
        $watch = [Diagnostics.Stopwatch]::StartNew()
        while ((Test-Path $installed) -and $watch.Elapsed.TotalSeconds -lt 20) { Start-Sleep -Milliseconds 200 }
        if (Test-Path $installed) { throw "files were left in $installed" }
        if (Test-Path $scheme) { throw 'the links are still registered' }
        if (-not (Get-ChildItem "$work\games" -Recurse -Filter note.txt)) { throw 'it deleted the downloads' }
    }
} catch {
    $failure = $_
} finally {
    Remove-UiApp
    if ($web -and -not $web.HasExited) { $web.Kill() }
    Complete-Trace $failure
}
if ($failure) { throw $failure }
