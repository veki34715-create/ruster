; Inno Setup script for the Ruster Windows installer.
; Built by scripts/package-windows.ps1 with /DAppVersion=<version> /DStageDir=<staged files> /O<dist>.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef StageDir
  #define StageDir "..\dist\windows-stage"
#endif

[Setup]
AppId={{6E1C2F6E-8B51-4F0B-9C0B-6C0F1C9B6D1E}
AppName=Ruster
AppVersion={#AppVersion}
AppPublisher=Ruster contributors
AppPublisherURL=https://github.com/veki34715-create/ruster
AppSupportURL=https://github.com/veki34715-create/ruster/issues
AppUpdatesURL=https://github.com/veki34715-create/ruster/releases
DefaultDirName={autopf}\Ruster
DefaultGroupName=Ruster
DisableProgramGroupPage=yes
OutputBaseFilename=ruster-{#AppVersion}-windows-x86_64-setup
Compression=lzma2
SolidCompression=yes
ArchitecturesInstallIn64BitMode=x64
ArchitecturesAllowed=x64
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
UninstallDisplayIcon={app}\ruster.exe
WizardStyle=modern

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Additional icons:"; Flags: unchecked

[Files]
Source: "{#StageDir}\ruster.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\INTER-LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist

[Icons]
Name: "{autoprograms}\Ruster"; Filename: "{app}\ruster.exe"
Name: "{autodesktop}\Ruster"; Filename: "{app}\ruster.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\ruster.exe"; Description: "Launch Ruster"; Flags: nowait postinstall skipifsilent
