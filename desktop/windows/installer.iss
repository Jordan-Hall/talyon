; Parameterized Inno Setup 6 script for Native Windows Desktop (x64 / ARM64)
; Override via ISCC /D flags:
;   /DAppName="..." /DAppPublisher="..." /DAppPublisherURL="..." /DAppVersion="1.0.2"
;   /DAppExeName="KedgeDesktop.exe" /DAppIdGuid="{...}" /DSourceDir="..." /DOutputBaseFilename="..."
;   /DSetupIcon="..." (optional)
;   /DOldName="..." /DOldExeName="Old.exe" (optional: what the app was called before)
#ifndef AppName
  #define AppName "Kedge Desktop"
#endif
#ifndef AppPublisher
  #define AppPublisher "Kedge"
#endif
#ifndef AppPublisherURL
  #define AppPublisherURL "https://example.invalid"
#endif
#ifndef AppVersion
  #define AppVersion "1.0.0"
#endif
#ifndef AppExeName
  #define AppExeName "KedgeDesktop.exe"
#endif
#ifndef AppIdGuid
  #define AppIdGuid "{{7A51E2C4-8B3F-4D1A-9E6C-1B4D2F8A3C91}"
#endif
#ifndef SourceDir
  #define SourceDir "bin\Release\net9.0-windows10.0.22621.0\win-x64\publish"
#endif
#ifndef OutputBaseFilename
  #define OutputBaseFilename "KedgeDesktop-Setup-x64"
#endif

[Setup]
AppId={#AppIdGuid}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#AppPublisher}
AppPublisherURL={#AppPublisherURL}
AppSupportURL={#AppPublisherURL}
AppUpdatesURL={#AppPublisherURL}
VersionInfoCompany={#AppPublisher}
VersionInfoProductName={#AppName}
VersionInfoProductVersion={#AppVersion}
VersionInfoVersion={#AppVersion}.0
VersionInfoDescription={#AppName} Setup
VersionInfoCopyright=Copyright (c) {#AppPublisher}
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
UninstallDisplayName={#AppName}
UninstallDisplayIcon={app}\{#AppExeName}
OutputDir=dist
OutputBaseFilename={#OutputBaseFilename}
Compression=lzma2/ultra64
SolidCompression=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
CloseApplications=yes
RestartApplications=yes
WizardStyle=modern
#ifdef SetupIcon
SetupIconFile={#SetupIcon}
#endif
#ifdef UseSignTool
SignTool=signtool
SignedUninstaller=yes
#endif

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

; The folder belongs to this version alone: nothing from an older build is left to load.
[InstallDelete]
Type: files; Name: "{app}\*.dll"
; An app that was renamed: its old program and shortcuts would open next to the new one.
#ifdef OldName
Type: files; Name: "{app}\{#OldExeName}"
Type: files; Name: "{app}\{#StringChange(OldExeName, '.exe', '.pri')}"
Type: files; Name: "{autoprograms}\{#OldName}.lnk"
Type: files; Name: "{autodesktop}\{#OldName}.lnk"
#endif

[Files]
Source: "{#SourceDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExeName}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(AppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent
; An update from inside the app installs silently: open the app again afterwards.
Filename: "{app}\{#AppExeName}"; Flags: nowait; Check: WizardSilent
