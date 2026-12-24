; Inno Setup 6 script for rs-launcher with bundled voidtools Everything (MIT-like license)
#define AppName "rs-launcher"
#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif
#define AppExeName "launcher.exe"

[Setup]
AppId={{8E9A3F42-5E1B-4C7A-9E6E-1C4A7B2F0101}
AppName={#AppName}
AppVersion={#AppVersion}
DefaultDirName={localappdata}\Programs\{#AppName}
DefaultGroupName={#AppName}
PrivilegesRequired=lowest
CloseApplications=yes
OutputDir=..\dist
OutputBaseFilename=rs-launcher-setup-{#AppVersion}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
DisableProgramGroupPage=yes

[Files]
Source: "..\dist\rs-launcher-portable\launcher.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\rs-launcher-portable\everything\Everything.exe"; DestDir: "{app}\everything"; Flags: ignoreversion
Source: "..\dist\rs-launcher-portable\everything\License.txt"; DestDir: "{app}\everything"; Flags: ignoreversion
Source: "..\dist\rs-launcher-portable\everything\Everything.ini"; DestDir: "{app}\everything"; Flags: onlyifdoesntexist

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExeName}"

[Tasks]
Name: "autostart"; Description: "开机自动启动 rs-launcher"; Flags: checkedonce

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "rs-launcher"; ValueData: """{app}\{#AppExeName}"""; Flags: uninsdeletevalue; Tasks: autostart

[Run]
Filename: "{app}\{#AppExeName}"; Description: "启动 {#AppName}"; Flags: nowait postinstall skipifsilent shellexec

[Code]
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  ResultCode: Integer;
begin
  Result := '';
  Exec(
    ExpandConstant('{sys}\taskkill.exe'),
    '/F /IM {#AppExeName}',
    '',
    SW_HIDE,
    ewWaitUntilTerminated,
    ResultCode
  );
  // Wait briefly for the OS to release the single-instance mutex and executable lock.
  Sleep(300);
end;
