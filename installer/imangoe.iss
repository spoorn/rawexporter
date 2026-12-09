; imangoe's installer, made with Inno Setup 7: `just installer` makes it, and `just local-deploy`
; makes it and opens it. It installs for the user alone, in their Programs folder, without asking
; for an administrator, and installs over an earlier install as an update, keeping its choices.
;
; The release build has to be there: cargo build -p imangoe --release, and LaMa's model, which a
; Remove can fill with: just models. ISCC may be given the commit it was built from, as `git
; describe` says it, with /DAppBuild=..., which the version Installed apps shows ends with.

#define AppExe AddBackslash(SourcePath) + "..\target\release\imangoe.exe"
#if !FileExists(AppExe)
  #error The release build isn't there: cargo build -p imangoe --release
#endif
#define LamaModel AddBackslash(SourcePath) + "..\models\lama_fp16.onnx"
#if !FileExists(LamaModel)
  #error LaMa's model isn't in models: just models
#endif
; The version as Windows reads it, four numbers, and as Cargo has it, as 0.1.0.
#define AppNumbers GetVersionNumbersString(AppExe)
#define AppSemver GetStringFileInfo(AppExe, "ProductVersion")
#ifdef AppBuild
  #define AppShownVersion AppSemver + "+" + AppBuild
#else
  #define AppShownVersion AppSemver
#endif
; The ID Windows groups the app's windows by on the taskbar, and pins it by, which release builds
; give themselves (APP_ID in crates/app/src/main.rs): their shortcuts and file types have it too.
#define AppUserModelId "Spoorn.Imangoe"
#define AppIcon "{app}\imangoe.exe,0"
; The last page's tick that has the app ask to be pinned, which [Code] finds by it.
#define PinTickCaption "Pin imangoe to the taskbar"

[Setup]
; Never changed: it's what makes an install over an earlier one an update. Installed apps keeps the
; app under it, as {886B7AA0-...}_is1.
AppId={{886B7AA0-0F5F-4B09-A693-0DE1F48E6C41}
AppName=imangoe
AppVersion={#AppShownVersion}
AppPublisher=spoorn
VersionInfoVersion={#AppNumbers}
UninstallDisplayName=imangoe
UninstallDisplayIcon={app}\imangoe.exe
; For the user alone: %LOCALAPPDATA%\Programs\imangoe, its shortcuts and its own registry.
PrivilegesRequired=lowest
DefaultDirName={autopf}\imangoe
; The folder is asked for the first time only, and the shortcut goes in Start's list, in no folder.
DisableDirPage=auto
DisableProgramGroupPage=yes
UsePreviousTasks=yes
; The options page installs: no page sums them up first.
DisableReadyPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
; Light or dark as Windows is, with the app's icon in the top corner of its pages and down the left
; of its last one, at the size nearest the wizard's. The icon's pictures are transparent around it,
; on the wizard's own color, so the dark wizard takes them too, which would otherwise show its own.
WizardStyle=modern dynamic
WizardSmallImageFile=..\crates\app\resources\setup\wizard-small-*.png
WizardSmallImageFileDynamicDark=..\crates\app\resources\setup\wizard-small-*.png
WizardImageFile=..\crates\app\resources\setup\wizard-large-*.png
WizardImageFileDynamicDark=..\crates\app\resources\setup\wizard-large-*.png
SetupIconFile=..\crates\app\resources\imangoe.ico
; imangoe open as the setup is opened by hand: Windows' page asks to close it first.
CloseApplications=yes
; Explorer takes in Open with and Browse with imangoe at once.
ChangesAssociations=yes
OutputDir=..\target\installer
OutputBaseFilename=imangoe-setup

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "openwith"; Description: "Add imangoe to Open with for ARW, HIF, HEIF, HEIC, JPEG and PNG photos"; GroupDescription: "Explorer:"
Name: "browsewith"; Description: "Add Browse with imangoe to folders and drives"; GroupDescription: "Explorer:"

[Files]
; Replaced whatever its version: every build of 0.1.0 is 0.1.0.0, which Setup would otherwise skip
; as the one there.
Source: "{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion
; LaMa's model, 106 MB, in models beside the app, where it looks for it (lama_model in
; crates/app/src/system.rs), and its licence beside it. Uninstalling removes them with the app.
Source: "{#LamaModel}"; DestDir: "{app}\models"; Flags: ignoreversion
Source: "lama-license.txt"; DestDir: "{app}\models"; Flags: ignoreversion

[InstallDelete]
; The desktop shortcut an earlier install made, unticked now. One of that name the user made, as
; for a build of their own, stays.
Type: files; Name: "{autodesktop}\imangoe.lnk"; Tasks: not desktopicon; Check: HadDesktopIcon

[Icons]
; Started in the profile folder: a relative path typed in the path bar is from where the app was
; started.
Name: "{autoprograms}\imangoe"; Filename: "{app}\imangoe.exe"; WorkingDir: "{%USERPROFILE}"; Comment: "Browse, view and edit your photos"; AppUserModelID: "{#AppUserModelId}"
Name: "{autodesktop}\imangoe"; Filename: "{app}\imangoe.exe"; WorkingDir: "{%USERPROFILE}"; Comment: "Browse, view and edit your photos"; AppUserModelID: "{#AppUserModelId}"; Tasks: desktopicon

[Registry]
; Win+R and `start imangoe` find it.
Root: HKA; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\imangoe.exe"; ValueType: string; ValueName: ""; ValueData: "{app}\imangoe.exe"; Flags: uninsdeletekey

; Open with: the app, which offers itself for the photos' extensions alone, a file type of its own
; for each format, which opens a photo in the viewer, and each extension's list of file types that
; can open it. Settings > Default apps lists the app with them, but makes it the default only if
; the user says so: the setup never does. Each opens one photo at a time, so Enter on a selection
; of photos opens no window for each.
Root: HKA; Subkey: "Software\Classes\Applications\imangoe.exe"; ValueType: string; ValueName: "FriendlyAppName"; ValueData: "imangoe"; Flags: uninsdeletekey; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\Applications\imangoe.exe\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{#AppIcon}"; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\Applications\imangoe.exe\shell\open"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Single"; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\Applications\imangoe.exe\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\imangoe.exe"" ""%1"""; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\Applications\imangoe.exe\SupportedTypes"; ValueType: string; ValueName: ".arw"; ValueData: ""; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\Applications\imangoe.exe\SupportedTypes"; ValueType: string; ValueName: ".hif"; ValueData: ""; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\Applications\imangoe.exe\SupportedTypes"; ValueType: string; ValueName: ".heif"; ValueData: ""; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\Applications\imangoe.exe\SupportedTypes"; ValueType: string; ValueName: ".heic"; ValueData: ""; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\Applications\imangoe.exe\SupportedTypes"; ValueType: string; ValueName: ".jpg"; ValueData: ""; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\Applications\imangoe.exe\SupportedTypes"; ValueType: string; ValueName: ".jpeg"; ValueData: ""; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\Applications\imangoe.exe\SupportedTypes"; ValueType: string; ValueName: ".png"; ValueData: ""; Tasks: openwith

Root: HKA; Subkey: "Software\Classes\imangoe.arw"; ValueType: string; ValueName: ""; ValueData: "ARW raw photo"; Flags: uninsdeletekey; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\imangoe.arw"; ValueType: string; ValueName: "AppUserModelID"; ValueData: "{#AppUserModelId}"; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\imangoe.arw\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{#AppIcon}"; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\imangoe.arw\shell\open"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Single"; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\imangoe.arw\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\imangoe.exe"" ""%1"""; Tasks: openwith

Root: HKA; Subkey: "Software\Classes\imangoe.heif"; ValueType: string; ValueName: ""; ValueData: "HEIF photo"; Flags: uninsdeletekey; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\imangoe.heif"; ValueType: string; ValueName: "AppUserModelID"; ValueData: "{#AppUserModelId}"; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\imangoe.heif\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{#AppIcon}"; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\imangoe.heif\shell\open"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Single"; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\imangoe.heif\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\imangoe.exe"" ""%1"""; Tasks: openwith

Root: HKA; Subkey: "Software\Classes\imangoe.jpeg"; ValueType: string; ValueName: ""; ValueData: "JPEG photo"; Flags: uninsdeletekey; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\imangoe.jpeg"; ValueType: string; ValueName: "AppUserModelID"; ValueData: "{#AppUserModelId}"; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\imangoe.jpeg\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{#AppIcon}"; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\imangoe.jpeg\shell\open"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Single"; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\imangoe.jpeg\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\imangoe.exe"" ""%1"""; Tasks: openwith

Root: HKA; Subkey: "Software\Classes\imangoe.png"; ValueType: string; ValueName: ""; ValueData: "PNG image"; Flags: uninsdeletekey; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\imangoe.png"; ValueType: string; ValueName: "AppUserModelID"; ValueData: "{#AppUserModelId}"; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\imangoe.png\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{#AppIcon}"; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\imangoe.png\shell\open"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Single"; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\imangoe.png\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\imangoe.exe"" ""%1"""; Tasks: openwith

; Each extension's key and list of file types, which other apps share: only the app's own entry
; goes on uninstall, and the keys only if that leaves them empty.
Root: HKA; Subkey: "Software\Classes\.arw"; Flags: uninsdeletekeyifempty; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\.arw\OpenWithProgids"; ValueType: string; ValueName: "imangoe.arw"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\.hif"; Flags: uninsdeletekeyifempty; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\.hif\OpenWithProgids"; ValueType: string; ValueName: "imangoe.heif"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\.heif"; Flags: uninsdeletekeyifempty; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\.heif\OpenWithProgids"; ValueType: string; ValueName: "imangoe.heif"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\.heic"; Flags: uninsdeletekeyifempty; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\.heic\OpenWithProgids"; ValueType: string; ValueName: "imangoe.heif"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\.jpg"; Flags: uninsdeletekeyifempty; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\.jpg\OpenWithProgids"; ValueType: string; ValueName: "imangoe.jpeg"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\.jpeg"; Flags: uninsdeletekeyifempty; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\.jpeg\OpenWithProgids"; ValueType: string; ValueName: "imangoe.jpeg"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\.png"; Flags: uninsdeletekeyifempty; Tasks: openwith
Root: HKA; Subkey: "Software\Classes\.png\OpenWithProgids"; ValueType: string; ValueName: "imangoe.png"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty; Tasks: openwith

; What Settings > Default apps lists for the app.
Root: HKA; Subkey: "Software\imangoe"; Flags: uninsdeletekeyifempty; Tasks: openwith
Root: HKA; Subkey: "Software\imangoe\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "imangoe"; Flags: uninsdeletekey; Tasks: openwith
Root: HKA; Subkey: "Software\imangoe\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Browse, view and edit photos: Sony's ARW and HIF beside JPEG and PNG"; Tasks: openwith
Root: HKA; Subkey: "Software\imangoe\Capabilities"; ValueType: string; ValueName: "ApplicationIcon"; ValueData: "{#AppIcon}"; Tasks: openwith
Root: HKA; Subkey: "Software\imangoe\Capabilities\FileAssociations"; ValueType: string; ValueName: ".arw"; ValueData: "imangoe.arw"; Tasks: openwith
Root: HKA; Subkey: "Software\imangoe\Capabilities\FileAssociations"; ValueType: string; ValueName: ".hif"; ValueData: "imangoe.heif"; Tasks: openwith
Root: HKA; Subkey: "Software\imangoe\Capabilities\FileAssociations"; ValueType: string; ValueName: ".heif"; ValueData: "imangoe.heif"; Tasks: openwith
Root: HKA; Subkey: "Software\imangoe\Capabilities\FileAssociations"; ValueType: string; ValueName: ".heic"; ValueData: "imangoe.heif"; Tasks: openwith
Root: HKA; Subkey: "Software\imangoe\Capabilities\FileAssociations"; ValueType: string; ValueName: ".jpg"; ValueData: "imangoe.jpeg"; Tasks: openwith
Root: HKA; Subkey: "Software\imangoe\Capabilities\FileAssociations"; ValueType: string; ValueName: ".jpeg"; ValueData: "imangoe.jpeg"; Tasks: openwith
Root: HKA; Subkey: "Software\imangoe\Capabilities\FileAssociations"; ValueType: string; ValueName: ".png"; ValueData: "imangoe.png"; Tasks: openwith
Root: HKA; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "imangoe"; ValueData: "Software\imangoe\Capabilities"; Flags: uninsdeletevalue; Tasks: openwith

; Open with unticked in an install over one that had it: what that one added goes.
Root: HKA; Subkey: "Software\Classes\Applications\imangoe.exe"; Flags: deletekey; Tasks: not openwith
Root: HKA; Subkey: "Software\Classes\imangoe.arw"; Flags: deletekey; Tasks: not openwith
Root: HKA; Subkey: "Software\Classes\imangoe.heif"; Flags: deletekey; Tasks: not openwith
Root: HKA; Subkey: "Software\Classes\imangoe.jpeg"; Flags: deletekey; Tasks: not openwith
Root: HKA; Subkey: "Software\Classes\imangoe.png"; Flags: deletekey; Tasks: not openwith
Root: HKA; Subkey: "Software\Classes\.arw\OpenWithProgids"; ValueName: "imangoe.arw"; Flags: deletevalue; Tasks: not openwith
Root: HKA; Subkey: "Software\Classes\.hif\OpenWithProgids"; ValueName: "imangoe.heif"; Flags: deletevalue; Tasks: not openwith
Root: HKA; Subkey: "Software\Classes\.heif\OpenWithProgids"; ValueName: "imangoe.heif"; Flags: deletevalue; Tasks: not openwith
Root: HKA; Subkey: "Software\Classes\.heic\OpenWithProgids"; ValueName: "imangoe.heif"; Flags: deletevalue; Tasks: not openwith
Root: HKA; Subkey: "Software\Classes\.jpg\OpenWithProgids"; ValueName: "imangoe.jpeg"; Flags: deletevalue; Tasks: not openwith
Root: HKA; Subkey: "Software\Classes\.jpeg\OpenWithProgids"; ValueName: "imangoe.jpeg"; Flags: deletevalue; Tasks: not openwith
Root: HKA; Subkey: "Software\Classes\.png\OpenWithProgids"; ValueName: "imangoe.png"; Flags: deletevalue; Tasks: not openwith
Root: HKA; Subkey: "Software\imangoe\Capabilities"; Flags: deletekey; Tasks: not openwith
Root: HKA; Subkey: "Software\RegisteredApplications"; ValueName: "imangoe"; Flags: deletevalue; Tasks: not openwith

; Browse with imangoe, on a folder, in a folder's empty space, and on a drive, as a card is. On
; Windows 11 it's under Show more options.
Root: HKA; Subkey: "Software\Classes\Directory\shell\imangoe"; ValueType: string; ValueName: ""; ValueData: "Browse with imangoe"; Flags: uninsdeletekey; Tasks: browsewith
Root: HKA; Subkey: "Software\Classes\Directory\shell\imangoe"; ValueType: string; ValueName: "Icon"; ValueData: "{#AppIcon}"; Tasks: browsewith
Root: HKA; Subkey: "Software\Classes\Directory\shell\imangoe"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Single"; Tasks: browsewith
Root: HKA; Subkey: "Software\Classes\Directory\shell\imangoe\command"; ValueType: string; ValueName: ""; ValueData: """{app}\imangoe.exe"" ""%1"""; Tasks: browsewith
Root: HKA; Subkey: "Software\Classes\Directory\Background\shell\imangoe"; ValueType: string; ValueName: ""; ValueData: "Browse with imangoe"; Flags: uninsdeletekey; Tasks: browsewith
Root: HKA; Subkey: "Software\Classes\Directory\Background\shell\imangoe"; ValueType: string; ValueName: "Icon"; ValueData: "{#AppIcon}"; Tasks: browsewith
Root: HKA; Subkey: "Software\Classes\Directory\Background\shell\imangoe\command"; ValueType: string; ValueName: ""; ValueData: """{app}\imangoe.exe"" ""%V"""; Tasks: browsewith
Root: HKA; Subkey: "Software\Classes\Drive\shell\imangoe"; ValueType: string; ValueName: ""; ValueData: "Browse with imangoe"; Flags: uninsdeletekey; Tasks: browsewith
Root: HKA; Subkey: "Software\Classes\Drive\shell\imangoe"; ValueType: string; ValueName: "Icon"; ValueData: "{#AppIcon}"; Tasks: browsewith
Root: HKA; Subkey: "Software\Classes\Drive\shell\imangoe"; ValueType: string; ValueName: "MultiSelectModel"; ValueData: "Single"; Tasks: browsewith
Root: HKA; Subkey: "Software\Classes\Drive\shell\imangoe\command"; ValueType: string; ValueName: ""; ValueData: """{app}\imangoe.exe"" ""%1"""; Tasks: browsewith

; Browse with imangoe unticked in an install over one that had it.
Root: HKA; Subkey: "Software\Classes\Directory\shell\imangoe"; Flags: deletekey; Tasks: not browsewith
Root: HKA; Subkey: "Software\Classes\Directory\Background\shell\imangoe"; Flags: deletekey; Tasks: not browsewith
Root: HKA; Subkey: "Software\Classes\Drive\shell\imangoe"; Flags: deletekey; Tasks: not browsewith

[Run]
; The last page's ticks, run in this order once Finish is clicked.
;
; Launch: through Explorer, from the Start menu shortcut, as a click in Start would: explorer.exe
; hands the shortcut to Explorer's own process for it, which COM starts (explorer.exe /factory,...),
; so that starts the app rather than Setup. The app then takes on neither Setup's RedirectionGuard,
; which would keep it from folders reached through links, nor, for a setup opened from WSL, WSL's
; job, which would end it as WSL shuts down.
Filename: "{win}\explorer.exe"; Parameters: """{autoprograms}\imangoe.lnk"""; Description: "{cm:LaunchProgram,imangoe}"; Flags: postinstall nowait skipifsilent; BeforeInstall: BeforeLaunch
; Pin to the taskbar: Windows takes the request to pin the app from the app alone, its window in
; front, and then asks the user itself. So this leaves the app a note, which it takes as it starts,
; now or the next time, and the app asks Windows once Windows takes the request. Only where Windows
; takes one from a desktop app. A tick on the last page needs something to run: cmd.exe, hidden,
; which does nothing.
Filename: "{cmd}"; Parameters: "/d /c exit"; Description: "{#PinTickCaption}"; Flags: postinstall runhidden skipifsilent; BeforeInstall: LeavePinNote; Check: WindowsTakesPinRequests

[UninstallDelete]
; The thumbnails kept on disk, and the note to pin the app if it was never started to take it; the
; JPEGs Copy as JPEG left to paste go in [Code]. The settings and My looks, in %APPDATA%\imangoe,
; stay for an install to come.
Type: filesandordirs; Name: "{localappdata}\imangoe\thumbnails"
Type: files; Name: "{localappdata}\imangoe\pin-to-taskbar"
Type: dirifempty; Name: "{localappdata}\imangoe"

[Code]
var
  { Whether the note to pin the app is left, as both ticks leave it, the first before the app is
    launched. }
  PinNoteLeft: Boolean;

{ Lets any program take the front until the user's next key or click, -1 being ASFW_ANY: the app,
  which Explorer starts, then comes to the front as the wizard closes, rather than flashing in the
  taskbar. }
function AllowSetForegroundWindow(ProcessId: Integer): Boolean;
  external 'AllowSetForegroundWindow@user32.dll stdcall';

{ Whether this Windows takes a desktop app's request to pin itself to the taskbar, as the app
  finds out (crates/core/src/taskbar/windows.rs): builds before 26100 don't, nor those that want a
  token from Microsoft for it, as its limited access feature's value says, which builds before
  26100.7705 and 26200.7705 did. }
function WindowsTakesPinRequests: Boolean;
var
  Version: TWindowsVersion;
  TokenRequired: Cardinal;
begin
  GetWindowsVersionEx(Version);
  Result := Version.Build >= 26100;
  if Result and RegQueryDWordValue(HKLM64,
    'SOFTWARE\Microsoft\Windows\CurrentVersion\AppModel\LimitedAccessFeatures\com.microsoft.windows.taskbar.pin',
    '4096B239A7295B635C090E647E867B5707DA6AB6CB78340B01FE4E0C8F4953D4', TokenRequired) then
    Result := TokenRequired = 0;
end;

{ The place of the tick to pin the app among the last page's, or -1 where there's none. }
function PinTick: Integer;
var
  I: Integer;
begin
  Result := -1;
  for I := 0 to WizardForm.RunList.Items.Count - 1 do
    if WizardForm.RunList.ItemCaption[I] = '{#PinTickCaption}' then
      Result := I;
end;

{ The note the app takes as it starts: %LOCALAPPDATA%\imangoe\pin-to-taskbar, an empty file, where
  the app keeps its thumbnails (pin_note in crates/app/src/launch.rs). Left once. }
procedure LeavePinNote;
var
  Folder: String;
begin
  if PinNoteLeft then
    Exit;
  PinNoteLeft := True;
  Folder := ExpandConstant('{localappdata}\imangoe');
  if not ForceDirectories(Folder) or not SaveStringToFile(Folder + '\pin-to-taskbar', '', False) then
    Log('Couldn''t leave the note to pin imangoe to the taskbar in ' + Folder);
end;

{ Before the app is launched: the note to pin it, with that ticked too, so it's there as the app
  starts, and the front for the app. }
procedure BeforeLaunch;
var
  Tick: Integer;
begin
  Tick := PinTick;
  if (Tick >= 0) and WizardForm.RunList.Checked[Tick] then
    LeavePinNote;
  AllowSetForegroundWindow(-1);
end;

{ Whether the install this one goes over made the desktop shortcut: its options as ticked, which
  Inno keeps with the app under Installed apps. }
function HadDesktopIcon: Boolean;
var
  Tasks: String;
begin
  Result := RegQueryStringValue(HKA, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\' +
    ExpandConstant('{#SetupSetting("AppId")}') + '_is1', 'Inno Setup: Selected Tasks', Tasks) and
    (Pos(',desktopicon,', ',' + Lowercase(Tasks) + ',') > 0);
end;

{ Once the app is uninstalled, the JPEGs Copy as JPEG left to paste go: the app keeps them in the
  temporary folder Windows names, as both find it, in imangoe\clipboard (temp_folder in
  crates/core/src/clipboard.rs). Then imangoe there goes too, but only if that leaves it empty. }
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Folder: String;
begin
  if CurUninstallStep = usPostUninstall then begin
    Folder := GetTempDir + 'imangoe';
    DelTree(Folder + '\clipboard', True, True, True);
    RemoveDir(Folder);
  end;
end;

procedure CurPageChanged(CurPageID: Integer);
var
  Tick: Integer;
begin
  { Pin to the taskbar is ticked for a first install alone. Over an earlier one, the user has
    pinned the app or chosen not to, and Help > Pin to Taskbar asks any time. }
  if (CurPageID = wpFinished) and (WizardForm.PrevAppDir <> '') then begin
    Tick := PinTick;
    if Tick >= 0 then
      WizardForm.RunList.Checked[Tick] := False;
  end;
end;
