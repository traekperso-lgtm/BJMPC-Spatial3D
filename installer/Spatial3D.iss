; Spatial3D - installateur (Inno Setup 6)
; Compilé par GitHub Actions : ISCC /DAppVersion=x.y.z /DSourceDir=..\dist installer\Spatial3D.iss
; Installation par utilisateur (aucun droit administrateur pour Spatial3D lui-même), au même endroit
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
MinVersion=10.0.17763
OutputDir=..\installer-out
OutputBaseFilename=Spatial3D-{#AppVersion}-Setup
SetupIconFile=..\res\spatial3d.ico
UninstallDisplayIcon={app}\Spatial3D.exe
UninstallDisplayName=Spatial3D
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
; Spatial3D se réduit dans la zone de notification au lieu de se fermer : on l'arrête nous-mêmes
; (PrepareToInstall) puis on rend la vraie sortie audio à Windows.
CloseApplications=no

[Languages]
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"

[Tasks]
Name: "desktopicon"; Description: "Créer un raccourci sur le Bureau"; GroupDescription: "Raccourcis :"
Name: "vbcable"; Description: "Installer VB-Cable (carte son virtuelle gratuite de VB-Audio, nécessaire au son 3D en temps réel ; redémarrage de l'ordinateur ensuite)"; GroupDescription: "Son 3D en temps réel :"; Check: not VbCableInstalled

[Files]
Source: "{#SourceDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "vbcable.ps1"; Flags: dontcopy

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
Name: "{group}\Spatial3D - retablir le son"; Filename: "{app}\spatial3d-cli.exe"; Parameters: "--restaurer"; WorkingDir: "{app}"; IconFilename: "{app}\Spatial3D.exe"; Comment: "Remet la vraie sortie audio par défaut"
Name: "{group}\Désinstaller Spatial3D"; Filename: "{uninstallexe}"
Name: "{userdesktop}\Spatial3D"; Filename: "{app}\Spatial3D.exe"; WorkingDir: "{app}"; Comment: "Spatialisation 3D"; Tasks: desktopicon

[Run]
Filename: "{app}\Spatial3D.exe"; Description: "Lancer Spatial3D"; Flags: nowait postinstall skipifsilent; Check: not VbCableJustInstalled

[UninstallRun]
; arrêt puis sortie audio normale rendue à Windows (sinon le son resterait sur VB-Cable)
Filename: "{sys}\taskkill.exe"; Parameters: "/f /im Spatial3D.exe"; Flags: runhidden; RunOnceId: "StopSpatial3D"
Filename: "{sys}\taskkill.exe"; Parameters: "/f /im spatial3d-cli.exe"; Flags: runhidden; RunOnceId: "StopSpatial3DCli"
Filename: "{app}\spatial3d-cli.exe"; Parameters: "--restaurer"; Flags: runhidden; RunOnceId: "RestoreSound"

[Messages]
fr.FinishedLabel=Spatial3D est installé.%n%nCliquez sur « Activer le son 3D » : tout le son de Windows est spatialisé (au casque ou sur vos enceintes). Quitter Spatial3D remet toujours la sortie audio normale.
fr.FinishedRestartLabel=Spatial3D est installé. VB-Cable vient d'être ajouté : redémarrez l'ordinateur avant d'activer le son 3D.

[Code]
var
  VbChecked, VbPresent, VbJustInstalled, WasRunning: Boolean;

function VbCableInstalled(): Boolean;
var
  rc: Integer;
begin
  if not VbChecked then begin
    VbPresent := Exec('powershell.exe',
      '-NoProfile -Command "if (Get-CimInstance Win32_SoundDevice | Where-Object { $_.Name -like ''*VB-Audio Virtual Cable*'' }) { exit 0 } else { exit 1 }"',
      '', SW_HIDE, ewWaitUntilTerminated, rc) and (rc = 0);
    VbChecked := True;
  end;
  Result := VbPresent;
end;

function VbCableJustInstalled(): Boolean;
begin
  Result := VbJustInstalled;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  rc: Integer;
begin
  // Mise à jour : Spatial3D ouvert (souvent réduit dans la zone de notification) -> on l'arrête
  WasRunning := Exec(ExpandConstant('{sys}\taskkill.exe'), '/f /im Spatial3D.exe', '', SW_HIDE, ewWaitUntilTerminated, rc) and (rc = 0);
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/f /im spatial3d-cli.exe', '', SW_HIDE, ewWaitUntilTerminated, rc);
  if WasRunning then Sleep(1000);
  Result := '';
end;

procedure InstallVbCable();
var
  rc: Integer;
begin
  WizardForm.StatusLabel.Caption := 'Téléchargement et installation de VB-Cable (acceptez l''autorisation administrateur puis le pilote VB-Audio)...';
  ExtractTemporaryFile('vbcable.ps1');
  if Exec('powershell.exe', '-NoProfile -ExecutionPolicy Bypass -File "' + ExpandConstant('{tmp}\vbcable.ps1') + '"',
          '', SW_HIDE, ewWaitUntilTerminated, rc) and (rc = 0) then
    VbJustInstalled := True
  else
    MsgBox('VB-Cable n''a pas pu être installé (code ' + IntToStr(rc) + ').' + #13#10 +
           'Installez-le depuis https://vb-audio.com/Cable/ puis redémarrez l''ordinateur.', mbInformation, MB_OK);
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  rc: Integer;
begin
  if CurStep = ssPostInstall then begin
    // Spatial3D arrêté pendant le son 3D : la sortie par défaut était VB-Cable, on rend la vraie
    if WasRunning then
      Exec(ExpandConstant('{app}\spatial3d-cli.exe'), '--restaurer', '', SW_HIDE, ewWaitUntilTerminated, rc);
    if WizardIsTaskSelected('vbcable') then InstallVbCable();
  end;
end;

function NeedRestart(): Boolean;
begin
  Result := VbJustInstalled;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  // « Démarrer avec Windows » (réglage de l'application) : rien ne doit rester après désinstallation
  if CurUninstallStep = usPostUninstall then
    RegDeleteValue(HKEY_CURRENT_USER, 'Software\Microsoft\Windows\CurrentVersion\Run', 'Spatial3D');
end;
