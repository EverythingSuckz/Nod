; Built by scripts\installer.ps1, which gives AppVersion, Arch, Programs and Runtime.

[Setup]
AppId={{8CF83A6D-6D0B-44DC-85AC-D23A1E065F70}
AppName=Nod
AppVersion={#AppVersion}
AppVerName=Nod
AppPublisher=Wrench
VersionInfoVersion={#AppVersion}
PrivilegesRequired=lowest
MinVersion=10.0.22000
#if Arch == "arm64"
ArchitecturesAllowed=arm64
#else
ArchitecturesAllowed=x64compatible
#endif
DefaultDirName={localappdata}\Programs\Nod
DisableDirPage=auto
DisableProgramGroupPage=yes
DisableReadyPage=yes
DisableFinishedPage=yes
CloseApplications=no
SetupIconFile=..\crates\nod-app\assets\nod.ico
UninstallDisplayIcon={app}\nod.exe
WizardStyle=modern dynamic windows11
WizardSmallImageFile=logo.png
WizardSmallImageFileDynamicDark=logo.png
#if Ver >= EncodeVer(6, 7, 0)
WizardBackColor=#f3f3f3
WizardBackColorDynamicDark=#202020
WizardSmallImageBackColorDynamicDark=#202020
#endif
Compression=lzma2/ultra64
SolidCompression=yes
OutputBaseFilename=Nod-windows-{#Arch}-setup

[Files]
Source: "{#Programs}\nod.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Programs}\nod-sign.exe"; DestDir: "{app}"; Flags: ignoreversion
; Both programs need this, and a new Windows does not have it.
Source: "{#Runtime}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE-*"; DestDir: "{app}\licences"; Flags: ignoreversion
Source: "NOTICES.txt"; DestDir: "{app}\licences"; Flags: ignoreversion
Source: "..\crates\nod-app\assets\icons\LICENSE-*"; DestDir: "{app}\licences"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\Nod"; Filename: "{app}\nod.exe"
Name: "{userdesktop}\Nod"; Filename: "{app}\nod.exe"; Check: WantsDesktop

[Run]
; Through a hidden console. Started by itself, Nod would first flash one of its own.
Filename: "{cmd}"; Parameters: "/d /c start """" /b ""{app}\nod.exe"""; Flags: nowait runhidden skipifsilent
Filename: "{cmd}"; Parameters: "/d /c start """" /b ""{app}\nod.exe"""; Flags: nowait runhidden skipifnotsilent; Check: Reopen

[Code]
var
  Title, Folder: TNewStaticText;
  Desktop: TNewCheckBox;
  Track, Bar: TBitmapImage;

function WantsDesktop: Boolean;
begin
  Result := Desktop.Checked;
end;

// Nod's own update asks for this.
function Reopen: Boolean;
begin
  Result := ExpandConstant('{param:reopen|no}') = 'yes';
end;

procedure SetTitle(Text: String);
begin
  Title.Caption := Text;
  Title.Left := (WizardForm.ClientWidth - Title.Width) div 2;
end;

// The folder as text in the middle, with the pencil after it.
procedure ShowFolder(Sender: TObject);
var
  Pencil: TNewButton;
begin
  Pencil := WizardForm.DirBrowseButton;
  Folder.Caption := MinimizePathName(WizardForm.DirEdit.Text, Folder.Font, WizardForm.NextButton.Width - Pencil.Width);
  Folder.Left := (WizardForm.ClientWidth - Folder.Width) div 2;
  if Pencil.Visible then
    Folder.Left := Folder.Left - (Pencil.Width + ScaleX(6)) div 2;
  Pencil.Left := Folder.Left + Folder.Width + ScaleX(6);
  Pencil.Top := Folder.Top + (Folder.Height - Pencil.Height) div 2;
end;

function AddBar(Color: TColor): TBitmapImage;
begin
  Result := TBitmapImage.Create(WizardForm);
  Result.Parent := WizardForm;
  Result.BackColor := Color;
  Result.Visible := False;
  Result.SetBounds(ScaleX(80), ScaleY(196), WizardForm.ClientWidth - ScaleX(160), ScaleY(4));
end;

// One window in place of the wizard's pages. Its buttons are the wizard's own.
procedure InitializeWizard;
var
  Logo: TBitmapImage;
  Edge, Inner: Integer;
begin
  WizardForm.OuterNotebook.Visible := False;
  WizardForm.Bevel.Visible := False;
  WizardForm.ClientWidth := ScaleX(420);
  WizardForm.ClientHeight := ScaleY(284);
  Edge := ScaleX(32);
  Inner := WizardForm.ClientWidth - 2 * Edge;

  Logo := WizardForm.WizardSmallBitmapImage;
  Logo.Parent := WizardForm;
  Logo.SetBounds((WizardForm.ClientWidth - ScaleX(64)) div 2, ScaleY(28), ScaleX(64), ScaleX(64));

  Title := TNewStaticText.Create(WizardForm);
  Title.Parent := WizardForm;
  Title.Font.Name := 'Segoe UI Semibold';
  Title.Font.Size := 14;
  Title.Top := ScaleY(104);

  Folder := TNewStaticText.Create(WizardForm);
  Folder.Parent := WizardForm;
  Folder.Top := ScaleY(142);
  Folder.StyleElements := [seClient, seBorder];
  WizardForm.DirEdit.OnChange := @ShowFolder;

  // Windows 11 has this font, and in it this letter is a pencil.
  WizardForm.DirBrowseButton.Parent := WizardForm;
  WizardForm.DirBrowseButton.Font.Name := 'Segoe Fluent Icons';
  WizardForm.DirBrowseButton.Caption := #$E70F;
  WizardForm.DirBrowseButton.Hint := 'Change the folder';
  WizardForm.DirBrowseButton.ShowHint := True;
  WizardForm.DirBrowseButton.Width := ScaleX(26);
  WizardForm.DirBrowseButton.Height := ScaleY(26);

  Desktop := TNewCheckBox.Create(WizardForm);
  Desktop.Parent := WizardForm;
  Desktop.Caption := 'Add a desktop shortcut';
  Desktop.SetBounds(Edge, ScaleY(190), Inner, ScaleY(20));

  WizardForm.NextButton.SetBounds(Edge, ScaleY(222), Inner, ScaleY(32));

  if IsDarkInstallMode then
  begin
    Folder.Font.Color := $C5C5C5;
    Track := AddBar($454545);
    Bar := AddBar($FF9A8B);
  end
  else
  begin
    Folder.Font.Color := $5D5D5D;
    Track := AddBar($D0D0D0);
    Bar := AddBar($E6614F);
  end;
end;

// An update keeps its folder, so Setup skips to the ready page.
procedure CurPageChanged(CurPageID: Integer);
var
  Choosing, Installing: Boolean;
begin
  Choosing := CurPageID = wpSelectDir;
  Installing := (CurPageID = wpPreparing) or (CurPageID = wpInstalling);

  Folder.Visible := not Installing;
  WizardForm.DirBrowseButton.Visible := Choosing;
  Desktop.Visible := Choosing;
  Track.Visible := Installing;
  Bar.Visible := Installing;
  WizardForm.CancelButton.Visible := False;
  WizardForm.NextButton.Visible := not Installing;

  if Installing then
  begin
    SetTitle('Installing Nod');
    Bar.Width := 0;
    Exit;
  end;
  if CurPageID = wpReady then
  begin
    SetTitle('Update Nod');
    WizardForm.NextButton.Caption := 'Update';
  end
  else
  begin
    SetTitle('Install Nod');
    WizardForm.NextButton.Caption := 'Install';
  end;
  ShowFolder(nil);
  WizardForm.ActiveControl := WizardForm.NextButton;
end;

procedure CurInstallProgressChanged(CurProgress, MaxProgress: Integer);
begin
  if MaxProgress > 0 then
    Bar.Width := Round(1.0 * Track.Width * CurProgress / MaxProgress);
end;

// Another copy of Nod may run from another folder. That one is left alone.
function StopPrograms: Integer;
var
  Locator, Service, Found, One: Variant;
  I: Integer;
begin
  Result := 0;
  Locator := CreateOleObject('WbemScripting.SWbemLocator');
  Service := Locator.ConnectServer('.', 'root\cimv2');
  Found := Service.ExecQuery('SELECT * FROM Win32_Process WHERE Name = "nod.exe" OR Name = "nod-sign.exe"');
  for I := 0 to Found.Count - 1 do
  begin
    One := Found.ItemIndex(I);
    if not VarIsNull(One.ExecutablePath) then
      if CompareText(ExtractFileDir(One.ExecutablePath), ExpandConstant('{app}')) = 0 then
      begin
        One.Terminate;
        Result := Result + 1;
      end;
  end;
end;

procedure CloseNod;
var
  I: Integer;
begin
  try
    for I := 1 to 25 do
    begin
      if StopPrograms = 0 then
        Exit;
      Sleep(200);
    end;
  except
    // Setup then finds a program in use by itself, and asks.
    Log('Closing Nod failed: ' + GetExceptionMessage);
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  CloseNod;
  Result := '';
end;

// Says what went wrong, or nothing when git's settings are back as they were.
function PutGitBack: String;
var
  Nod: String;
  Code: Integer;
  Output: TExecOutput;
begin
  Result := '';
  Nod := ExpandConstant('{app}\nod.exe');
  if not FileExists(Nod) then
  begin
    Result := 'nod.exe is missing. Installing Nod again brings it back.';
    Exit;
  end;
  try
    if not ExecAndCaptureOutput(Nod, 'uninstall', '', SW_SHOWNORMAL, ewWaitUntilTerminated, Code, Output) then
      Result := SysErrorMessage(Code)
    else if Code <> 0 then
    begin
      Result := StringJoin(#13#10, Output.StdErr);
      if Result = '' then
        Result := Format('nod uninstall ended with code %d.', [Code]);
    end;
  except
    Result := GetExceptionMessage;
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Problem: String;
begin
  if CurUninstallStep <> usUninstall then
    Exit;
  Problem := PutGitBack;
  if Problem <> '' then
  begin
    Log('Git was not put back: ' + Problem);
    if SuppressibleMsgBox('Git''s settings could not be put back:' + #13#10#13#10 + Problem + #13#10#13#10 +
      'If git still uses Nod, every commit will fail once Nod is gone. Remove Nod anyway?',
      mbError, MB_YESNO or MB_DEFBUTTON2, IDNO) <> IDYES then
      Abort;
  end;
  CloseNod;
end;
