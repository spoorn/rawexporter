# Windows has no `sh`, so recipes run through cmd.exe there.
set windows-shell := ["cmd.exe", "/d", "/c"]

# Windows' cargo: called directly from a Windows shell, and through cmd.exe from WSL,
# where the Linux cargo would build a Linux app.
cargo := if os() == "windows" { "cargo" } else { "/mnt/c/Windows/System32/cmd.exe /d /c cargo" }

# Windows PowerShell, which makes the setup: by its name from a Windows shell, and by its
# path from WSL.
powershell := if os() == "windows" { "powershell.exe" } else { "/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe" }
setup := powershell + " -NoProfile -ExecutionPolicy Bypass -File installer/local-deploy.ps1"

# Build the debug build and run it on Windows; its logs and panics print here.
dev:
    {{cargo}} run -p imangoe

# Build the optimized build and run it on Windows.
release:
    {{cargo}} run -p imangoe --release

# Draw the icon from crates/app/resources/imangoe.svg into imangoe.ico and the installer's
# pictures in setup/, after changing the SVG.
icon:
    {{cargo}} run -p imangoe-icon

# Download LaMa's model, which a Remove can fill with, into models/ and check it: builds run
# from target/ find it there, and the setup takes it from there. One there already is kept.
models:
    {{powershell}} -NoProfile -ExecutionPolicy Bypass -File installer/models.ps1

# Both take Inno Setup 7, and LaMa's model in models/, from just models: the setup is made by
# installer/local-deploy.ps1. The build goes in target, whatever CARGO_TARGET_DIR says, as the
# setup takes it from there. The version ends with the commit's short hash, which is hex alone,
# unlike a tag's name, which could hold what the shell runs, and -dirty with changes not
# committed.
#
# Install this build: build the optimized build, make its setup and open it, unless imangoe is open.
local-deploy:
    {{cargo}} build -p imangoe --release --target-dir target
    {{setup}} -Build {{ `git rev-parse --short HEAD` }}{{ if `git status --porcelain --untracked-files=no` == "" { "" } else { "-dirty" } }} -Open

# Make the optimized build's setup, compressed, in target/installer, without opening it.
installer:
    {{cargo}} build -p imangoe --release --target-dir target
    {{setup}} -Build {{ `git rev-parse --short HEAD` }}{{ if `git status --porcelain --untracked-files=no` == "" { "" } else { "-dirty" } }}

# Delete the build artifacts in target, as cargo clean does.
clean:
    {{cargo}} clean
