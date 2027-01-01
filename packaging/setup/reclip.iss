; Installer for one user, without administrator rights. Built by build.ps1, which passes Version and Exe.
#ifndef Version
  #error Run build.ps1
#endif

[Setup]
AppId={{7C1B6E0B-6C0E-4C55-9F7D-2B1E6A0E52C1}
AppName=ReClip
AppVersion={#Version}
AppVerName=ReClip {#Version}
AppPublisher=ReClip open source project
DefaultDirName={localappdata}\Programs\ReClip
DisableProgramGroupPage=yes
DisableDirPage=auto
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17134
OutputDir={#OutDir}
OutputBaseFilename=ReClip-Setup
SetupIconFile=..\..\assets\reclip.ico
UninstallDisplayIcon={app}\reclip.exe
UninstallDisplayName=ReClip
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
VersionInfoProductName=ReClip
VersionInfoProductVersion={#Version}
VersionInfoProductTextVersion={#Version}
VersionInfoVersion={#Version}
VersionInfoTextVersion={#Version}
VersionInfoCompany=ReClip open source project
VersionInfoDescription=ReClip Setup
VersionInfoCopyright=ReClip contributors, GPL-3.0-or-later

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "sv"; MessagesFile: "compiler:Languages\Swedish.isl"
Name: "de"; MessagesFile: "compiler:Languages\German.isl"
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "pl"; MessagesFile: "compiler:Languages\Polish.isl"

[CustomMessages]
en.RemoveSettings=Also remove ReClip's settings, favorites and thumbnails?%n%nYour clips are kept either way.
sv.RemoveSettings=Vill du även ta bort ReClips inställningar, favoriter och miniatyrer?%n%nDina klipp behålls oavsett.
de.RemoveSettings=Auch die Einstellungen, Favoriten und Vorschaubilder von ReClip entfernen?%n%nDeine Clips bleiben in jedem Fall erhalten.
es.RemoveSettings=¿Eliminar también los ajustes, favoritos y miniaturas de ReClip?%n%nTus clips se conservan en ambos casos.
pl.RemoveSettings=Usunąć też ustawienia, ulubione i miniatury ReClip?%n%nTwoje klipy zostaną w obu przypadkach.

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "{#Exe}"; DestDir: "{app}"; DestName: "reclip.exe"; Flags: ignoreversion
Source: "{#Deck}"; DestDir: "{app}"; DestName: "ReClip.streamDeckPlugin"; Flags: ignoreversion
Source: "{#FiveM}"; DestDir: "{app}"; DestName: "ReClip-FiveM.zip"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "..\..\THIRD-PARTY.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\PRIVACY.md"; DestDir: "{app}"; DestName: "PRIVACY.txt"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\ReClip"; Filename: "{app}\reclip.exe"
Name: "{autodesktop}\ReClip"; Filename: "{app}\reclip.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\reclip.exe"; Description: "{cm:LaunchProgram,ReClip}"; Flags: nowait postinstall skipifsilent
; ReClip updates itself by running this setup silently, so it has to be started again.
Filename: "{app}\reclip.exe"; Parameters: "--tlo"; Flags: nowait; Check: UpdateMode('tray')
Filename: "{app}\reclip.exe"; Flags: nowait; Check: UpdateMode('window')

[Code]
const
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';

function UpdateMode(Mode: String): Boolean;
begin
  Result := WizardSilent and (ExpandConstant('{param:UPDATE|}') = Mode);
end;

{ ReClip finishes a running recording before it exits. }
procedure CloseReClip;
var
  Code: Integer;
begin
  if FileExists(ExpandConstant('{app}\reclip.exe')) then
    Exec(ExpandConstant('{app}\reclip.exe'), '--zamknij', '', SW_HIDE, ewWaitUntilTerminated, Code);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  CloseReClip;
  Result := '';
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
var
  Code: Integer;
  Value, Settings, Data: String;
begin
  if Step = usUninstall then
  begin
    CloseReClip;
    { Takes ReClip's small file out of the CS2 folder, if it is there. }
    if FileExists(ExpandConstant('{app}\reclip.exe')) then
      Exec(ExpandConstant('{app}\reclip.exe'), '--sprzataj', '', SW_HIDE, ewWaitUntilTerminated, Code);
    { "Start with Windows" is turned on in ReClip itself. Another copy's entry is left alone. }
    if RegQueryStringValue(HKCU, RunKey, 'Reclip', Value) and
       (Pos(Lowercase(ExpandConstant('{app}\reclip.exe')), Lowercase(Value)) > 0) then
      RegDeleteValue(HKCU, RunKey, 'Reclip');
  end;
  if Step = usPostUninstall then
  begin
    Settings := ExpandConstant('{userappdata}\Reclip');
    Data := ExpandConstant('{localappdata}\Reclip');
    DelTree(Data + '\buffer', True, True, True);
    DelTree(Data + '\update', True, True, True);
    DelTree(Data + '\send', True, True, True);
    if SuppressibleMsgBox(CustomMessage('RemoveSettings'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) = IDYES then
    begin
      { Only files ReClip made: someone may keep clips in the same folder. }
      DeleteFile(Settings + '\config.toml');
      DeleteFile(Settings + '\ulubione.txt');
      DeleteFile(Data + '\reclip.log');
      DeleteFile(Data + '\program.txt');
      DelTree(Data + '\thumbs', True, True, True);
      DelTree(Data + '\icons', True, True, True);
      RemoveDir(Settings);
      RemoveDir(Data);
    end;
  end;
end;
