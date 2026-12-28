<# ============================================================================================
   The real window with made-up games
   --------------------------------------------------------------------------------------------
   pwsh tests/ui/demo.ps1 -App target/debug/polaris360.exe
   The list only creates the rows in sight, so the game to look for appears once the others are gone.
   ============================================================================================ #>

param([Parameter(Mandatory)][string]$App, [string]$Output = 'target/ui-tests/demo')

$ErrorActionPreference = 'Stop'
Import-Module (Join-Path $PSScriptRoot 'Harness.psm1') -Force

$search = @{ Id = 'search'; Role = 'Edit' }
$condor = @{ Role = 'ListItem'; Name = 'Red Condor*' }
$first = @{ Role = 'ListItem'; Name = 'Gravel 40*' }
$settings = @{ Id = 'section-4'; Name = 'Ajustes' }

Start-UiTest 'demo' $Output
$failure = $null
try {
    Start-UiApp (Resolve-Path $App) '--demo' (Join-Path $Output 'app.log')
    Wait-UiElement $first

    Set-UiText $search 'condor'
    Assert-UiElement $search @{ Text = 'condor' }
    Wait-UiElement $first -Gone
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
