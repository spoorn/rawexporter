# Windows has no `sh`, so recipes run through cmd.exe there.
set windows-shell := ["cmd.exe", "/d", "/c"]

# Windows' cargo: called directly from a Windows shell, and through cmd.exe from WSL,
# where the Linux cargo would build a Linux app.
cargo := if os() == "windows" { "cargo" } else { "/mnt/c/Windows/System32/cmd.exe /d /c cargo" }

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

# Delete the build artifacts in target, as cargo clean does.
clean:
    {{cargo}} clean
