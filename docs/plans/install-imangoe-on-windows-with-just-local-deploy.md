# Install imangoe on Windows, with `just local-deploy`

A proper per-user Windows install of imangoe, made with Inno Setup 7, and a `just local-deploy` recipe that builds the working tree's release exe and opens the setup to install it over the existing install. Along with it: Explorer's Open with for photos and Browse with imangoe for folders and drives, a Pin to Taskbar command in the app, and settings that combine when several imangoe windows are open.

Done: every step below is finished. Where the work differs from the plan, as `just local-deploy` taking the commit from `git rev-parse` rather than `git describe`, AGENTS.md and the README say what was built.

## Steps

- [x] 1. Open a photo or folder passed on the command line
- [x] 2. Merge the settings saved from several windows
- [x] 3. Add Pin to Taskbar
- [x] 4. Draw the setup's pictures with `tools/icon`
- [x] 5. Write the setup, `installer/imangoe.iss`
- [x] 6. Add `just local-deploy` and `just installer`
- [x] 7. Update README, AGENTS.md and TODO.md
- [x] 8. Check it, automated and by hand

## Decisions

- **Installer:** Inno Setup 7 (winget `JRSoftware.InnoSetup.7`, 7.1.1). Not MSI/WiX, which needs the .NET SDK and a new version for every rebuild before an upgrade replaces anything. Not MSIX, which needs signing or Developer Mode, and sends a packaged app's AppData writes to a private folder, away from the settings `just dev` uses.
- **Per-user:** `%LOCALAPPDATA%\Programs\imangoe`, no admin prompt, Installed apps entry under HKCU. Publisher `spoorn`.
- **`just local-deploy` opens the setup's wizard** to install over the existing install; it isn't silent. If an installed copy of imangoe is open, it stops and says so. It never closes the app.
- **Setup options:** desktop shortcut (off), Open with (on), Browse with imangoe (on), and Launch imangoe on the last page (on). No installer can pin to Start on Windows 10 or 11: Start pinning needs package identity, and Microsoft says installers mustn't call the taskbar-pinning API. The app offers Pin to Taskbar instead.
- **Several windows** may be open, each its own process. A window overrides only the settings it changed.
- **The icon is done** (`cac6ae2`): `crates/app/build.rs` puts `resources/imangoe.ico` in the exe as icon 1, which GPUI loads for the window, along with the FileDescription. winresource adds the version from `Cargo.toml`.

## Before starting

Install Inno Setup 7 once. It may ask for admin:

```bash
/mnt/c/Windows/System32/cmd.exe /d /c "winget install --id JRSoftware.InnoSetup.7 --exact --source winget --disable-interactivity"
```

## Facts this plan relies on (checked)

- GPUI (`gpui-pre`'s `windows-manifest` feature) already puts the exe's manifest in: per-monitor DPI, common controls 6, no elevation. The app adds none.
- A drive root passed as `"%1"` reaches the app as `E:"`, because Windows' command-line rules read the `\"` as a quote.
- Explorer runs a command-line verb once per selected file, up to 15. `MultiSelectModel=Single` keeps Enter on a selection from opening a window per photo.
- Inno skips a file whose version equals the installed one, and every local build is 0.1.0.0, so `[Files]` needs `ignoreversion`.
- Inno doesn't remove what an option added once it's unticked on a later install; the script has to.
- Inno 7 turns on RedirectionGuard for Setup, and with `PrivilegesRequired=lowest` the program launched from the last page inherits it (Inno's docs; a fix is promised). That copy of imangoe couldn't go through junctions or symbolic links the user made (error 448).
- Programs started from WSL run in a Windows job with `KILL_ON_JOB_CLOSE` and no breakaway, under `wslhost.exe`. A program they start outlives them, but whatever is left in the job dies when WSL shuts down. An imangoe launched by a setup that `just local-deploy` opened from WSL would be in it.
- Windows' `TaskbarManager` works for unpackaged desktop apps. Builds before 26100.7705 / 26200.7705 (KB5074105) need a Limited Access Feature token; the PC it was checked on ran 25H2, 26200.9711. A request needs the app in front, the UI thread and a Start menu entry. The `windows` crate 0.62.2 has it (feature `UI_Shell`), with `ITaskbarManagerDesktopAppSupportStatics` as the marker for desktop support. `windows-future`'s `IAsyncOperation::when` gives the result on completion.
- `AppSettings::save` (`crates/app/src/settings.rs`) writes the window's whole copy of the settings, so two windows would undo each other's changes, My looks included.
- Rust is 1.97 in WSL and on Windows, so std's `File::lock` (1.89+) is available.

## 1. Open a photo or folder passed on the command line

- New UI-free `crates/app/src/launch.rs`, unit-tested, works out what the first argument names:
  - A folder or drive: the browser opens there.
  - A photo, by the extensions the browser lists (`core::format`): its folder, then the photo in the viewer, through `BrowserState::navigate_to_photo`, as a double-click in the folder tree does (`Browser::open_from_tree`).
  - A missing path, or a file that isn't a photo: imangoe starts as usual, and a notification says why.
  - Relative paths go through `destination::full`. A trailing `"` is the `\` of a drive root.
- `main.rs` reads the first argument (`std::env::args_os`). `Browser::new` takes what to open in place of `AppSettings::start_folder()`.
- Tests: the unit tests, and a UI test in `browser.rs` that starts on a photo and sees the viewer show it.

## 2. Merge the settings saved from several windows

- `AppSettings` keeps the settings as this window last read or wrote them. `save` then:
  - takes a lock on `settings.json.lock` beside the file (`File::lock`)
  - reads the file again
  - applies this window's changes since then
  - writes it through the temporary file, as now
  - keeps this window's own settings as the new starting point
- What counts as this window's changes:
  - A setting this window changed takes its value; the others keep the file's.
  - My looks by id: only those added, changed (for example renamed) or deleted.
  - Move by Format's `destinations` by format; `on_conflict` as one setting.
  - `last_look_id`: the larger of the two.
- A new look (`my_looks::save`) takes its id from the file at that moment, the larger `last_look_id` plus one, so two windows don't give out the same id.
- A window keeps showing its own copy until it restarts; nothing syncs while it's open.
- The 32 `AppSettings::update` and 4 `update_unsaved` calls stay as they are.
- Tests for a UI-free `merged(file, base, mine)`:
  - A look saved in one window survives a folder change in the other.
  - A deleted look stays deleted when the other window saves something else.
  - The same setting changed in both takes the later save.
  - Looks added in both are kept, with distinct ids.
  - A rename stays.
  - Destinations merge per format.
  - Plus two `AppSettings` sharing one temp file.

## 3. Add Pin to Taskbar

- Core: new `crates/core/src/taskbar.rs` and `taskbar/windows.rs`.
  - Core's `windows` dependency gains `UI_Shell`, and `windows-future` (already in the lockfile) if its types have to be named.
  - It says whether desktop apps can use `TaskbarManager`, whether pinning is allowed and whether imangoe is pinned, and it requests the pin.
  - Results arrive on a Windows thread through `when` and reach the UI through `async-channel`, as a drag's end does. On other systems it's unsupported.
- App: `Pin to Taskbar` in the Help menu after Keyboard Shortcuts (the File menu has no entry to spare), with no keys.
  - Available when supported, allowed and not pinned, through `Availability`.
  - Checked at start and whenever the window comes back to the front (`observe_window_activation`, as the clipboard check does), since unpinning happens in the taskbar.
  - The request runs on the UI thread, and a notification says how it went.
- It goes through `System`, as the clipboard and the shell do: a `Taskbar`, with a `TestTaskbar` that remembers requests and gives set answers.
- Tests: availability follows the answers, and the command requests and notifies. The real API is checked by hand.

## 4. Draw the setup's pictures with `tools/icon`

- `just icon` also draws the setup's small picture (top right) from `crates/app/resources/imangoe.svg` at Inno's seven sizes: 58, 77, 97, 116, 124, 143 and 159 px. They're PNGs with transparency, committed beside the ICO.
- The tool's test checks them against the SVG, as it does the ICO.

## 5. Write the setup, `installer/imangoe.iss`

- `[Setup]`:
  - A fixed `AppId` GUID, generated once and never changed: it's what makes a reinstall an update.
  - `AppName=imangoe`, `AppPublisher=spoorn`.
  - `AppVersion`: the exe's version (ISPP `GetVersionNumbersString` of `target\release\imangoe.exe`) plus the commit, passed as `/DAppBuild=…`. `VersionInfoVersion` stays numeric.
  - Pages: `PrivilegesRequired=lowest`, `DefaultDirName={autopf}\imangoe`, `DisableProgramGroupPage=yes`, `DisableDirPage=auto` (the folder is asked on the first install only), `UsePreviousTasks=yes`, `DisableReadyPage=yes`.
  - Look: `WizardStyle=modern dynamic` (Windows' light or dark), `WizardSmallImageFile` = step 4's PNGs, `SetupIconFile` = `crates\app\resources\imangoe.ico`, `UninstallDisplayIcon={app}\imangoe.exe`.
  - `ArchitecturesAllowed` and `ArchitecturesInstallIn64BitMode` = `x64compatible`, and `MinVersion=10.0`.
  - `CloseApplications=yes`: Windows' standard page if the setup is opened by hand while imangoe runs.
  - `ChangesAssociations=yes`, `OutputDir=target\installer`, `OutputBaseFilename=imangoe-setup`. English only.
- `[Files]`: the release exe, with `ignoreversion`.
- `[Tasks]`: `desktopicon` (unchecked), `openwith` and `browsewith` (checked).
- `[Icons]`:
  - `{autoprograms}\imangoe`, starting in `{%USERPROFILE}`, because the path bar takes relative paths from the folder the app started in.
  - `{autodesktop}\imangoe` for `desktopicon`, deleted by `[InstallDelete]` when unticked.
- `[Registry]`, root `HKA` (HKCU here):
  - App Paths: `imangoe.exe` → `{app}\imangoe.exe`.
  - Open with (`openwith`):
    - `Software\Classes\Applications\imangoe.exe` with `FriendlyAppName`, `SupportedTypes` (`.arw .hif .heif .heic .jpg .jpeg .png`), `DefaultIcon`, and `shell\open\command` = `"{app}\imangoe.exe" "%1"`.
    - A ProgID per format (`imangoe.arw`, `imangoe.heif`, `imangoe.jpeg`, `imangoe.png`), each with a type name, `DefaultIcon` and the same command.
    - A value in each extension's `OpenWithProgids`.
    - `Software\imangoe\Capabilities` with `FileAssociations`, and `Software\RegisteredApplications\imangoe`, so Settings › Default apps lists it.
    - Never `UserChoice`.
  - Browse with imangoe (`browsewith`): `Directory\shell\imangoe` (`"%1"`), `Directory\Background\shell\imangoe` (`"%V"`) and `Drive\shell\imangoe` (`"%1"`), each with its label and `Icon`.
  - `MultiSelectModel=Single` on every verb.
  - Uninstall removes only what the setup added: `uninsdeletekey` on its own keys and `uninsdeletevalue` on its value in each extension's `OpenWithProgids`, never the extension keys.
  - Entries with `Tasks: not openwith` and `Tasks: not browsewith` delete what an earlier install added when the box is unticked.
- `[Run]`: Launch imangoe on the last page (`postinstall nowait skipifsilent`, checked).
  - It goes through Explorer with the Start menu shortcut, so imangoe runs as a child of the desktop shell: out of WSL's job, and without Setup's RedirectionGuard.
  - A `BeforeInstall` call to `AllowSetForegroundWindow(ASFW_ANY)` lets it come to the front.
  - Fallback if Explorer runs it itself: `RedirectionGuard=no`, and step 6 opens the setup through Explorer. Turning RedirectionGuard off is safe here: it guards setups that write where other users can, and this one writes only to the user's own folders.
- `[UninstallDelete]`: `{localappdata}\imangoe\thumbnails`, then `{localappdata}\imangoe` if it's empty. Settings and My looks in `%APPDATA%\imangoe` stay.

## 6. Add `just local-deploy` and `just installer`

- `installer/local-deploy.ps1` (Windows PowerShell 5.1; `pwsh` isn't installed):
  - Find `ISCC.exe`: `$env:ISCC`, PATH, Inno Setup 7's uninstall key `InstallLocation` (HKCU and HKLM), then `Program Files\Inno Setup 7`. If none has it, say how to install it.
  - Compile with `-nc` (no compression, ISCC 7.1+) and `/DAppBuild=…` into `target\installer\imangoe-setup.exe`.
  - If a process runs the installed exe, stop and say so. It's matched by path, from the uninstall key's `InstallLocation`, so `just dev` and `just release` builds don't count. The build stays, so running again takes seconds.
  - Open the setup and wait with `WaitForExit`, not `Start-Process -Wait`, which waits for descendants too. Then say whether it installed (exit code 0) or was cancelled.
- `justfile`:
  - A `powershell` variable beside `cargo`: `powershell.exe` on Windows, `/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe` from WSL, run with `-NoProfile -ExecutionPolicy Bypass -File`.
  - `local-deploy`: `{{cargo}} build -p imangoe --release`, then the script, given the version and `git describe --always --dirty` as just runs it.
  - `installer`: the same build, and a compressed setup without opening it.

## 7. Update README, AGENTS.md and TODO.md

- README: an Install section covering:
  - Inno Setup as the prerequisite
  - the first install and updates with `just local-deploy`
  - the setup's options
  - Open with and Default apps
  - Browse with imangoe (under Show more options on Windows 11)
  - Pin to Taskbar
  - several windows, and how their settings combine
  - uninstall, and where data lives
- AGENTS.md:
  - Current state.
  - Layout: `installer/`, `launch.rs`, core's `taskbar`, the settings merge.
  - The setup's traps: `ignoreversion`, unticked options, `MultiSelectModel=Single`, RedirectionGuard, WSL's job, `E:"`.
  - Build and test: `local-deploy` and `installer` are the user's, since they open a setup and take focus, so an agent asks before running them.
- TODO.md:
  - The window's close button drops an unsaved edit without asking, while Esc and Close Photo ask.
  - A log file for the installed app's panics, since release builds have no console and are stripped.

## 8. Check it, automated and by hand

- Automated:
  - In WSL: `cargo fmt --all --check`, plus clippy and tests for `imangoe-core` and `imangoe-icon`.
  - On Windows: `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`.
- By hand, with the user, since these open windows and take focus:
  - First `just local-deploy`: the setup shows the icon and follows Windows' light or dark. It installs to `%LOCALAPPDATA%\Programs\imangoe`. Launch imangoe opens it in front, as a child of explorer.exe, and it survives `wsl --shutdown`.
  - Installed apps shows the name, the version with the commit, the publisher and the icon. Start and Win+R `imangoe` open it.
  - Open with on an ARW, a HIF and a JPEG opens the photo in the viewer. Settings › Default apps lists imangoe. Browse with imangoe works on a folder, a folder's empty space and the card's drive (`E:\`).
  - A second photo opened from Explorer opens a second window. A look saved in one window survives a folder change in the other, and the accent picked last wins.
  - Help › Pin to Taskbar: Windows asks. Once pinned, the command greys out. After unpinning, it's back once you switch to imangoe again.
  - `just local-deploy` again with Open with unticked removes its entries. With imangoe open, it stops.
  - Uninstall from Settings › Apps: the program, shortcuts, registry entries and thumbnails go. Settings and My looks stay, and other apps' associations are untouched.

## Ground rules

- Follow AGENTS.md:
  - `unsafe` only in core's platform modules, each with a `// SAFETY:` comment
  - no `unwrap` on data read from files
  - `cargo fmt` and clippy with `-D warnings` clean
  - tests next to the code
- Don't launch the app or the setup, or run `just local-deploy`, without asking: they take focus.
- Don't commit unless asked.