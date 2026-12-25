$ErrorActionPreference = "Stop"

$Repo = "KaizenSoftwareEC/agent-presence"
$RepoRoot = Resolve-Path (Join-Path $PSScriptRoot "..")
$BinDir = Join-Path $RepoRoot "bin"
New-Item -ItemType Directory -Force -Path $BinDir | Out-Null

$ZipName = "agent-presence-x86_64-pc-windows-msvc.zip"
$Url = "https://github.com/$Repo/releases/latest/download/$ZipName"
$TempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("agent-presence-" + [Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $TempDir | Out-Null

try {
    $ZipPath = Join-Path $TempDir $ZipName
    Write-Host "Downloading $ZipName..."
    Invoke-WebRequest -Uri $Url -OutFile $ZipPath -UseBasicParsing
    Expand-Archive -Path $ZipPath -DestinationPath $TempDir -Force
    Move-Item -Force -Path (Join-Path $TempDir "agent-presence.exe") -Destination (Join-Path $BinDir "agent-presence.exe")
    Write-Host "Installed agent-presence.exe to $BinDir\agent-presence.exe"
} catch {
    Write-Host "Prebuilt download unavailable; falling back to cargo build --release..."
    if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
        throw "Prebuilt release unavailable and cargo is not installed."
    }
    cargo build --release --manifest-path (Join-Path $RepoRoot "Cargo.toml")
    Copy-Item -Force -Path (Join-Path $RepoRoot "target\release\agent-presence.exe") -Destination (Join-Path $BinDir "agent-presence.exe")
    Write-Host "Built and installed agent-presence.exe to $BinDir\agent-presence.exe"
} finally {
    Remove-Item -Recurse -Force -Path $TempDir -ErrorAction SilentlyContinue
}
