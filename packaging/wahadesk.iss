; WahaDesk Windows installer (Inno Setup 6.3+; x64compatible identifiers).
;
; Preferred build entry point (resolves ISCC, reads the version from
; Cargo.toml, verifies the staged binaries, writes a .sha256 sidecar):
;   powershell -ExecutionPolicy Bypass -File scripts\build-installer.ps1
;
; Direct ISCC use is also supported; every path/version below can be
; overridden without editing this file, e.g.:
;   ISCC.exe /DStagingDir="D:\path\to\dist\staging" /DMyAppVersion=0.2.0 packaging\wahadesk.iss
;
; Bundle: wahadesk.exe + wahadesk-engine.exe (Go/whatsmeow sidecar;
; crates/app/src/embedded_engine.rs looks for it beside the app exe
; first, so both must land in {app}), SHA256SUMS.txt, two docs, and
; third-party license/attribution files. Fonts and the emoji atlas are
; embedded via include_bytes!, so no runtime assets ship. User data,
; shots/, and target/ are never bundled.

#ifndef MyAppVersion
#define MyAppVersion "0.2.0"
#endif
#ifndef MyAppVersionInfo
#define MyAppVersionInfo "0.2.0.0"
#endif
#ifndef StagingDir
#define StagingDir "..\dist\staging"
#endif
#ifndef InstallerOutputDir
#define InstallerOutputDir "..\dist\installer"
#endif
#ifndef RepoRoot
#define RepoRoot ".."
#endif

#define MyAppName "WahaDesk"
#define MyAppPublisher "WahaDesk Contributors"
#define MyAppExeName "wahadesk.exe"

[Setup]
; Keep this AppId stable across releases so upgrades/uninstall
; recognize the same product.
AppId={{8D62C6E7-7E6B-4C4D-B4D5-9F3A7B1B0201}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} {#MyAppVersion}
AppPublisher={#MyAppPublisher}
; Per-user install: no administrator rights, no UAC prompt.
PrivilegesRequired=lowest
DefaultDirName={localappdata}\Programs\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
UninstallDisplayName={#MyAppName} {#MyAppVersion}
UninstallDisplayIcon={app}\{#MyAppExeName}
VersionInfoVersion={#MyAppVersionInfo}
VersionInfoProductName={#MyAppName}
VersionInfoDescription={#MyAppName} Setup
OutputDir={#InstallerOutputDir}
OutputBaseFilename=WahaDesk-Setup-{#MyAppVersion}-x64
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
CloseApplications=yes
RestartApplications=no
; Uncomment SignTool in CI when an Authenticode certificate exists:
; SignTool=signtool sign /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 $f

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#StagingDir}\wahadesk.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StagingDir}\wahadesk-engine.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StagingDir}\SHA256SUMS.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RepoRoot}\docs\ASSISTANT_PRIVACY.md"; DestDir: "{app}\docs"; Flags: ignoreversion
Source: "{#RepoRoot}\docs\SECURITY_STORAGE.md"; DestDir: "{app}\docs"; Flags: ignoreversion
Source: "{#RepoRoot}\crates\app\assets\emoji\ATTRIBUTION.md"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "{#RepoRoot}\crates\app\assets\emoji\LICENSE-GRAPHICS"; DestDir: "{app}\licenses"; Flags: ignoreversion
Source: "{#RepoRoot}\crates\app\assets\fonts\OFL.txt"; DestDir: "{app}\licenses"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent
