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
; Asks to close a running Track before replacing it.
CloseApplications=yes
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

[Code]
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
