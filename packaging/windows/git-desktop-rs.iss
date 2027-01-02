; Inno Setup script for the Windows installer (Inno Setup 6).
;
; Per-user install into %LOCALAPPDATA%\Programs, no admin rights needed. The
; user can switch to an all-users install on the first page. App data stays in
; %APPDATA%\git-desktop-rs and is left alone on uninstall.
;
; Build (from the repository root, after `cargo build -p gd-app --release`):
;
;   iscc /DAppVersion=0.3.3 /DExePath=target\release\git-desktop-rs.exe ^
;        /DIconPath=<path to app.ico> /DOutDir=dist packaging\windows\git-desktop-rs.iss
;
; IconPath is the .ico that crates/gd-app/build.rs writes into its OUT_DIR
; (target\release\build\gd-app\<hash>\out\app.ico, or gd-app-<hash>\out with older cargo).

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef ExePath
  #define ExePath "..\..\target\release\git-desktop-rs.exe"
#endif
#ifndef OutDir
  #define OutDir "..\..\dist"
#endif

#define AppName "Git Desktop RS"
#define AppExe "git-desktop-rs.exe"

[Setup]
; Never change AppId: it is how upgrades and the uninstaller find the install.
AppId={{CCD5D5DD-B1B2-474F-B311-B767D3C2442D}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher=Git Desktop RS contributors
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir={#OutDir}
OutputBaseFilename=git-desktop-rs-{#AppVersion}-setup
#ifdef IconPath
SetupIconFile={#IconPath}
#endif
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName={#AppName}
LicenseFile=..\..\LICENSE
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
; Close a running copy (it locks the exe) and restart it afterwards.
CloseApplications=yes
RestartApplications=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#ExePath}"; DestDir: "{app}"; DestName: "{#AppExe}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\README.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"; AppUserModelID: "git-desktop-rs"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; AppUserModelID: "git-desktop-rs"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent
