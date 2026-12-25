$ErrorActionPreference = "Stop"

$Repo = "KaizenSoftwareEC/agent-presence"
$InstallDir = if ($env:AGENT_PRESENCE_INSTALL_DIR) {
    $env:AGENT_PRESENCE_INSTALL_DIR
} else {
    Join-Path $env:LOCALAPPDATA "agent-presence\bin"
}
New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null

$ZipName = "agent-presence-x86_64-pc-windows-msvc.zip"
$Url = "https://github.com/$Repo/releases/latest/download/$ZipName"
$TempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("agent-presence-" + [Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $TempDir | Out-Null

try {
    $ZipPath = Join-Path $TempDir $ZipName
    Write-Host "Downloading $ZipName..."
    Invoke-WebRequest -Uri $Url -OutFile $ZipPath -UseBasicParsing
    Expand-Archive -Path $ZipPath -DestinationPath $TempDir -Force
    Move-Item -Force -Path (Join-Path $TempDir "agent-presence.exe") -Destination (Join-Path $InstallDir "agent-presence.exe")
    Write-Host "Installed agent-presence.exe to $InstallDir\agent-presence.exe"
} catch {
    $RepoRoot = Resolve-Path (Join-Path $PSScriptRoot "..") -ErrorAction SilentlyContinue
    $Manifest = if ($RepoRoot) { Join-Path $RepoRoot "Cargo.toml" } else { $null }
    if (-not $Manifest -or -not (Test-Path $Manifest)) {
        throw "Prebuilt release unavailable and no local Cargo.toml found."
    }

    Write-Host "Prebuilt download unavailable; falling back to cargo build --release..."
    if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
        throw "Prebuilt release unavailable and cargo is not installed."
    }
    cargo build --release --manifest-path $Manifest
    Copy-Item -Force -Path (Join-Path $RepoRoot "target\release\agent-presence.exe") -Destination (Join-Path $InstallDir "agent-presence.exe")
    Write-Host "Built and installed agent-presence.exe to $InstallDir\agent-presence.exe"
} finally {
    Remove-Item -Recurse -Force -Path $TempDir -ErrorAction SilentlyContinue
}

if (-not ($env:PATH.Split(';') -contains $InstallDir)) {
    Write-Host "Note: add $InstallDir to your PATH to run 'agent-presence' from anywhere."
}
