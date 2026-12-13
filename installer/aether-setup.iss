; Aether Browser v2 — Professional Inno Setup 6 Installer Script
; Produces a standard Windows Setup wizard supporting per-user (no UAC) and machine-wide install,
; Start Menu Search shortcut, Desktop shortcut, Installed Apps uninstall entry, and Default Browser registration.

#ifndef AppVersion
  #define AppVersion "2.6.6"
#endif
#ifndef OutputDirPath
  #define OutputDirPath "..\release"
#endif
#ifndef OutputBaseFilename
  #define OutputBaseFilename "aether-browser-v" + AppVersion + "-windows-x64-setup"
#endif

#define MyAppName "Aether Browser"
#define MyAppPublisher "Aether Browser Team"
#define MyAppURL "https://github.com/MuharremDidici/aether-browser"
#define MyAppExeName "aether-browser.exe"
#define MyAppAssocName "AetherHTML"
#define MyAppAssocDesc "Aether HTML Document"

[Setup]
AppId={{8E9F4A17-B3A5-4F3C-9F3E-6B1D0A5E2110}
AppName={#MyAppName}
AppVersion={#AppVersion}
AppVerName={#MyAppName} {#AppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}/issues
AppUpdatesURL={#MyAppURL}/releases
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
UsePreviousAppDir=yes
UsePreviousTasks=yes
UsePreviousPrivileges=yes
UsePreviousLanguage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
SetupIconFile=..\assets\aether-icon.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
UninstallDisplayName={#MyAppName}
OutputDir={#OutputDirPath}
OutputBaseFilename={#OutputBaseFilename}
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
ChangesAssociations=yes
CloseApplications=yes
CloseApplicationsFilter=aether-browser.exe
RestartApplications=no
VersionInfoVersion={#AppVersion}.0
VersionInfoCompany={#MyAppPublisher}
VersionInfoProductName={#MyAppName}
VersionInfoProductVersion={#AppVersion}
VersionInfoDescription={#MyAppName} Installer
VersionInfoCopyright=Copyright (C) {#MyAppPublisher}

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "turkish"; MessagesFile: "compiler:Languages\Turkish.isl"
Name: "german"; MessagesFile: "compiler:Languages\German.isl"
Name: "french"; MessagesFile: "compiler:Languages\French.isl"
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "..\target\release\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\release\WebView2Loader.dll"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist
Source: "..\assets\aether-icon.ico"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\{#MyAppExeName}"; Comment: "Fast, private, ultra-low CPU/GPU native web browser"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; IconFilename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Registry]
; Win+R / Shell App Paths
Root: HKA; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\{#MyAppExeName}"; ValueType: string; ValueName: ""; ValueData: "{app}\{#MyAppExeName}"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\{#MyAppExeName}"; ValueType: string; ValueName: "Path"; ValueData: "{app}"

; Windows Default Web Browser Registration (StartMenuInternet + RegisteredApplications + ProgID)
Root: HKA; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "{#MyAppName}"; ValueData: "Software\Clients\StartMenuInternet\AetherBrowser\Capabilities"; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\AetherBrowser"; ValueType: string; ValueName: ""; ValueData: "{#MyAppName}"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\AetherBrowser\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\{#MyAppExeName},0"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\AetherBrowser\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#MyAppExeName}"""
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\AetherBrowser\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "{#MyAppName}"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\AetherBrowser\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Ultra-low CPU/GPU, privacy-first native Rust desktop web browser"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\AetherBrowser\Capabilities"; ValueType: string; ValueName: "ApplicationIcon"; ValueData: "{app}\{#MyAppExeName},0"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\AetherBrowser\Capabilities\URLAssociations"; ValueType: string; ValueName: "http"; ValueData: "{#MyAppAssocName}"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\AetherBrowser\Capabilities\URLAssociations"; ValueType: string; ValueName: "https"; ValueData: "{#MyAppAssocName}"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\AetherBrowser\Capabilities\FileAssociations"; ValueType: string; ValueName: ".htm"; ValueData: "{#MyAppAssocName}"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\AetherBrowser\Capabilities\FileAssociations"; ValueType: string; ValueName: ".html"; ValueData: "{#MyAppAssocName}"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\AetherBrowser\Capabilities\FileAssociations"; ValueType: string; ValueName: ".shtml"; ValueData: "{#MyAppAssocName}"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\AetherBrowser\Capabilities\FileAssociations"; ValueType: string; ValueName: ".xhtml"; ValueData: "{#MyAppAssocName}"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\AetherBrowser\Capabilities\FileAssociations"; ValueType: string; ValueName: ".webp"; ValueData: "{#MyAppAssocName}"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\AetherBrowser\Capabilities\FileAssociations"; ValueType: string; ValueName: ".pdf"; ValueData: "{#MyAppAssocName}"

; ProgID for http/https and HTML documents
Root: HKA; Subkey: "Software\Classes\{#MyAppAssocName}"; ValueType: string; ValueName: ""; ValueData: "{#MyAppAssocDesc}"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\{#MyAppAssocName}\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\{#MyAppExeName},0"
Root: HKA; Subkey: "Software\Classes\{#MyAppAssocName}\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#MyAppExeName}"" ""%1"""

[UninstallDelete]
Type: files; Name: "{app}\aether-browser.exe.old"
Type: files; Name: "{app}\aether-browser.exe.tmp"

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent runasoriginaluser

[Code]
function IsWebView2RuntimeInstalled(): Boolean;
var
  Version: String;
begin
  Result :=
    (RegQueryStringValue(HKLM64, 'SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'pv', Version) and (Version <> '') and (Version <> '0.0.0.0')) or
    (RegQueryStringValue(HKLM32, 'SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'pv', Version) and (Version <> '') and (Version <> '0.0.0.0')) or
    (RegQueryStringValue(HKCU, 'Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'pv', Version) and (Version <> '') and (Version <> '0.0.0.0'));
end;

function InitializeSetup(): Boolean;
var
  ErrorCode: Integer;
begin
  Result := True;
  if not IsWebView2RuntimeInstalled() then
  begin
    if MsgBox(
      'Microsoft Edge WebView2 Runtime is required to run Aether Browser, but it was not detected on this system.' + #13#10#13#10 +
      'Would you like to open the Microsoft Edge WebView2 Runtime download page now? (Select No to continue setup anyway.)',
      mbConfirmation, MB_YESNO
    ) = IDYES then
    begin
      ShellExec('open', 'https://developer.microsoft.com/en-us/microsoft-edge/webview2/#download-section', '', '', SW_SHOWNORMAL, ewNoWait, ErrorCode);
      Result := False;
    end;
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  ResultCode: Integer;
begin
  Result := '';
  // CloseApplications=yes handles graceful shutdown; only send a non-destructive WM_CLOSE signal without /F.
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/IM {#MyAppExeName}', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
end;
