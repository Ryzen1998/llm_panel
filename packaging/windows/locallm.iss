; LocalLM's installer (Inno Setup 6): for the user who runs it, with no administrator rights, into
; %USERPROFILE%\local-llm\bin. Chats, settings and models lie beside that folder and are never touched,
; neither by a newer version put over this one nor by the uninstaller.
; packaging/windows/package.ps1 runs it, with /DVersion, /DFrom (deploy.ps1's folder) and /DTo.
[Setup]
AppId=LocalLM
AppName=LocalLM
AppVersion={#Version}
AppPublisher=LocalLM
AppPublisherURL=https://github.com/Ryzen1998/llm_panel
VersionInfoVersion={#Version}
PrivilegesRequired=lowest
DefaultDirName={code:Home}\local-llm\bin
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableWelcomePage=no
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
LicenseFile={#From}\LICENSE
SetupIconFile=..\..\assets\icon.ico
UninstallDisplayIcon={app}\locallm.ico
UninstallDisplayName=LocalLM
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
ChangesEnvironment=yes
; (Windows asks the programs that hold a file to close; whoever is at work in one can say no)
CloseApplications=yes
RestartApplications=no
OutputDir={#To}
OutputBaseFilename=LocalLM-{#Version}-windows-x64-setup

[Tasks]
Name: desktop; Description: "Put LocalLM on the desktop too"; Flags: unchecked
Name: command; Description: "Make the command ""locallm"" known to terminals"

[InstallDelete]
; Qt's own folders of the version before: nothing of the user's is in them
Type: filesandordirs; Name: "{app}\qml"
Type: filesandordirs; Name: "{app}\resources"
Type: files; Name: "{app}\Qt6*.dll"

[Files]
Source: "{#From}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "..\..\assets\icon.ico"; DestDir: "{app}"; DestName: "locallm.ico"; Flags: ignoreversion
Source: "locallm.cmd"; DestDir: "{app}\..\cmd"; Flags: ignoreversion; Tasks: command

[Icons]
Name: "{userprograms}\LocalLM"; Filename: "{app}\locallm-app.exe"; WorkingDir: "{app}"; IconFilename: "{app}\locallm.ico"; Comment: "Chat with a local model"; AppUserModelID: "LocalLM"
Name: "{userdesktop}\LocalLM"; Filename: "{app}\locallm-app.exe"; WorkingDir: "{app}"; IconFilename: "{app}\locallm.ico"; AppUserModelID: "LocalLM"; Tasks: desktop

[Registry]
Root: HKCU; Subkey: "Environment"; ValueType: expandsz; ValueName: "Path"; ValueData: "{olddata};{code:CommandDir}"; Check: CommandDirMissing; Tasks: command

[Run]
Filename: "{app}\locallm-app.exe"; Description: "Open LocalLM"; Flags: nowait postinstall skipifsilent

[UninstallRun]
; the shortcuts of artifacts installed as apps, and the daemon's start at login
Filename: "{app}\locallm.exe"; Parameters: "before-uninstall"; Flags: runhidden; RunOnceId: "entries"

[UninstallDelete]
Type: files; Name: "{app}\.*.old"

[Code]
{ the folder LocalLM takes for its data: %HOME% where there is one, else the user's profile }
function Home(Param: String): String;
begin
  Result := GetEnv('HOME');
  if (Result = '') or not DirExists(Result) then
    Result := GetEnv('USERPROFILE');
end;

function CommandDir(Param: String): String;
begin
  Result := Home('') + '\local-llm\cmd';
end;

function CommandDirMissing: Boolean;
var
  Path: String;
begin
  if not RegQueryStringValue(HKCU, 'Environment', 'Path', Path) then
    Path := '';
  Result := Pos(';' + Lowercase(CommandDir('')) + ';', ';' + Lowercase(Path) + ';') = 0;
end;

function InUse(Name: String): Boolean;
var
  F: TFileStream;
begin
  Result := False;
  if FileExists(Name) then
    try
      F := TFileStream.Create(Name, fmOpenReadWrite);
      F.Free;
    except
      Result := True;
    end;
end;

function InitializeUninstall: Boolean;
begin
  Result := not (InUse(ExpandConstant('{app}\locallm-app.exe')) or InUse(ExpandConstant('{app}\locallm.exe')));
  if not Result then
    SuppressibleMsgBox('LocalLM is open. Close it (and stop its background daemon with "locallm stop", if you use that), then uninstall it again.', mbError, MB_OK, IDOK);
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
var
  Path, Mine: String;
  At: Integer;
begin
  if Step <> usPostUninstall then
    Exit;
  Mine := ';' + ExtractFileDir(ExpandConstant('{app}')) + '\cmd';
  if RegQueryStringValue(HKCU, 'Environment', 'Path', Path) then
  begin
    At := Pos(Lowercase(Mine) + ';', Lowercase(Path) + ';');
    if At > 0 then
    begin
      Delete(Path, At, Length(Mine));
      RegWriteExpandStringValue(HKCU, 'Environment', 'Path', Path);
    end;
  end;
  if not UninstallSilent then
    MsgBox('LocalLM is gone. Your chats, settings and models are still in ' + ExtractFileDir(ExpandConstant('{app}')) + '. Delete that folder if you don''t want them any more.', mbInformation, MB_OK);
end;
