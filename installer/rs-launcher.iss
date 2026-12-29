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
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
ArchitecturesInstallIn64BitMode=x64compatible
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

function LegacyInstallDir: String;
begin
  Result := RemoveBackslashUnlessRoot(ExpandConstant('{localappdata}\Programs\{#AppName}'));
end;

procedure InitializeWizard;
begin
  // Automatically migrate existing installs from user-writable {localappdata}\Programs\rs-launcher
  // into Administrator-protected {autopf}\rs-launcher (including /VERYSILENT auto-updates).
  if CompareText(RemoveBackslashUnlessRoot(WizardForm.DirEdit.Text), LegacyInstallDir) = 0 then
    WizardForm.DirEdit.Text := ExpandConstant('{autopf}\{#AppName}');
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  ResultCode: Integer;
  BundledEv: String;
  LegacyEv: String;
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

  // Stop any running bundled Everything.exe (in either the target install dir or the legacy
  // {localappdata}\Programs\rs-launcher dir during migration) without executing an unverified
  // binary as Administrator. Scoped strictly to those exact paths so an unrelated standalone
  // Everything installation is left untouched.
  BundledEv := ExpandConstant('{app}\everything\Everything.exe');
  LegacyEv := LegacyInstallDir + '\everything\Everything.exe';

  // Inno Setup is 32-bit, so {sys} redirects to SysWOW64 whose 32-bit PowerShell returns an
  // empty `.Path` for 64-bit Everything.exe. Invoke 64-bit PowerShell via `sysnative` on Win64.
  PowerShellExe := ExpandConstant('{win}\sysnative\WindowsPowerShell\v1.0\powershell.exe');
  if (not IsWin64) or (not FileExists(PowerShellExe)) then
    PowerShellExe := ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe');

  // Pass target paths via environment variables instead of string interpolation to prevent
  // PowerShell command injection when {app} contains single quotes or special characters.
  // Send WM_CLOSE via CloseMainWindow() first, poll up to 5s if any window accepted it so
  // Everything can flush Everything.db cleanly, then terminate remaining matched processes.
  KillEvScript := '-NoProfile -NonInteractive -Command "$targets = @($env:RS_LAUNCHER_BUNDLED_EV, $env:RS_LAUNCHER_LEGACY_EV) | Where-Object { $_ }; if ($targets.Count -eq 0) { exit 0 }; $match = { param($p) $p.Path -and ($targets | Where-Object { $p.Path -ieq $_ }).Count -gt 0 }; $procs = @(Get-Process Everything -ErrorAction SilentlyContinue | Where-Object { & $match $_ }); if ($procs.Count -eq 0) { exit 0 }; $closedAny = $false; foreach ($p in $procs) { try { if ($p.CloseMainWindow()) { $closedAny = $true } } catch {} }; if ($closedAny) { for ($i = 0; $i -lt 25; $i++) { $procs = @(Get-Process Everything -ErrorAction SilentlyContinue | Where-Object { & $match $_ }); if ($procs.Count -eq 0) { break }; Start-Sleep -Milliseconds 200 } }; Get-Process Everything -ErrorAction SilentlyContinue | Where-Object { & $match $_ } | Stop-Process -Force -ErrorAction SilentlyContinue"';
  if SetEnvironmentVariable('RS_LAUNCHER_BUNDLED_EV', BundledEv) and
     SetEnvironmentVariable('RS_LAUNCHER_LEGACY_EV', LegacyEv) then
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
    SetEnvironmentVariable('RS_LAUNCHER_LEGACY_EV', '');
  end
  else
    Log('PrepareToInstall: failed to set RS_LAUNCHER_BUNDLED_EV / RS_LAUNCHER_LEGACY_EV');
  // Wait briefly for the OS to release the single-instance mutex and executable/DLL locks.
  Sleep(300);
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  LegacyDir: String;
  CurrentDir: String;
begin
  if CurStep = ssPostInstall then
  begin
    // Clean up old binaries from the legacy user-writable install folder without executing any
    // file inside it. User data in %LOCALAPPDATA%\rs-launcher is separate and left untouched.
    LegacyDir := LegacyInstallDir;
    CurrentDir := RemoveBackslashUnlessRoot(ExpandConstant('{app}'));
    if DirExists(LegacyDir) and (CompareText(LegacyDir, CurrentDir) <> 0) then
    begin
      DeleteFile(LegacyDir + '\launcher.exe');
      DelTree(LegacyDir + '\everything', True, True, True);
      DeleteFile(LegacyDir + '\unins000.exe');
      DeleteFile(LegacyDir + '\unins000.dat');
      RemoveDir(LegacyDir);
    end;
  end;
end;
