; Inno Setup script for the Windows installer.
;   iscc /DAppVersion=1.2.3 /DSourceExe=path\to\Mixtape.exe /DOutputDir=dist packaging\windows\mixtape.iss

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef SourceExe
  #define SourceExe "..\..\target\release\Mixtape.exe"
#endif
#ifndef OutputDir
  #define OutputDir "..\..\dist"
#endif

[Setup]
; Keep this AppId the same across releases, so new versions upgrade the old one.
AppId={{51E5B713-C8AE-4F6C-B2FA-F2D12EFAF080}
AppName=Mixtape
AppVersion={#AppVersion}
AppVerName=Mixtape {#AppVersion}
VersionInfoVersion={#AppVersion}
DefaultDirName={autopf}\Mixtape
DefaultGroupName=Mixtape
DisableProgramGroupPage=yes
SetupIconFile=..\icon\icon.ico
UninstallDisplayIcon={app}\Mixtape.exe
OutputDir={#OutputDir}
OutputBaseFilename=Mixtape-{#AppVersion}-windows-setup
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
Source: "{#SourceExe}"; DestDir: "{app}"; DestName: "Mixtape.exe"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Mixtape"; Filename: "{app}\Mixtape.exe"
Name: "{autodesktop}\Mixtape"; Filename: "{app}\Mixtape.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\Mixtape.exe"; Description: "{cm:LaunchProgram,Mixtape}"; Flags: nowait postinstall skipifsilent
