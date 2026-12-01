; The Windows installer (Inno Setup 6). scripts/package-windows.ps1 builds it:
;   ISCC.exe /DVersion=<version> /DSourceDir=<folder with Track.exe> /O<out> packaging\windows\track.iss
; Installs for the current user without administrator rights into %LOCALAPPDATA%\Programs\Track
; (as Zed does), puts track-cli.exe beside Track.exe and adds that folder to the user's PATH.
; The data (%APPDATA%\Track) is never touched, so uninstalling keeps it.

#ifndef Version
  #error Pass /DVersion=<version>
#endif
#ifndef SourceDir
  #error Pass /DSourceDir=<folder with Track.exe, track-cli.exe, THIRD_PARTY_LICENSES.html>
#endif

[Setup]
; Never change AppId: Windows recognises updates and the uninstaller by it.
AppId={{29E75C0F-100B-44C0-9767-A7FC22727215}
AppName=Track
AppVersion={#Version}
AppVerName=Track {#Version}
AppPublisher=nemooon
AppPublisherURL=https://github.com/nemooon/track
AppSupportURL=https://github.com/nemooon/track/issues
AppUpdatesURL=https://github.com/nemooon/track/releases
PrivilegesRequired=lowest
DefaultDirName={autopf}\Track
DisableProgramGroupPage=yes
DisableDirPage=auto
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputBaseFilename=Track-{#Version}-setup
SetupIconFile=icon.ico
UninstallDisplayIcon={app}\Track.exe
UninstallDisplayName=Track
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
ChangesEnvironment=yes
; A running Track is closed by the [Code] below (for the uninstaller too, which
; CloseApplications doesn't cover), so Setup's own prompt is off.
CloseApplications=no
RestartApplications=no

[Languages]
Name: "japanese"; MessagesFile: "compiler:Languages\Japanese.isl"

[Tasks]
Name: "desktopicon"; Description: "デスクトップにアイコンを作る"; Flags: unchecked
Name: "addtopath"; Description: "track-cli を PATH に追加する（ターミナルや AI ツールから track-cli で呼べる）"

[Files]
Source: "{#SourceDir}\Track.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\track-cli.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\THIRD_PARTY_LICENSES.html"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Track"; Filename: "{app}\Track.exe"
Name: "{autodesktop}\Track"; Filename: "{app}\Track.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Environment"; ValueType: expandsz; ValueName: "Path"; ValueData: "{olddata};{app}"; Tasks: addtopath; Check: NotInPath(ExpandConstant('{app}'))

[Run]
Filename: "{app}\Track.exe"; Description: "Track を起動する"; Flags: nowait postinstall skipifsilent
; An update started from Track's 「アップデート」 (/SILENT /relaunch=1) opens Track again from
; CurStepChanged(ssDone) below, once the installer has finished (not here, mid-way).

[UninstallDelete]
; The install folder itself, once the uninstaller has emptied it.
Type: dirifempty; Name: "{app}"

[Code]
{ Runs a PowerShell line hidden (from the system folder, so it never holds the install folder)
  and returns its exit code. }
function PowerShell(Command: String): Integer;
begin
  if not Exec(ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe'),
      '-NoProfile -NonInteractive -ExecutionPolicy Bypass -Command "' + Command + '"',
      ExpandConstant('{sys}'), SW_HIDE, ewWaitUntilTerminated, Result) then
    Result := -1;
end;

{ The Track started from this install folder (not some other program named Track). }
function TrackProcesses(): String;
begin
  Result := 'Get-Process Track -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq ''' + ExpandConstant('{app}') + '\Track.exe'' }';
end;

function TrackRunning(): Boolean;
begin
  Result := PowerShell('if (' + TrackProcesses() + ') { exit 1 } else { exit 0 }') = 1;
end;

{ Closes Track as its close button would (it saves as it goes), and forces it only if it is still
  there after 5 seconds. }
procedure CloseTrack();
begin
  PowerShell(TrackProcesses() + ' | ForEach-Object { [void]$_.CloseMainWindow(); if (-not $_.WaitForExit(5000)) { $_.Kill(); [void]$_.WaitForExit(5000) } }');
end;

{ False when the user chose to keep Track running (and so to stop). }
function CloseRunningTrack(Silent: Boolean): Boolean;
begin
  Result := True;
  if not TrackRunning() then
    exit;
  if not Silent then
    if MsgBox('Track が起動しています。Track を終了して続けますか？', mbConfirmation, MB_YESNO) <> IDYES then
    begin
      Result := False;
      exit;
    end;
  CloseTrack();
  if TrackRunning() then
  begin
    if not Silent then
      MsgBox('Track を終了できませんでした。Track を閉じてから、もう一度試してください。', mbError, MB_OK);
    Result := False;
  end;
end;

function RelaunchAfterUpdate(): Boolean;
begin
  Result := WizardSilent() and (ExpandConstant('{param:relaunch|0}') = '1');
end;

{ The last step, right before the installer closes: open the updated Track. }
procedure CurStepChanged(CurStep: TSetupStep);
var
  Code: Integer;
begin
  if (CurStep = ssDone) and RelaunchAfterUpdate() then
    ExecAsOriginalUser(ExpandConstant('{app}\Track.exe'), '', ExpandConstant('{app}'), SW_SHOWNORMAL, ewNoWait, Code);
end;

{ Installing over a running Track. }
function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if not CloseRunningTrack(WizardSilent()) then
    Result := 'Track が起動したままのため、インストールを中止しました。';
end;

{ Uninstalling while Track runs: its exe could not be removed otherwise. }
function InitializeUninstall(): Boolean;
begin
  Result := CloseRunningTrack(UninstallSilent());
end;

function UserPath(): String;
begin
  if not RegQueryStringValue(HKEY_CURRENT_USER, 'Environment', 'Path', Result) then
    Result := '';
end;

{ Whether Dir is already one of the user's PATH entries. }
function NotInPath(Dir: String): Boolean;
begin
  Result := Pos(';' + Uppercase(Dir) + ';', ';' + Uppercase(UserPath()) + ';') = 0;
end;

{ The uninstaller takes the install folder back out of the user's PATH. }
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Path, Dir: String;
  P: Integer;
begin
  if CurUninstallStep <> usPostUninstall then
    exit;
  Path := ';' + UserPath() + ';';
  Dir := ';' + ExpandConstant('{app}') + ';';
  P := Pos(Uppercase(Dir), Uppercase(Path));
  if P = 0 then
    exit;
  Delete(Path, P, Length(Dir) - 1);
  Path := Copy(Path, 2, Length(Path) - 2);
  RegWriteExpandStringValue(HKEY_CURRENT_USER, 'Environment', 'Path', Path);
end;
