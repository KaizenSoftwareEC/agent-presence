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
    $ExistingExe = Join-Path $InstallDir "agent-presence.exe"
    if (Test-Path $ExistingExe) {
        try { & $ExistingExe stop | Out-Null } catch {}
    }
    Move-Item -Force -Path (Join-Path $TempDir "agent-presence.exe") -Destination $ExistingExe
    Write-Host "Installed agent-presence.exe to $ExistingExe"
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
    $ExistingExe = Join-Path $InstallDir "agent-presence.exe"
    if (Test-Path $ExistingExe) {
        try { & $ExistingExe stop | Out-Null } catch {}
    }
    Copy-Item -Force -Path (Join-Path $RepoRoot "target\release\agent-presence.exe") -Destination $ExistingExe
    Write-Host "Built and installed agent-presence.exe to $ExistingExe"
} finally {
    Remove-Item -Recurse -Force -Path $TempDir -ErrorAction SilentlyContinue
}

if (-not ($env:PATH.Split(';') -contains $InstallDir)) {
    Write-Host "Note: add $InstallDir to your PATH to run 'agent-presence' from anywhere."
}

$InstalledExe = Join-Path $InstallDir "agent-presence.exe"
if ($env:AGENT_PRESENCE_NO_AUTOSTART -eq "1") {
    Write-Host "Skipping autostart setup (AGENT_PRESENCE_NO_AUTOSTART=1)."
} else {
    $StartupDir = [Environment]::GetFolderPath('Startup')
    $ShortcutPath = Join-Path $StartupDir "agent-presence.lnk"
    $Shell = New-Object -ComObject WScript.Shell
    $Shortcut = $Shell.CreateShortcut($ShortcutPath)
    $Shortcut.TargetPath = $InstalledExe
    $Shortcut.Arguments = "start"
    $Shortcut.WindowStyle = 7
    $Shortcut.Save()
    Write-Host "Configured autostart shortcut at $ShortcutPath"
}

try { & $InstalledExe start | Out-Null } catch {}
Write-Host "agent-presence daemon started."
