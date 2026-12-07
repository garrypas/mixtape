; Inno Setup script for the Windows installer.
;   iscc /DAppVersion=1.2.3 /DSourceExe=path\to\dj-ui.exe /DOutputDir=dist packaging\windows\dj-mix.iss

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef SourceExe
  #define SourceExe "..\..\target\release\dj-ui.exe"
#endif
#ifndef OutputDir
  #define OutputDir "..\..\dist"
#endif

[Setup]
; Keep this AppId the same across releases, so new versions upgrade the old one.
AppId={{51E5B713-C8AE-4F6C-B2FA-F2D12EFAF080}
AppName=DJ Mix
AppVersion={#AppVersion}
AppVerName=DJ Mix {#AppVersion}
VersionInfoVersion={#AppVersion}
DefaultDirName={autopf}\DJ Mix
DefaultGroupName=DJ Mix
DisableProgramGroupPage=yes
UninstallDisplayIcon={app}\DJ Mix.exe
OutputDir={#OutputDir}
OutputBaseFilename=DJ-Mix-{#AppVersion}-windows-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; Installs for the current user without admin rights; the user can choose all users instead.
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#SourceExe}"; DestDir: "{app}"; DestName: "DJ Mix.exe"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\DJ Mix"; Filename: "{app}\DJ Mix.exe"
Name: "{autodesktop}\DJ Mix"; Filename: "{app}\DJ Mix.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\DJ Mix.exe"; Description: "{cm:LaunchProgram,DJ Mix}"; Flags: nowait postinstall skipifsilent
