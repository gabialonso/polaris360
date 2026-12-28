; ============================================================================================
; Installer
; --------------------------------------------------------------------------------------------
; Built by windows.ps1. It installs for the current user, so it does not ask for an administrator, and
; registers polaris360: links. It waits for the app to be closed, which the mutex tells. Uninstalling
; leaves the games, the covers and the list where they are.
; ============================================================================================

[Setup]
AppId={{6E1C9C0B-6A0C-4F0E-9C3B-7F3B0C1D3600}
AppName=Polaris360
AppVersion={#Version}
AppVerName=Polaris360 {#Version}
AppPublisher=gabialonso
AppPublisherURL=https://github.com/gabialonso/polaris360
AppMutex=Polaris360
VersionInfoVersion={#Version}
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
DefaultDirName={autopf}\Polaris360
DisableDirPage=yes
DisableProgramGroupPage=yes
SetupIconFile=..\docs\brand\icon.ico
UninstallDisplayIcon={app}\polaris360.exe
WizardStyle=modern
SolidCompression=yes
OutputDir=..\target\installer
OutputBaseFilename=Polaris360-Setup

[Languages]
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[Files]
Source: "..\target\installer\app\*"; DestDir: "{app}"; Flags: recursesubdirs ignoreversion

[Icons]
Name: "{autoprograms}\Polaris360"; Filename: "{app}\polaris360.exe"

[Registry]
Root: HKA; Subkey: "Software\Classes\polaris360"; ValueType: string; ValueData: "URL:Polaris360"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\polaris360"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\polaris360\DefaultIcon"; ValueType: string; ValueData: "{app}\polaris360.exe"
Root: HKA; Subkey: "Software\Classes\polaris360\shell\open\command"; ValueType: string; ValueData: """{app}\polaris360.exe"" ""%1"""

[Run]
Filename: "{app}\polaris360.exe"; Description: "{cm:LaunchProgram,Polaris360}"; Flags: nowait postinstall skipifsilent
