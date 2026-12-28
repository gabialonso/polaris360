<# ============================================================================================
   Copying to a USB drive, as a user would
   --------------------------------------------------------------------------------------------
   Runs inside the virtual computer, as a user who is not an administrator, with the installed app. The
   drive is pulled out during the copy, plugged in again and ejected from the app. Then another drive
   gets the same game without being pulled out.
   ============================================================================================ #>

param([Parameter(Mandatory)][string]$Setup, [Parameter(Mandatory)][string]$Output)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
Import-Module (Join-Path $PSScriptRoot '../ui/Harness.psm1') -Force

$installed = Join-Path $env:LOCALAPPDATA 'Programs\Polaris360'
$drive = @{ Role = 'RadioButton'; Name = 'POLARIS' }
$copy = @{ Role = 'Button'; Name = 'Copiar 1 juego' }

function Send-Host([string]$Request) {
    $null = Invoke-WebRequest "http://10.0.2.2:8000/$Request" -Method Post
}

function Get-Stick {
    [IO.DriveInfo]::GetDrives() | Where-Object { $_.IsReady -and $_.VolumeLabel -eq 'POLARIS' }
}

Start-UiTest 'usb' $Output
$failure = $null
try {
    Invoke-Step 'install' 'as a user without permissions' {
        $me = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
        if ($me.IsInRole('Administrators')) { throw 'this user is an administrator' }
        $done = Start-Process $Setup '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -PassThru -Wait
        if ($done.ExitCode) { throw "it ended with code $($done.ExitCode)" }
    }
    Invoke-Step 'run' 'polaris add' {
        $text = & "$installed\polaris.exe" add http://10.0.2.2:8000/map.zip 2>&1 | Out-String
        if ($LASTEXITCODE) { throw $text }
    }
    Start-UiApp "$installed\polaris360.exe" @() (Join-Path $Output 'app.log')
    Invoke-UiClick @{ Id = 'section-3'; Name = 'Copiar al USB' }
    Wait-UiElement @{ Name = 'Conecta un USB' }

    Invoke-Step 'plug' 'USB drive' { Send-Host 'plug/pulled' }
    Wait-UiElement $drive -Seconds 60
    Invoke-UiClick @{ Role = 'CheckBox'; Name = 'Seleccionar todo' }
    Invoke-UiClick $copy
    Wait-UiElement @{ Role = 'Button'; Name = 'Cancelar' }
    Invoke-Step 'pull' 'USB drive, during the copy' {
        Start-Sleep 5
        Send-Host 'pull'
    }
    Wait-UiElement @{ Name = 'Map: El USB se desconectó*' } -Seconds 60
    Wait-UiElement $drive -Gone -Seconds 30

    Invoke-Step 'plug' 'USB drive, again' { Send-Host 'plug/pulled' }
    Wait-UiElement $drive -Seconds 60
    Invoke-UiClick $copy
    Wait-UiElement @{ Name = 'Listo: 1 juego copiado y verificado' } -Seconds 180
    Wait-UiElement @{ Role = 'ListItem'; Name = 'Map*Ya está en el USB*' } -Seconds 30

    Invoke-UiClick @{ Role = 'Button'; Name = 'Expulsar' }
    Wait-UiElement @{ Name = 'Ya puedes sacar el USB' } -Seconds 30
    Wait-UiElement $drive -Gone -Seconds 30
    Invoke-Step 'assert' 'Windows let the drive go' {
        if (Get-Stick) { throw 'the drive is still there' }
    }

    Invoke-Step 'plug' 'another USB drive' {
        Send-Host 'pull'
        Start-Sleep 3
        Send-Host 'plug/fresh'
    }
    Wait-UiElement $drive -Seconds 60
    Invoke-UiClick $copy
    Wait-UiElement @{ Name = 'Listo: 1 juego copiado y verificado' } -Seconds 180
    Wait-UiElement @{ Role = 'ListItem'; Name = 'Map*Ya está en el USB*' } -Seconds 30

    Invoke-UiClick @{ Role = 'Button'; Name = 'Expulsar' }
    Wait-UiElement @{ Name = 'Ya puedes sacar el USB' } -Seconds 30
    Wait-UiElement $drive -Gone -Seconds 30
    Invoke-Step 'assert' 'Windows let the drive go' {
        if (Get-Stick) { throw 'the drive is still there' }
    }
    Stop-UiApp
} catch {
    $failure = $_
} finally {
    Remove-UiApp
    Complete-Trace $failure
}
if ($failure) { throw $failure }
