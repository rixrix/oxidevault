; @see docs/specs/500-desktop-distribution/spec.md [FR-1]
; @see docs/specs/500-desktop-distribution/design.md [DES-PACKAGE]
[Setup]
AppId=dev.oxidevault.app
AppName=OxideVault
AppVersion={#AppVersion}
AppPublisherURL=https://github.com/rixrix/oxidevault
DefaultDirName={localappdata}\Programs\OxideVault
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DisableProgramGroupPage=yes
UninstallDisplayIcon={app}\oxidevault.exe
VersionInfoDescription=OxideVault Setup
VersionInfoVersion={#AppNumericVersion}
VersionInfoTextVersion={#AppVersion}
VersionInfoProductName=OxideVault
VersionInfoProductTextVersion={#AppVersion}
SetupIconFile=crates\oxidevault-app\packaging\windows\oxidevault.ico
SourceDir=..\..\..\..
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Files]
Source: "target\release\oxidevault.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "LICENSE"; DestDir: "{app}"
Source: "THIRD_PARTY_NOTICES.txt"; DestDir: "{app}"

[Icons]
Name: "{userprograms}\OxideVault"; Filename: "{app}\oxidevault.exe"; WorkingDir: "{app}"; AppUserModelID: "dev.oxidevault.app"

[Run]
Filename: "{app}\oxidevault.exe"; Description: "Launch OxideVault"; Flags: postinstall nowait skipifsilent
