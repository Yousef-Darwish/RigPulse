; RigPulse Setup: a per-user install with no admin prompt (like VS Code's user installer).
; Build (from the code folder):  iscc /DAppVersion=0.3.0 /DBinDir=<folder with the two exes> installer\rigpulse.iss
; The release workflow (.github/workflows/release.yml) builds it on every v* tag.
;
; Program files go to the install folder (default %LOCALAPPDATA%\Programs\RigPulse). Recordings and settings stay
; in %USERPROFILE%\RigPulse, which uninstalling only deletes if the user says yes.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef BinDir
  #define BinDir "..\target\release"
#endif

[Setup]
; Never change the AppId: Setup uses it to find an existing install, its folder and its options.
AppId={{B344BAB1-84B6-4A27-BE3B-BC43FF9FF349}
AppName=RigPulse
AppVersion={#AppVersion}
AppVerName=RigPulse {#AppVersion}
AppPublisher=Seorex
AppPublisherURL=https://github.com/Yousef-Darwish/RigPulse
AppSupportURL=https://github.com/Yousef-Darwish/RigPulse/issues
AppUpdatesURL=https://github.com/Yousef-Darwish/RigPulse/releases
AppCopyright=Copyright (c) 2026 Seorex. MIT License.
VersionInfoVersion={#AppVersion}
VersionInfoCompany=Seorex
VersionInfoDescription=RigPulse Setup
VersionInfoProductName=RigPulse
VersionInfoProductVersion={#AppVersion}
PrivilegesRequired=lowest
DefaultDirName={autopf}\RigPulse
DisableProgramGroupPage=yes
UninstallDisplayName=RigPulse
UninstallDisplayIcon={app}\rigpulse.ico
SetupIconFile=..\ui\assets\rigpulse.ico
WizardStyle=modern dark
WizardImageFile=wizard-large-100.bmp,wizard-large-200.bmp
WizardSmallImageFile=wizard-small-100.bmp,wizard-small-200.bmp
LicenseFile=..\LICENSE
OutputDir=..\dist
OutputBaseFilename=RigPulse-Setup-{#AppVersion}
Compression=lzma2/max
SolidCompression=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
; A RigPulse window that's still open is closed before its files are replaced.
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "autostart"; Description: "Start the collector when I sign in to Windows (records games automatically)"
Name: "desktopicon"; Description: "Create a desktop shortcut"; Flags: unchecked
Name: "allowfps"; Description: "Allow FPS capture (asks for admin once; works after you sign out and back in)"; Flags: unchecked

[Files]
Source: "{#BinDir}\rigpulse.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BinDir}\rigpulse-agent.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\ui\assets\rigpulse.ico"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "..\ui\assets\fonts\OFL.txt"; DestDir: "{app}"; DestName: "Inter-font-license.txt"; Flags: ignoreversion
Source: "..\docs\DATA_FORMAT.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\RigPulse"; Filename: "{app}\rigpulse.exe"; IconFilename: "{app}\rigpulse.ico"; Comment: "RigPulse game performance monitor"
Name: "{autodesktop}\RigPulse"; Filename: "{app}\rigpulse.exe"; IconFilename: "{app}\rigpulse.ico"; Comment: "RigPulse game performance monitor"; Tasks: desktopicon

[Run]
; Adds the collector's Startup shortcut and starts it (the collector's own --install, which leaves Setup's files in place).
Filename: "{app}\rigpulse-agent.exe"; Parameters: "--install"; Tasks: autostart; Flags: runhidden waituntilterminated; StatusMsg: "Starting the collector..."
Filename: "{app}\rigpulse-agent.exe"; Tasks: not autostart; Flags: runhidden nowait
Filename: "{app}\rigpulse-agent.exe"; Parameters: "--allow-fps ""{code:FpsAccount}"""; Verb: "runas"; Tasks: allowfps; Flags: shellexec runhidden waituntilterminated; StatusMsg: "Allowing FPS capture..."
Filename: "{app}\rigpulse.exe"; Description: "Open RigPulse"; Flags: nowait postinstall skipifsilent
; After a silent update started from the RigPulse window, open the window again.
Filename: "{app}\rigpulse.exe"; Flags: nowait; Check: IsUpdate

[UninstallRun]
; Stops the collector, reopens any apps it closed for a game and removes its Startup shortcut.
Filename: "{app}\rigpulse-agent.exe"; Parameters: "--uninstall"; Flags: runhidden waituntilterminated; RunOnceId: "StopCollector"

[Code]
function IsUpdate: Boolean;
begin
  Result := ExpandConstant('{param:update|0}') = '1';
end;

{ The account to add to "Performance Log Users" (the same DOMAIN\user the RigPulse window passes). }
function FpsAccount(Param: String): String;
begin
  Result := GetEnv('USERDOMAIN') + '\' + GetUserNameString;
end;

{ Stops running collectors (this install's, or the old self-install's in %USERPROFILE%\RigPulse\bin) so their
  files can be replaced. The new collector does it, since older ones don't know --stop. }
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Code: Integer;
begin
  Result := '';
  ExtractTemporaryFile('rigpulse-agent.exe');
  Exec(ExpandConstant('{tmp}\rigpulse-agent.exe'), '--stop', '', SW_HIDE, ewWaitUntilTerminated, Code);
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  OldBin: String;
begin
  if CurStep = ssPostInstall then
  begin
    { The old self-install copied both exes to RigPulse\bin; this install replaces it. Data is left alone. }
    OldBin := ExpandConstant('{%USERPROFILE}\RigPulse\bin');
    if DirExists(OldBin) then
    begin
      DeleteFile(OldBin + '\rigpulse-agent.exe');
      DeleteFile(OldBin + '\rigpulse.exe');
      RemoveDir(OldBin);
    end;
    if not WizardIsTaskSelected('autostart') then
      DeleteFile(ExpandConstant('{userstartup}\RigPulse Agent.lnk'));
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Data: String;
begin
  if (CurUninstallStep = usPostUninstall) and not UninstallSilent then
  begin
    Data := ExpandConstant('{%USERPROFILE}\RigPulse');
    if DirExists(Data) and (MsgBox('Also delete your RigPulse recordings and settings?' + #13#10#13#10 + Data,
        mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES) then
      DelTree(Data, True, True, True);
  end;
end;
