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
RestartApplications=no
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
; Pre-Task-Scheduler releases wrote a requireAdministrator entry to HKCU\...\Run, which
; Windows silently refuses to start at logon (ERROR_ELEVATION_REQUIRED / 740). Remove the
; legacy value; autostart itself is registered as a logon Task Scheduler task below.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "rs-launcher"; Flags: deletevalue

[Run]
; Register the elevated logon Task Scheduler task (silent, works for /VERYSILENT upgrades).
Filename: "{app}\{#AppExeName}"; Parameters: "--register-autostart"; Flags: runhidden waituntilterminated
Filename: "{app}\{#AppExeName}"; Description: "启动 {#AppName}"; Flags: nowait postinstall skipifsilent shellexec
Filename: "{app}\{#AppExeName}"; Flags: nowait shellexec; Check: ShouldAutoRelaunch

[UninstallRun]
Filename: "{sys}\schtasks.exe"; Parameters: "/Delete /TN ""{#AppName}"" /F"; Flags: runhidden waituntilterminated; RunOnceId: "RemoveRsLauncherAutostart"

[Code]
function SetEnvironmentVariable(lpName, lpValue: string): BOOL;
  external 'SetEnvironmentVariableW@kernel32.dll stdcall';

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
  BundledEv: String;
  PowerShellExe: String;
  KillEvScript: String;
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
    Log('PrepareToInstall: failed to invoke taskkill.exe for launcher.exe');

  // Also stop the bundled Everything.exe (and release IbEverythingExt.dll / WindowsCodecs.dll
  // locks) before Inno Setup's Restart Manager runs. Scoped strictly to {app}\everything so an
  // unrelated standalone Everything installation is left untouched.
  BundledEv := ExpandConstant('{app}\everything\Everything.exe');
  if FileExists(BundledEv) then
    Exec(BundledEv, '-exit', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);

  // Inno Setup is 32-bit, so {sys} redirects to SysWOW64 whose 32-bit PowerShell returns an
  // empty `.Path` for 64-bit Everything.exe. Invoke 64-bit PowerShell via `sysnative` on Win64.
  // Poll up to 5 seconds so Everything can flush Everything.db cleanly before any forced kill.
  if IsWin64 then
    PowerShellExe := ExpandConstant('{win}\sysnative\WindowsPowerShell\v1.0\powershell.exe')
  else
    PowerShellExe := ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe');
  // Pass BundledEv via environment variable instead of string interpolation to prevent
  // PowerShell command injection when {app} contains single quotes or special characters.
  KillEvScript := '-NoProfile -NonInteractive -Command "$p = $env:RS_LAUNCHER_BUNDLED_EV; if (-not $p) { exit 0 }; for ($i = 0; $i -lt 25; $i++) { $procs = @(Get-Process Everything -ErrorAction SilentlyContinue | Where-Object { $_.Path -ieq $p }); if ($procs.Count -eq 0) { break }; Start-Sleep -Milliseconds 200 }; Get-Process Everything -ErrorAction SilentlyContinue | Where-Object { $_.Path -ieq $p } | Stop-Process -Force -ErrorAction SilentlyContinue"';
  if SetEnvironmentVariable('RS_LAUNCHER_BUNDLED_EV', BundledEv) then
  begin
    Exec(
      PowerShellExe,
      KillEvScript,
      '',
      SW_HIDE,
      ewWaitUntilTerminated,
      ResultCode
    );
    SetEnvironmentVariable('RS_LAUNCHER_BUNDLED_EV', '');
  end
  else
    Log('PrepareToInstall: failed to set RS_LAUNCHER_BUNDLED_EV');
  // Wait briefly for the OS to release the single-instance mutex and executable/DLL locks.
  Sleep(300);
end;
