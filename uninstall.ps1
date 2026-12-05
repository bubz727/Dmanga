# Dmanga Windows Uninstaller Script
# Usage:
#   irm https://raw.githubusercontent.com/bubz727/Dmanga/main/uninstall.ps1 | iex
#   .\uninstall.ps1 [-Purge] [-Yes]

param(
    [switch]$Purge,
    [switch]$Yes
)

$ErrorActionPreference = "Stop"

$installDir = Join-Path $env:LOCALAPPDATA "Programs\Dmanga"
$dataDir = if ($env:DMANGA_DATA_DIR -and $env:DMANGA_DATA_DIR.Trim() -ne "") {
    $env:DMANGA_DATA_DIR.Trim()
} else {
    Join-Path $env:LOCALAPPDATA "Dmanga"
}

Write-Host "Dmanga Uninstaller (Windows)"
Write-Host "  Install directory : $installDir"
Write-Host "  User PATH entry   : $installDir"
if ($Purge) {
    Write-Host "  App data directory: $dataDir"
} else {
    Write-Host "  App data directory: kept ($dataDir) (pass -Purge to remove)"
}
Write-Host "  Manga downloads   : kept (never deleted by uninstall)"

if (-not $Yes) {
    $reply = Read-Host "`nProceed with uninstall? [y/N]"
    if ($reply -notin @("y", "Y", "yes", "YES", "Yes")) {
        Write-Host "Uninstall cancelled."
        exit 0
    }
}

# 1. Remove install directory
if (Test-Path $installDir) {
    Remove-Item -Path $installDir -Recurse -Force
    Write-Host "[OK] Removed install directory: $installDir"
} else {
    Write-Host "[--] Install directory not found: $installDir"
}

# 2. Remove from User PATH
$targetNorm = $installDir.TrimEnd('\')
$userPath = [Environment]::GetEnvironmentVariable("Path", "User")
if ($userPath) {
    $entries = @($userPath -split ";" | Where-Object { $_.Trim() -ne "" })
    $filtered = @($entries | Where-Object { $_.Trim().TrimEnd('\') -ine $targetNorm })
    if ($filtered.Count -ne $entries.Count) {
        [Environment]::SetEnvironmentVariable("Path", ($filtered -join ";"), "User")
        Write-Host "[OK] Removed '$installDir' from User PATH."
    }
}
if ($env:Path) {
    $sessionEntries = @($env:Path -split ";" | Where-Object { $_.Trim() -ne "" -and $_.Trim().TrimEnd('\') -ine $targetNorm })
    $env:Path = $sessionEntries -join ";"
}

# 3. Optionally remove app data (extensions, config, prefs, cookies)
if ($Purge) {
    if (Test-Path $dataDir) {
        Remove-Item -Path $dataDir -Recurse -Force
        Write-Host "[OK] Removed app data: $dataDir"
    } else {
        Write-Host "[--] App data directory not found: $dataDir"
    }
}

Write-Host ""
Write-Host "Dmanga has been uninstalled. Open a new terminal to refresh PATH."
