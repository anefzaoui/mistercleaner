; Mister Cleaner's Windows installer (Inno Setup 6), compiled by tools/installer/build.py, which passes
; /DAppVersion, /DFileVersion, /DArch, /DFiles (the unpacked zip), /DOut, /DAppId and, to try it out,
; /DDraft. The way it works follows Mister Download Manager's (tools/installer/mdm.iss).
;
; For this account (no administrator rights) or for everyone who uses the PC: the wizard asks. It puts
; in only Mister Cleaner and its licence texts: no other program, nothing downloaded, nothing sent, no
; box ticked beforehand. The crash monitor and the restore point helper are runs of mistercleaner.exe
; itself, so there is no second program to install.
;
; While Mister Cleaner runs, nothing is replaced or removed: the person is asked to close it, and it is
; never ended by force. Removing it asks, before anything is gone, whether its settings, backups and
; undo data go too; the program removes those itself (mistercleaner --remove-kept, win32/removal.rs).

#ifndef AppVersion
  #error Compile this with tools/installer/build.py
#endif
#define AppName "Mister Cleaner"
#define AppExe "mistercleaner.exe"
#define Home "https://github.com/anefzaoui/mistercleaner"
; The end of the files' names is a promise: the update check looks for them
; (crates/update/src/release.rs). A draft's name is none of them.
#ifdef Draft
  #define ShownName AppName + " (draft)"
  #define FileTail "-draft-setup"
#else
  #define ShownName AppName
  #define FileTail "-setup"
#endif
#if Arch == "x86"
  #define FileTail FileTail + "-x86"
#endif

[Setup]
; Never changes once a copy is out: updates and the uninstaller find the installation by it. The
; maintainer makes it (tools/installer/app-id.txt).
AppId={{{#AppId}}
AppName={#ShownName}
AppVersion={#AppVersion}
AppVerName={#ShownName} {#AppVersion}
AppPublisher=Ahmed Nefzaoui
AppPublisherURL={#Home}
AppSupportURL={#Home}/issues
AppUpdatesURL={#Home}/releases
AppCopyright=Copyright (C) 2026 Ahmed Nefzaoui. GPL-3.0-or-later.
VersionInfoVersion={#FileVersion}
VersionInfoTextVersion={#AppVersion}
VersionInfoProductVersion={#FileVersion}
VersionInfoProductTextVersion={#AppVersion}
VersionInfoCompany=Ahmed Nefzaoui
VersionInfoDescription={#ShownName} setup
VersionInfoProductName={#ShownName}

; Windows 7 with Service Pack 1 and later: the one build line (docs/windows-7.md). The 32-bit one is for
; 32-bit Windows only; on a 64-bit one it would be a second copy in another place.
MinVersion=6.1sp1
#if Arch == "x86"
ArchitecturesAllowed=x86os
#else
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
#endif

PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
DefaultDirName={autopf}\{#ShownName}
DisableProgramGroupPage=yes
SetupMutex=MisterCleaner.Setup,Global\MisterCleaner.Setup
; Windows' own way of closing programs that use a file could end one: [Code] asks the person instead.
CloseApplications=no
RestartApplications=no

WizardStyle=modern
SetupIconFile=..\..\crates\app\assets\icons\app\mcl.ico
UninstallDisplayName={#ShownName}
UninstallDisplayIcon={app}\{#AppExe}
OutputDir={#Out}
OutputBaseFilename=MisterCleaner-{#AppVersion}{#FileTail}
Compression=lzma2/max
SolidCompression=yes

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"

[Messages]
; What ArchitecturesAllowed shows on another kind of Windows.
#if Arch == "x86"
WindowsVersionNotSupported=This is the setup for 32-bit Windows, and this PC runs another kind. Take MisterCleaner-{#AppVersion}-setup.exe instead.
#else
WindowsVersionNotSupported=This is the setup for 64-bit Windows, and this PC runs another kind. For 32-bit Windows, take MisterCleaner-{#AppVersion}-setup-x86.exe instead.
#endif

[Tasks]
Name: "desktopicon"; Description: "Put a shortcut on the desktop"; Flags: unchecked

[Files]
; The checked program and texts of the zip, all but its read-me, which is about the zip.
Source: "{#Files}\*"; DestDir: "{app}"; Excludes: "README.txt"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{autoprograms}\{#ShownName}"; Filename: "{app}\{#AppExe}"
Name: "{autodesktop}\{#ShownName}"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExe}"; Description: "Start Mister Cleaner"; Flags: nowait postinstall skipifsilent unchecked

[Code]
const
  { What mistercleaner --remove-kept answers (crates/app/src/win32/removal.rs). }
  KeptAnswer = 8;
  KeptAccount = 1;
  KeptComputer = 2;
  KeptOff = 4;
  { How long a copy that was asked to close, and its crash monitor after it, are waited for. }
  CloseSeconds = 20;

function ProgramFile: String;
begin
  Result := ExpandConstant('{app}\{#AppExe}');
end;

{ Whether nothing runs from the installed program's file: Windows opens a running program's file for
  nobody who wants to write. That finds the window, the crash monitor and a restore point helper alike,
  of every account, and with administrator rights or not. Nothing is written. }
function ProgramFree: Boolean;
var
  Stream: TFileStream;
begin
  Result := True;
  if not FileExists(ProgramFile) then
    Exit;
  try
    Stream := TFileStream.Create(ProgramFile, fmOpenReadWrite or fmShareDenyNone);
    Stream.Free;
  except
    Log('The program is in use: ' + GetExceptionMessage);
    Result := False;
  end;
end;

{ /exit: the program's own way to close. Mister Cleaner saves and ends as if its window were closed.
  Not sent as administrator: only a copy with the same rights hears it, and with none running it would
  make the administrators' folder. }
procedure AskToClose;
var
  Code, Waited: Integer;
begin
  if not IsAdmin then
    Exec(ProgramFile, '/exit', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Waited := 0;
  while (Waited < CloseSeconds * 4) and not ProgramFree do
  begin
    Sleep(250);
    Waited := Waited + 1;
  end;
end;

{ True once nothing runs from the program's file; False when the person cancels, or, with nobody to
  ask (Quiet), when it is still open. }
function ProgramClosed(Quiet: Boolean): Boolean;
var
  Text: String;
begin
  Result := ProgramFree;
  if Result then
    Exit;
  if Quiet then
  begin
    AskToClose;
    Result := ProgramFree;
    Exit;
  end;
  if not IsAdmin then
  begin
    if MsgBox('Mister Cleaner is open.' + #13#10#13#10 +
      'Choose OK and it saves its settings and closes. If it is still at work, choose Cancel and let it finish first.',
      mbConfirmation, MB_OKCANCEL) <> IDOK then
      Exit;
    AskToClose;
  end;
  Text := 'Mister Cleaner is still open. Please close its window, then choose Retry.' + #13#10#13#10 +
    'No window to be seen? It may be open in another account on this PC, or still finishing a restore point, ' +
    'which can take up to 20 minutes. Nothing is closed by force.';
  Result := ProgramFree;
  while not Result do
  begin
    if MsgBox(Text, mbInformation, MB_RETRYCANCEL) <> IDRETRY then
      Exit;
    Result := ProgramFree;
  end;
end;

{ ---- Setup ---- }

{ A portable copy keeps its settings beside itself, and so would a program installed over it. }
function NextButtonClick(CurPageID: Integer): Boolean;
begin
  Result := True;
  if (CurPageID = wpSelectDir) and FileExists(AddBackslash(WizardDirValue) + 'mistercleaner.portable') then
  begin
    SuppressibleMsgBox('This folder holds a portable copy of Mister Cleaner. Please choose another folder; ' +
      'the portable copy stays as it is.', mbError, MB_OK, IDOK);
    Result := False;
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if not ProgramClosed(WizardSilent) then
    Result := 'Mister Cleaner is still open, so nothing was changed. Close it, then start this setup again.';
end;

{ ---- Uninstall ---- }

var
  { What was there when the uninstaller looked, and whether the person wants it gone. }
  Kept: Integer;
  RemoveKept: Boolean;

{ Kept has this flag of the answer; the flags are single bits. }
function Has(Answer, Flag: Integer): Boolean;
begin
  Result := (Answer and Flag) = Flag;
end;

{ Runs the program's remover (What: look, account or computer) and gives its answer; 0 for none. The
  computer's part needs administrator rights: Windows asks for them when the uninstaller has none. }
function AskProgram(What: String): Integer;
var
  Started: Boolean;
begin
  if (What = 'computer') and not IsAdmin then
    Started := ShellExec('runas', ProgramFile, '--remove-kept ' + What, '', SW_HIDE, ewWaitUntilTerminated, Result)
  else
    Started := Exec(ProgramFile, '--remove-kept ' + What, '', SW_HIDE, ewWaitUntilTerminated, Result);
  Log(Format('--remove-kept %s: started %d, code %d', [What, Ord(Started), Result]));
  if not Started or (Result < KeptAnswer) or (Result > KeptAnswer + KeptAccount + KeptComputer + KeptOff) then
    Result := 0;
end;

{ /removekept=1 on the uninstaller's command line: a silent removal takes everything too. Without it a
  silent one keeps what the program saved. }
function ToldToRemoveKept: Boolean;
var
  I: Integer;
begin
  Result := False;
  for I := 1 to ParamCount do
    if CompareText(ParamStr(I), '/removekept=1') = 0 then
      Result := True;
end;

{ Where the things named by the flags are, a line each. }
function Places(Flags: Integer): String;
begin
  Result := '';
  if Has(Flags, KeptAccount) then
    Result := Result + #13#10 + '%APPDATA%\MisterCleaner, %LOCALAPPDATA%\MisterCleaner and %LOCALAPPDATA%\Mister Cleaner Changes';
  if Has(Flags, KeptComputer) then
    Result := Result + #13#10 + '%ProgramData%\Mister Cleaner-... and the registry key HKEY_LOCAL_MACHINE\SOFTWARE\Mister Cleaner';
end;

function InitializeUninstall: Boolean;
begin
  Result := ProgramClosed(UninstallSilent);
  if not Result then
    Log('Mister Cleaner is still open: nothing was removed');
end;

procedure AskAboutKept;
var
  Text: String;
begin
  Kept := AskProgram('look');
  RemoveKept := False;
  { The program can't be started, so it can't remove anything either: what is there by its usual place. }
  if Kept = 0 then
  begin
    Kept := KeptOff;
    if DirExists(ExpandConstant('{userappdata}\MisterCleaner')) then
      Kept := Kept or KeptAccount;
    if RegKeyExists(HKLM, 'SOFTWARE\Mister Cleaner') then
      Kept := Kept or KeptComputer;
  end;
  if Has(Kept, KeptOff) or not (Has(Kept, KeptAccount) or Has(Kept, KeptComputer)) then
    Exit;
  if UninstallSilent then
  begin
    RemoveKept := ToldToRemoveKept;
    Exit;
  end;
  { (No line here may start with a hash sign: the preprocessor would take it for its own.) }
  Text := 'Do you also want to delete what Mister Cleaner saved on this PC: its settings, reports, backups and undo data?' + #13#10#13#10 +
    'You may still need the backups and undo data to bring back something it cleaned or changed. ' +
    'Once they are deleted, that is no longer possible.' + #13#10#13#10 +
    'Choose No to keep them. A later installation finds them again.';
  if IsAdminInstallMode then
    Text := Text + #13#10#13#10 + 'Yes deletes the settings of the account that removes Mister Cleaner. Those of other accounts on this PC stay.';
  if Has(Kept, KeptComputer) and not IsAdmin then
    Text := Text + #13#10#13#10 + 'If you choose Yes, Windows asks for administrator rights, because a part of it was saved as administrator.';
  RemoveKept := MsgBox(Text, mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES;
end;

{ While the program is still there: it does the removing. Kept is then what is left. }
procedure RemoveWhatWasKept;
var
  Answer, Left: Integer;
begin
  Left := 0;
  if Has(Kept, KeptAccount) then
  begin
    Answer := AskProgram('account');
    if (Answer = 0) or Has(Answer, KeptAccount) then
      Left := Left or KeptAccount;
  end;
  if Has(Kept, KeptComputer) then
  begin
    Answer := AskProgram('computer');
    if (Answer = 0) or Has(Answer, KeptComputer) then
      Left := Left or KeptComputer;
  end;
  Kept := Left;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Why: String;
begin
  if CurUninstallStep = usUninstall then
  begin
    AskAboutKept;
    if RemoveKept then
      RemoveWhatWasKept;
  end;
  if (CurUninstallStep = usDone) and (Places(Kept) <> '') then
  begin
    Log('Left:' + Places(Kept));
    if UninstallSilent or not (RemoveKept or Has(Kept, KeptOff)) then
      Exit;
    if RemoveKept then
      Why := 'Some of what Mister Cleaner saved is still there: it was in use, Windows didn''t allow it, or another program could have changed it.'
    else
      Why := 'What Mister Cleaner saved on this PC is still there: this uninstaller can''t delete it. It does no harm if it stays.';
    MsgBox(Why + ' You can delete it yourself:' + #13#10 + Places(Kept), mbInformation, MB_OK);
  end;
end;
