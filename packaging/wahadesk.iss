; F11-04: WahaDesk Windows Installer Script (Inno Setup 6+)
; Build via `scripts\build-release.ps1` after compiling release binaries.

#define MyAppName "WahaDesk"
#define MyAppVersion "0.2.0"
#define MyAppPublisher "WahaDesk Contributors"
#define MyAppExeName "wahadesk.exe"

[Setup]
AppId={{8D62C6E7-7E6B-4C4D-B4D5-9F3A7B1B0201}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher={#MyAppPublisher}
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputDir=..\dist
OutputBaseFilename=WahaDesk-Setup-{#MyAppVersion}-x64
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; Uncomment SignTool in CI when Authenticode certificate is configured:
; SignTool=signtool sign /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 $f

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "..\dist\staging\wahadesk.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\staging\wahadesk-engine.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\staging\SHA256SUMS.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\docs\ASSISTANT_PRIVACY.md"; DestDir: "{app}\docs"; Flags: ignoreversion
Source: "..\docs\SECURITY_STORAGE.md"; DestDir: "{app}\docs"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent
