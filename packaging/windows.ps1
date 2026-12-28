<# ============================================================================================
   Windows installer
   --------------------------------------------------------------------------------------------
   From any folder, with Rust, 7-Zip and Inno Setup 6 installed: pwsh packaging/windows.ps1

   It leaves target/installer/Polaris360-Setup.exe. The official aria2 and 7-Zip go inside, pinned by
   their checksums; this 7-Zip also reads RAR.
   ============================================================================================ #>

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

$root = Split-Path $PSScriptRoot
$out = Join-Path $root 'target/installer'
$app = Join-Path $out 'app'
if (Test-Path $app) { throw "$app already exists: delete it to build again" }
$null = New-Item -ItemType Directory $app, "$app/licenses" -Force

function Get-Pinned([string]$Url, [string]$Hash) {
    $file = Join-Path $out (Split-Path -Leaf $Url)
    Invoke-WebRequest $Url -OutFile $file
    if ((Get-FileHash $file).Hash -ne $Hash) { throw "the checksum of $file does not match" }
    $folder = "$file.files"
    7z x $file "-o$folder" -y | Out-Null
    $folder
}

$aria2 = Get-Pinned 'https://github.com/aria2/aria2/releases/download/release-1.37.0/aria2-1.37.0-win-64bit-build1.zip' `
    '67d015301eef0b612191212d564c5bb0a14b5b9c4796b76454276a4d28d9b288'
$seven = Get-Pinned 'https://github.com/ip7z/7zip/releases/download/26.06/7z2606-x64.exe' `
    '9b697f65ecc2d9b0152f5ee96d72dde522a7827690349d9307935dacf40f42ec'

Push-Location $root
try {
    cargo build --release --locked
    $version = (cargo metadata --no-deps --format-version 1 | ConvertFrom-Json).packages.
        Where({ $_.name -eq 'polaris-ui' }).version
} finally {
    Pop-Location
}

Copy-Item "$root/target/release/polaris360.exe", "$root/target/release/polaris.exe" $app
Copy-Item "$aria2/*/aria2c.exe", "$seven/7z.exe", "$seven/7z.dll" $app
Copy-Item "$PSScriptRoot/windows-licenses.txt" "$app/licenses/README.txt"
Copy-Item "$root/LICENSE" "$app/licenses/polaris360.txt"
Copy-Item "$root/crates/xbox/LICENSE-iso2god" "$app/licenses/iso2god.txt"
Copy-Item "$root/assets/fonts/selawik/LICENSE.txt" "$app/licenses/selawik.txt"
Copy-Item "$aria2/*/COPYING" "$app/licenses/aria2.txt"
Copy-Item "$aria2/*/LICENSE.OpenSSL" "$app/licenses/aria2-openssl.txt"
Copy-Item "$seven/License.txt" "$app/licenses/7zip.txt"

& "${env:ProgramFiles(x86)}/Inno Setup 6/ISCC.exe" /Qp "/DVersion=$version" "$PSScriptRoot/windows.iss"
Get-Item "$out/Polaris360-Setup.exe"
