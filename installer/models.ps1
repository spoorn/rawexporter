# Downloads LaMa's model, which a Remove can fill with, into models\ at the repository's root,
# where the installer takes it from and builds run from target\ find it: lama_fp16.onnx, LaMa's
# weights stored as fp16, 106 MB, from ipsilondev/lama-onnx on Hugging Face at a revision of its
# own, checked against its SHA-256. A model there already, as it should be, is kept. With -Check,
# as local-deploy.ps1 runs it before making the setup, it only checks the model there.
#
# Windows PowerShell 5.1, which every Windows has, keeps this file ASCII: it reads a UTF-8 file
# without a byte order mark in the ANSI code page.
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File installer/models.ps1 [-Check]

[CmdletBinding()]
param(
    # Only check the model there, downloading nothing.
    [switch]$Check
)

Set-StrictMode -Version Latest
# Invoke-WebRequest's progress bar slows a download of this size down many times.
$ProgressPreference = 'SilentlyContinue'

$root = Split-Path -Parent $PSScriptRoot
$folder = Join-Path $root 'models'
$model = Join-Path $folder 'lama_fp16.onnx'
$revision = '59d0468fc499153dc92107dfa7ccd3d4d0ee3284'
$url = "https://huggingface.co/ipsilondev/lama-onnx/resolve/$revision/lama_fp16.onnx"
$sha256 = 'F45FE5E9B535A1BEAD6995C19F49AEE458AD1167A024B911FBC7983BA6EB4B32'

# Says why the script stops, and stops it.
function Stop-With([string]$Message) {
    [Console]::Error.WriteLine($Message)
    exit 1
}

# Whether the file at $Path is LaMa's model, by its SHA-256.
function Test-Model([string]$Path) {
    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) {
        return $false
    }
    return (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash -eq $sha256
}

if (Test-Model $model) {
    Write-Host "LaMa's model is there: $model"
    exit 0
}
if ($Check) {
    if (Test-Path -LiteralPath $model) {
        Stop-With "LaMa's model in models\ isn't the one the app ships: run just models to download it again"
    }
    Stop-With "LaMa's model isn't in models\: run just models to download it"
}

New-Item -ItemType Directory -Force -Path $folder | Out-Null
# Downloaded beside it under another name, so a download cut short is never taken for the model.
$partial = "$model.part"
Write-Host "Downloading LaMa's model, 106 MB: $url"
try {
    # Windows PowerShell 5.1 may offer only TLS versions Hugging Face refuses.
    [Net.ServicePointManager]::SecurityProtocol =
        [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    Invoke-WebRequest -Uri $url -OutFile $partial -UseBasicParsing -ErrorAction Stop
} catch {
    Remove-Item -LiteralPath $partial -ErrorAction SilentlyContinue
    Stop-With "Couldn't download LaMa's model: $($_.Exception.GetBaseException().Message)"
}
if (-not (Test-Model $partial)) {
    Remove-Item -LiteralPath $partial -ErrorAction SilentlyContinue
    Stop-With "What was downloaded isn't LaMa's model: its SHA-256 isn't $sha256"
}
Move-Item -LiteralPath $partial -Destination $model -Force
Write-Host "Downloaded LaMa's model: $model"
