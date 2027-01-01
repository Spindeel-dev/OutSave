; Installer for one user, without administrator rights. Built by build.ps1, which passes Version and Exe.
#ifndef Version
  #error Run build.ps1
#endif

[Setup]
AppId={{7C1B6E0B-6C0E-4C55-9F7D-2B1E6A0E52C1}
AppName=OutSave
AppVersion={#Version}
AppVerName=OutSave {#Version}
AppPublisher=OutSave open source project
DefaultDirName={localappdata}\Programs\OutSave
DisableProgramGroupPage=yes
DisableDirPage=auto
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17134
OutputDir={#OutDir}
OutputBaseFilename=OutSave-Setup
SetupIconFile=..\..\assets\outsave.ico
UninstallDisplayIcon={app}\outsave.exe
UninstallDisplayName=OutSave
WizardStyle=modern dark
WizardSmallImageFile=..\..\assets\icon.png
Compression=lzma2/max
SolidCompression=yes
#ifdef UninstallerDir
; Setup unpacks itself to a second program that also becomes the uninstaller. This lets us sign that one too:
; the first run writes it to UninstallerDir and stops, the second run uses the signed file.
SignedUninstaller=yes
SignedUninstallerDir={#UninstallerDir}
#endif
; Code signing requires the same product name and version in every file.
VersionInfoProductName=OutSave
VersionInfoProductVersion={#Version}
VersionInfoProductTextVersion={#Version}
VersionInfoVersion={#Version}
VersionInfoTextVersion={#Version}
VersionInfoCompany=OutSave open source project
VersionInfoDescription=OutSave Setup
VersionInfoCopyright=OutSave contributors, GPL-3.0-or-later

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "sv"; MessagesFile: "compiler:Languages\Swedish.isl"
Name: "de"; MessagesFile: "compiler:Languages\German.isl"
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "pl"; MessagesFile: "compiler:Languages\Polish.isl"

[CustomMessages]
en.RemoveSettings=Also remove OutSave's settings, favorites and thumbnails?%n%nYour clips are kept either way.
sv.RemoveSettings=Vill du även ta bort OutSaves inställningar, favoriter och miniatyrer?%n%nDina klipp behålls oavsett.
de.RemoveSettings=Auch die Einstellungen, Favoriten und Vorschaubilder von OutSave entfernen?%n%nDeine Clips bleiben in jedem Fall erhalten.
es.RemoveSettings=¿Eliminar también los ajustes, favoritos y miniaturas de OutSave?%n%nTus clips se conservan en ambos casos.
pl.RemoveSettings=Usunąć też ustawienia, ulubione i miniatury OutSave?%n%nTwoje klipy zostaną w obu przypadkach.

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "{#Exe}"; DestDir: "{app}"; DestName: "outsave.exe"; Flags: ignoreversion
Source: "{#Deck}"; DestDir: "{app}"; DestName: "OutSave.streamDeckPlugin"; Flags: ignoreversion
Source: "{#FiveM}"; DestDir: "{app}"; DestName: "OutSave-FiveM.zip"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "..\..\THIRD-PARTY.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\PRIVACY.md"; DestDir: "{app}"; DestName: "PRIVACY.txt"; Flags: ignoreversion

; OutSave was called ReClip. The update runs in the same folder and replaces the old files.
[InstallDelete]
Type: files; Name: "{app}\reclip.exe"
Type: files; Name: "{app}\ReClip.streamDeckPlugin"
Type: files; Name: "{app}\ReClip-FiveM.zip"
Type: files; Name: "{autoprograms}\ReClip.lnk"
Type: files; Name: "{autodesktop}\ReClip.lnk"

[Icons]
Name: "{autoprograms}\OutSave"; Filename: "{app}\outsave.exe"
Name: "{autodesktop}\OutSave"; Filename: "{app}\outsave.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\outsave.exe"; Description: "{cm:LaunchProgram,OutSave}"; Flags: nowait postinstall skipifsilent
; OutSave updates itself by running this setup silently, so it has to be started again.
Filename: "{app}\outsave.exe"; Parameters: "--tlo"; Flags: nowait; Check: UpdateMode('tray')
Filename: "{app}\outsave.exe"; Flags: nowait; Check: UpdateMode('window')

[Code]
const
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';

function UpdateMode(Mode: String): Boolean;
begin
  Result := WizardSilent and (ExpandConstant('{param:UPDATE|}') = Mode);
end;

{ OutSave finishes a running recording before it exits. }
procedure CloseOutSave;
var
  Code: Integer;
begin
  { The same program before it was renamed. }
  if FileExists(ExpandConstant('{app}\reclip.exe')) then
    Exec(ExpandConstant('{app}\reclip.exe'), '--zamknij', '', SW_HIDE, ewWaitUntilTerminated, Code);
  if FileExists(ExpandConstant('{app}\outsave.exe')) then
    Exec(ExpandConstant('{app}\outsave.exe'), '--zamknij', '', SW_HIDE, ewWaitUntilTerminated, Code);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  CloseOutSave;
  Result := '';
end;

procedure RemoveParts(Name: String);
var
  Data: String;
begin
  Data := ExpandConstant('{localappdata}\') + Name;
  DelTree(Data + '\buffer', True, True, True);
  DelTree(Data + '\update', True, True, True);
  DelTree(Data + '\send', True, True, True);
end;

{ Only files OutSave made: someone may keep clips in the same folder. }
procedure RemoveSettings(Name: String);
var
  Settings, Data: String;
begin
  Settings := ExpandConstant('{userappdata}\') + Name;
  Data := ExpandConstant('{localappdata}\') + Name;
  DeleteFile(Settings + '\config.toml');
  DeleteFile(Settings + '\ulubione.txt');
  DeleteFile(Data + '\outsave.log');
  DeleteFile(Data + '\reclip.log');
  DeleteFile(Data + '\program.txt');
  DelTree(Data + '\thumbs', True, True, True);
  DelTree(Data + '\icons', True, True, True);
  RemoveDir(Settings);
  RemoveDir(Data);
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
var
  Code: Integer;
  Value: String;
begin
  if Step = usUninstall then
  begin
    CloseOutSave;
    { Takes OutSave's small file out of the CS2 folder, if it is there. }
    if FileExists(ExpandConstant('{app}\outsave.exe')) then
      Exec(ExpandConstant('{app}\outsave.exe'), '--sprzataj', '', SW_HIDE, ewWaitUntilTerminated, Code);
    { The entry kept its name from ReClip, so Windows remembers the user's choice.
      "Start with Windows" is turned on in OutSave itself. Another copy's entry is left alone. }
    if RegQueryStringValue(HKCU, RunKey, 'Reclip', Value) and
       (Pos(Lowercase(ExpandConstant('{app}\outsave.exe')), Lowercase(Value)) > 0) then
      RegDeleteValue(HKCU, RunKey, 'Reclip');
  end;
  if Step = usPostUninstall then
  begin
    { People who came from ReClip still have their files under that name. }
    RemoveParts('OutSave');
    RemoveParts('Reclip');
    if SuppressibleMsgBox(CustomMessage('RemoveSettings'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) = IDYES then
    begin
      RemoveSettings('OutSave');
      RemoveSettings('Reclip');
    end;
  end;
end;
