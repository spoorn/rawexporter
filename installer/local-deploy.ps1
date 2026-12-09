# Makes imangoe's setup from the release build, target\release\imangoe.exe, which has to be there:
# the justfile builds it first. LaMa's model has to be in models\, as `just models` downloads it,
# for the setup to carry. With -Open, as `just local-deploy` runs it, the setup is made
# uncompressed, in seconds, and opened, to install the app over the install there, or for the first
# time; the script waits for it to close and says how it went. Without, as `just installer` runs
# it, the setup is compressed, to give to someone, and isn't opened.
#
# Windows PowerShell 5.1, which every Windows has, keeps this file ASCII: it reads a UTF-8 file
# without a byte order mark in the ANSI code page.
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File installer/local-deploy.ps1 [-Build <commit>] [-Open]

[CmdletBinding()]
param(
    # The commit the build was made from: its short hash, with -dirty for changes not committed,
    # which the version Installed apps shows ends with, after a +.
    [string]$Build = '',
    # Open the setup once it's made, and wait for it to close.
    [switch]$Open
)

# No $ErrorActionPreference = 'Stop': run with its output redirected, as from WSL, Windows
# PowerShell takes each line ISCC writes to stderr for an error, which would stop the script.
Set-StrictMode -Version Latest

$root = Split-Path -Parent $PSScriptRoot
$iss = Join-Path $PSScriptRoot 'imangoe.iss'
$exe = Join-Path $root 'target\release\imangoe.exe'
$setup = Join-Path $root 'target\installer\imangoe-setup.exe'
$log = Join-Path $root 'target\installer\imangoe-setup.log'
# Where Installed apps keeps the app: the setup's AppId, which never changes, with Inno's _is1.
$uninstallKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{886B7AA0-0F5F-4B09-A693-0DE1F48E6C41}_is1'
# And Inno Setup 7, installed for the user, as winget does, or for everyone, by a 64-bit setup or a
# 32-bit one.
$innoKeys = @(
    'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Inno Setup 7_is1',
    'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Inno Setup 7_is1',
    'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\Inno Setup 7_is1'
)

# Says why the script stops, and stops it.
function Stop-With([string]$Message) {
    [Console]::Error.WriteLine($Message)
    exit 1
}

# A value under a registry key, or nothing where the key or the value isn't there.
function Read-Value([string]$Key, [string]$Name) {
    $item = Get-ItemProperty -LiteralPath $Key -Name $Name -ErrorAction SilentlyContinue
    if ($item) {
        return $item.$Name
    }
    return $null
}

# Inno Setup 7's compiler: where $env:ISCC says, on the PATH, where Inno Setup's own key under
# Installed apps says it's installed, for the user or for everyone, or in Program Files.
function Find-Iscc {
    if ($env:ISCC) {
        if (Test-Path -LiteralPath $env:ISCC -PathType Leaf) {
            return $env:ISCC
        }
        Stop-With "ISCC says Inno Setup's compiler is $env:ISCC, which isn't there"
    }
    $onPath = Get-Command 'ISCC.exe' -CommandType Application -ErrorAction SilentlyContinue |
        Select-Object -First 1
    if ($onPath) {
        return $onPath.Path
    }
    $folders = @($innoKeys | ForEach-Object { Read-Value $_ 'InstallLocation' })
    foreach ($programs in "$env:LOCALAPPDATA\Programs", $env:ProgramFiles, ${env:ProgramFiles(x86)}) {
        if ($programs) {
            $folders += Join-Path $programs 'Inno Setup 7'
        }
    }
    foreach ($folder in $folders) {
        if ($folder) {
            $iscc = Join-Path $folder 'ISCC.exe'
            if (Test-Path -LiteralPath $iscc -PathType Leaf) {
                return $iscc
            }
        }
    }
    Stop-With ("Inno Setup 7 isn't installed. Install it with`n" +
        "  winget install --id JRSoftware.InnoSetup.7 --exact`n" +
        "or set ISCC to its ISCC.exe.")
}

# The installed app, as the setup left it under Installed apps: its exe, its folder and its
# version. Nothing before the first install.
function Get-Installed {
    foreach ($hive in 'HKCU:', 'HKLM:') {
        $location = Read-Value "$hive\$uninstallKey" 'InstallLocation'
        if ($location) {
            return [pscustomobject]@{
                Exe = Join-Path $location 'imangoe.exe'
                Folder = $location.TrimEnd('\')
                Version = Read-Value "$hive\$uninstallKey" 'DisplayVersion'
            }
        }
    }
    return $null
}

if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) {
    Stop-With "The release build isn't there: cargo build -p imangoe --release"
}
# The setup carries LaMa's model, which models.ps1 checks, saying why where it isn't as it should
# be.
& (Join-Path $PSScriptRoot 'models.ps1') -Check
if ($LASTEXITCODE -ne 0) {
    exit 1
}
# A commit's hash alone goes into the version, and to ISCC's preprocessor.
if ($Build -and $Build -cnotmatch '^[0-9a-f]{4,40}(-dirty)?$') {
    Stop-With "-Build takes a commit's hash, with -dirty or not, not: $Build"
}
$iscc = Find-Iscc

# The setup can't replace the exe of an imangoe that's open: it would ask to close it. The script
# never closes it, and builds of `just dev` and `just release`, elsewhere, don't count.
if ($Open) {
    $installed = Get-Installed
    if ($installed) {
        # Each window is a process of its own. Not $open: PowerShell's names ignore case, and
        # that's $Open.
        $running = @(Get-Process -Name 'imangoe' -ErrorAction SilentlyContinue |
            Where-Object { $_.Path -and $_.Path -eq $installed.Exe })
        if ($running.Count -gt 0) {
            $them = if ($running.Count -eq 1) { 'it' } else { "its $($running.Count) windows" }
            Stop-With ("The installed imangoe is open: close $them, then run just local-deploy " +
                'again. The build is kept, so that takes seconds.')
        }
    }
}

$version = (Get-Item -LiteralPath $exe).VersionInfo.ProductVersion
if ($Build) {
    $version = "$version+$Build"
}
$arguments = @('--quiet')
if ($Open) {
    $arguments += '--no-compression'
}
if ($Build) {
    $arguments += "--define=AppBuild=$Build"
}
$arguments += $iss
& $iscc @arguments
if ($LASTEXITCODE -ne 0) {
    Stop-With "ISCC couldn't make the setup: it ended with $LASTEXITCODE"
}
Write-Host "Made the setup of imangoe ${version}: $setup"
if (-not $Open) {
    exit 0
}

# Waits for the setup alone, as WaitForExit does. Start-Process -Wait would wait for every process
# it starts too, as the imangoe its last page may launch. The log, beside it, has what it did.
$start = New-Object System.Diagnostics.ProcessStartInfo
$start.FileName = $setup
$start.Arguments = "/LOG=`"$log`""
$start.UseShellExecute = $true
try {
    $process = [System.Diagnostics.Process]::Start($start)
} catch {
    Stop-With "Couldn't open the setup: $($_.Exception.GetBaseException().Message)"
}
Write-Host 'Opened it: waiting for it to close.'
$process.WaitForExit()
$code = $process.ExitCode

# Inno Setup's exit codes: 0 installed, 2 cancelled before installing, 5 cancelled while installing,
# which leaves things as they were, and the others a failure. A cancel is the user's choice, not a
# failure: the script ends with 0 then, as just reports a failure otherwise.
if ($code -eq 0) {
    $installed = Get-Installed
    if ($installed) {
        Write-Host "Installed imangoe $($installed.Version) in $($installed.Folder)"
    } else {
        Write-Host 'Installed imangoe'
    }
    exit 0
}
if ($code -eq 2 -or $code -eq 5) {
    Write-Host 'The setup was cancelled: nothing changed.'
    exit 0
}
[Console]::Error.WriteLine("The setup failed, ending with $code. Its log: $log")
exit $code
