; Spatial3D - installateur (Inno Setup 6)
; Compilé par GitHub Actions : ISCC /DAppVersion=x.y.z /DSourceDir=..\dist installer\Spatial3D.iss
; Installation par utilisateur (aucun droit administrateur), au même endroit
; que build-windows.bat : une installation existante est mise à jour, réglages conservés.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef SourceDir
  #define SourceDir "..\dist"
#endif

[Setup]
AppId={{B7E2F4A1-3C5D-4E6F-8A9B-0C1D2E3F4A5B}
AppName=Spatial3D
AppVersion={#AppVersion}
AppVerName=Spatial3D {#AppVersion}
AppPublisher=BJMPC Informatique
AppPublisherURL=https://github.com/traekperso-lgtm/BJMPC-Spatial3D
AppCopyright=BJMPC Informatique
VersionInfoVersion={#AppVersion}
VersionInfoCompany=BJMPC Informatique
VersionInfoDescription=Installateur de Spatial3D
DefaultDirName={localappdata}\Spatial3D
DisableDirPage=yes
DefaultGroupName=Spatial3D
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.19041
OutputDir=..\installer-out
OutputBaseFilename=Spatial3D-{#AppVersion}-Setup
SetupIconFile=..\res\spatial3d.ico
UninstallDisplayIcon={app}\Spatial3D.exe
UninstallDisplayName=Spatial3D
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
; Spatial3D se réduit dans la zone de notification au lieu de se fermer : on l'arrête nous-mêmes
; (PrepareToInstall) puis on rétablit le son direct des autres applications.
CloseApplications=no

[Languages]
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"

[Tasks]
Name: "desktopicon"; Description: "Créer un raccourci sur le Bureau"; GroupDescription: "Raccourcis :"

[Files]
Source: "{#SourceDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[InstallDelete]
; anciennes DLL FFmpeg (versions avec lecteur de fichiers) et anciens lanceurs / raccourcis
Type: files; Name: "{app}\avcodec-*.dll"
Type: files; Name: "{app}\avformat-*.dll"
Type: files; Name: "{app}\avutil-*.dll"
Type: files; Name: "{app}\avfilter-*.dll"
Type: files; Name: "{app}\avdevice-*.dll"
Type: files; Name: "{app}\swresample-*.dll"
Type: files; Name: "{app}\swscale-*.dll"
Type: files; Name: "{app}\Spatial3D-lancer.bat"
Type: files; Name: "{userdesktop}\Spatial3D (son 3D).lnk"
Type: files; Name: "{userdesktop}\Spatial3D temps reel.lnk"
Type: files; Name: "{userprograms}\Spatial3D\Spatial3D (son 3D).lnk"
Type: files; Name: "{userprograms}\Spatial3D\Spatial3D temps reel.lnk"
Type: files; Name: "{userstartup}\Spatial3D temps reel.lnk"
Type: files; Name: "{usersendto}\Spatial3D (son 3D).lnk"

[Icons]
Name: "{group}\Spatial3D"; Filename: "{app}\Spatial3D.exe"; WorkingDir: "{app}"; Comment: "Spatialisation 3D"
Name: "{group}\Spatial3D - retablir le son"; Filename: "{app}\spatial3d-cli.exe"; Parameters: "--restaurer"; WorkingDir: "{app}"; IconFilename: "{app}\Spatial3D.exe"; Comment: "Rétablit le volume des autres applications"
Name: "{group}\Désinstaller Spatial3D"; Filename: "{uninstallexe}"
Name: "{userdesktop}\Spatial3D"; Filename: "{app}\Spatial3D.exe"; WorkingDir: "{app}"; Comment: "Spatialisation 3D"; Tasks: desktopicon

[Run]
Filename: "{app}\Spatial3D.exe"; Description: "Lancer Spatial3D"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/f /im Spatial3D.exe"; Flags: runhidden; RunOnceId: "StopSpatial3D"
Filename: "{sys}\taskkill.exe"; Parameters: "/f /im spatial3d-cli.exe"; Flags: runhidden; RunOnceId: "StopSpatial3DCli"
Filename: "{app}\spatial3d-cli.exe"; Parameters: "--restaurer"; Flags: runhidden; RunOnceId: "RestoreSound"

[Messages]
fr.FinishedLabel=Spatial3D est installé.%n%nCliquez sur « Activer le son 3D » : le son des autres applications est spatialisé, sans changer la sortie de Windows. La capture est stéréo, parce que Windows a déjà mélangé chaque application.

[Code]
var
  WasRunning: Boolean;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  rc: Integer;
begin
  WasRunning := Exec(ExpandConstant('{sys}\taskkill.exe'), '/f /im Spatial3D.exe', '', SW_HIDE, ewWaitUntilTerminated, rc) and (rc = 0);
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/f /im spatial3d-cli.exe', '', SW_HIDE, ewWaitUntilTerminated, rc);
  if WasRunning then Sleep(1000);
  Result := '';
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  rc: Integer;
begin
  if CurStep = ssPostInstall then begin
    if WasRunning then
      Exec(ExpandConstant('{app}\spatial3d-cli.exe'), '--restaurer', '', SW_HIDE, ewWaitUntilTerminated, rc);
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
    RegDeleteValue(HKEY_CURRENT_USER, 'Software\Microsoft\Windows\CurrentVersion\Run', 'Spatial3D');
end;
