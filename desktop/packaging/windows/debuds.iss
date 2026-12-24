#ifndef AppVersion
  #define AppVersion "1.1.0"
#endif
#ifndef SourceExe
  #define SourceExe "..\..\target\release\debuds.exe"
#endif
#ifndef OutputDir
  #define OutputDir "..\..\dist"
#endif
#ifndef OutputBaseFilename
  #define OutputBaseFilename "Debuds-setup"
#endif

[Setup]
AppId={{7E8E6E4A-5F2B-4B9E-9A7C-3D1F8C2A4E61}
AppName=Debuds
AppVersion={#AppVersion}
AppVerName=Debuds {#AppVersion}
AppPublisher=Debuds
AppPublisherURL=https://github.com/kemoy0ussef/Debuds
AppSupportURL=https://github.com/kemoy0ussef/Debuds/issues
DefaultDirName={autopf}\Debuds
DefaultGroupName=Debuds
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir={#OutputDir}
OutputBaseFilename={#OutputBaseFilename}
SetupIconFile=..\..\assets\debuds.ico
UninstallDisplayIcon={app}\Debuds.exe
UninstallDisplayName=Debuds
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
CloseApplications=force
RestartApplications=no

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#SourceExe}"; DestDir: "{app}"; DestName: "Debuds.exe"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Debuds"; Filename: "{app}\Debuds.exe"
Name: "{autodesktop}\Debuds"; Filename: "{app}\Debuds.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\Debuds.exe"; Description: "Launch Debuds"; Flags: nowait postinstall skipifsilent

[Code]
procedure RunQuitIfExists(const ExePath: string);
var
  ResultCode: Integer;
begin
  if FileExists(ExePath) then
  begin
    Exec(ExePath, '--quit', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
    Sleep(250);
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  AppExe: string;
begin
  AppExe := ExpandConstant('{app}\Debuds.exe');
  if FileExists(AppExe) then
  begin
    RunQuitIfExists(AppExe);
  end
  else
  begin
    try
      ExtractTemporaryFile('Debuds.exe');
      RunQuitIfExists(ExpandConstant('{tmp}\Debuds.exe'));
    except
    end;
  end;
  Result := '';
end;

function InitializeUninstall(): Boolean;
begin
  RunQuitIfExists(ExpandConstant('{app}\Debuds.exe'));
  Result := True;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
  begin
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'Debuds');
  end;
end;
