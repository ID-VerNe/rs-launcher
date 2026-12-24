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
PrivilegesRequired=admin
CloseApplications=yes
DirExistsWarning=no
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
Source: "..\dist\rs-launcher-portable\everything\No_Alpha_Instance"; DestDir: "{app}\everything"; Flags: ignoreversion
Source: "..\dist\rs-launcher-portable\everything\Everything.lng"; DestDir: "{app}\everything"; Flags: ignoreversion skipifsourcedoesntexist
Source: "..\dist\rs-launcher-portable\everything\WindowsCodecs.dll"; DestDir: "{app}\everything"; Flags: ignoreversion skipifsourcedoesntexist
Source: "..\dist\rs-launcher-portable\everything\Everything.ini"; DestDir: "{app}\everything"; Flags: onlyifdoesntexist
Source: "..\dist\rs-launcher-portable\everything\Plugins.ini"; DestDir: "{app}\everything"; Flags: onlyifdoesntexist skipifsourcedoesntexist
Source: "..\dist\rs-launcher-portable\everything\Plugins\IbEverythingExt.dll"; DestDir: "{app}\everything\Plugins"; Flags: ignoreversion skipifsourcedoesntexist
Source: "..\dist\rs-launcher-portable\everything\Plugins\IbEverythingExt\config.yaml"; DestDir: "{app}\everything\Plugins\IbEverythingExt"; Flags: onlyifdoesntexist skipifsourcedoesntexist

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExeName}"

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "rs-launcher"; ValueData: """{app}\{#AppExeName}"""; Flags: uninsdeletevalue

[Run]
Filename: "{app}\{#AppExeName}"; Description: "启动 {#AppName}"; Flags: nowait postinstall skipifsilent shellexec
Filename: "{app}\{#AppExeName}"; Flags: nowait shellexec; Check: ShouldAutoRelaunch

[Code]
function ShouldAutoRelaunch: Boolean;
var
  I: Integer;
begin
  Result := False;
  for I := 1 to ParamCount do
  begin
    if CompareText(ParamStr(I), '/AUTORELAUNCH') = 0 then
    begin
      Result := True;
      Exit;
    end;
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  ResultCode: Integer;
begin
  Result := '';
  // Note: /IM matches any process named {#AppExeName}. Keep this invariant per AGENTS.md #11
  // so elevated in-place updates can release the running launcher binary before overwrite;
  // ResultCode 128 simply means no running instance was found.
  if not Exec(
    ExpandConstant('{sys}\taskkill.exe'),
    '/F /IM {#AppExeName}',
    '',
    SW_HIDE,
    ewWaitUntilTerminated,
    ResultCode
  ) then
    Log('PrepareToInstall: failed to invoke taskkill.exe');
  // Wait briefly for the OS to release the single-instance mutex and executable lock.
  Sleep(300);
end;
