; Inno Setup 6 script for the Prime Agent Desktop installer. Built by packaging/package.ps1,
; which passes AppVersion, SourceDir (the staged tree: the app, the bundled Prime Agent engine
; in prime-agent\, uv in uv\, NOTICE.txt), OutputDir and IconFile.
;
; Installs per user by default (no admin prompt; %LOCALAPPDATA%\Programs\Prime Agent Desktop),
; with an option to install for all users. Start-menu shortcut, optional desktop shortcut,
; uninstaller in Settings > Apps.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif

[Setup]
AppId={{F1F6A3D8-0E36-4472-ADDC-0E04E3CD9D42}
AppName=Prime Agent Desktop
AppVersion={#AppVersion}
AppVerName=Prime Agent Desktop {#AppVersion}
AppPublisher=Khubaib Nazeer
AppPublisherURL=https://github.com/Khubaib7-del/Prime-Agent-Desktop
AppSupportURL=https://github.com/Khubaib7-del/Prime-Agent-Desktop/issues
AppUpdatesURL=https://github.com/Khubaib7-del/Prime-Agent-Desktop/releases/latest
VersionInfoVersion={#AppVersion}
DefaultDirName={autopf}\Prime Agent Desktop
DefaultGroupName=Prime Agent Desktop
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir={#OutputDir}
OutputBaseFilename=PrimeAgentDesktop-Setup-x64
SetupIconFile={#IconFile}
UninstallDisplayIcon={app}\prime-agent-desktop.exe
UninstallDisplayName=Prime Agent Desktop
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
RestartApplications=no
; Inno Setup 6.7+ enables Windows RedirectionGuard by default, which is inherited by
; child processes under PrivilegesRequired=lowest (even on 6.7.4+) and breaks uv's
; user-owned Python NTFS junctions with WinError 448 / uv trampoline os error 2.
#if VER >= EncodeVer(6, 7)
RedirectionGuard=no
#endif

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[InstallDelete]
; A new version replaces the bundled engine wholesale (no stale runtime files).
Type: filesandordirs; Name: "{app}\prime-agent"
Type: filesandordirs; Name: "{app}\uv"

[Files]
Source: "{#SourceDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\Prime Agent Desktop"; Filename: "{app}\prime-agent-desktop.exe"; WorkingDir: "{%USERPROFILE}"
Name: "{autodesktop}\Prime Agent Desktop"; Filename: "{app}\prime-agent-desktop.exe"; WorkingDir: "{%USERPROFILE}"; Tasks: desktopicon

[Run]
Filename: "{app}\prime-agent-desktop.exe"; WorkingDir: "{%USERPROFILE}"; Description: "{cm:LaunchProgram,Prime Agent Desktop}"; Flags: nowait postinstall skipifsilent runasoriginaluser
; The in-app updater (src/update.rs) runs this installer with /SILENT ... /RELAUNCH=1 and quits:
; start the new version when the silent install is done.
Filename: "{app}\prime-agent-desktop.exe"; WorkingDir: "{%USERPROFILE}"; Flags: nowait runasoriginaluser; Check: RelaunchRequested

[Code]
// /RELAUNCH=1 (passed by the in-app updater) asks for the app to start after a silent install.
function RelaunchRequested(): Boolean;
begin
  Result := WizardSilent() and (ExpandConstant('{param:relaunch|0}') = '1');
end;

// The bundled engine's ACP mode can leave a Prime Agent daemon running from {app}\prime-agent;
// stop only processes started from this install so its files can be replaced or removed.
procedure StopBundledEngine();
var
  ResultCode: Integer;
begin
  Exec(ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe'),
    '-NoProfile -ExecutionPolicy Bypass -Command "Get-Process prime-agent,prime-agent-desktop,uv -ErrorAction SilentlyContinue | ' +
    'Where-Object { $_.Path -like ''' + ExpandConstant('{app}') + '\*'' } | Stop-Process -Force"',
    '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  if DirExists(ExpandConstant('{app}')) then
    StopBundledEngine();
  Result := '';
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
    StopBundledEngine();
end;
