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

# Both take Inno Setup 7, and the setup is made by installer/local-deploy.ps1.
#
# Install this build: build the optimized build, make its setup and open it, unless imangoe is open.
local-deploy:
    {{cargo}} build -p imangoe --release
    {{setup}} -Build {{ `git describe --always --dirty` }} -Open

# Make the optimized build's setup, compressed, in target/installer, without opening it.
installer:
    {{cargo}} build -p imangoe --release
    {{setup}} -Build {{ `git describe --always --dirty` }}

# Delete the build artifacts in target, as cargo clean does.
clean:
    {{cargo}} clean
