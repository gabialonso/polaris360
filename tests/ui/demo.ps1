<# ============================================================================================
   The real window with made-up games
   --------------------------------------------------------------------------------------------
   pwsh tests/ui/demo.ps1 -App target/debug/polaris360.exe
   ============================================================================================ #>

param([Parameter(Mandatory)][string]$App, [string]$Output = 'target/ui-tests/demo')

$ErrorActionPreference = 'Stop'
Import-Module (Join-Path $PSScriptRoot 'Harness.psm1') -Force

$search = @{ Id = 'search'; Role = 'Edit' }
$condor = @{ Role = 'ListItem'; Name = 'Red Condor*' }
$other = @{ Role = 'ListItem'; Name = 'Eastern Mist*' }
$settings = @{ Id = 'section-4'; Name = 'Ajustes' }

Start-UiTest 'demo' $Output
$failure = $null
try {
    Start-UiApp (Resolve-Path $App) '--demo' (Join-Path $Output 'app.log')
    Wait-UiElement $condor
    Wait-UiElement $other

    Set-UiText $search 'condor'
    Assert-UiElement $search @{ Text = 'condor' }
    Wait-UiElement $other -Gone
    Wait-UiElement $condor

    Invoke-UiClick $settings
    Assert-UiElement $settings @{ Selected = $true }
    Wait-UiElement @{ Name = 'Carpeta de descarga' }
    Wait-UiElement $condor -Gone
    Stop-UiApp
} catch {
    $failure = $_
} finally {
    Remove-UiApp
    Complete-Trace $failure
}
if ($failure) { throw $failure }
