# Dmanga Windows Installer Script
# Usage: irm https://raw.githubusercontent.com/bubz727/Dmanga/main/install.ps1 | iex

$ErrorActionPreference = "Stop"

Write-Host "=== Dmanga Installer (Windows) ===" -ForegroundColor Cyan

# 1. Determine Architecture
$arch = if ([System.Environment]::Is64BitOperatingSystem) {
    if ($env:PROCESSOR_ARCHITECTURE -eq "ARM64") { "arm64" } else { "x86_64" }
} else {
    Write-Error "Unsupported 32-bit Windows operating system."
    exit 1
}

$bundleName = "dmanga-windows-$arch"
$assetName = "$bundleName.zip"
Write-Host "[*] Detected architecture: $arch ($assetName)" -ForegroundColor Gray

# 2. Query Latest Release from GitHub API (with pre-release fallback)
$headers = @{ "User-Agent" = "Dmanga-Installer" }
Write-Host "[*] Fetching latest release information..." -ForegroundColor Gray

$release = $null
try {
    $release = Invoke-RestMethod -Uri "https://api.github.com/repos/bubz727/Dmanga/releases/latest" -Headers $headers
} catch {
    try {
        $allReleases = @(Invoke-RestMethod -Uri "https://api.github.com/repos/bubz727/Dmanga/releases?per_page=10" -Headers $headers)
        $release = $allReleases | Where-Object { -not $_.draft } | Select-Object -First 1
    } catch {
        Write-Error "Failed to fetch release information from GitHub: $_"
        exit 1
    }
}

if (-not $release) {
    Write-Error "No published Dmanga releases found on GitHub."
    exit 1
}

$tag = $release.tag_name
Write-Host "[+] Latest version: $tag" -ForegroundColor Green

# 3. Locate Target Asset Download URLs
$bundleAsset = $release.assets | Where-Object { $_.name -eq $assetName }
if (-not $bundleAsset) {
    Write-Error "Release bundle '$assetName' not found in release $tag."
    exit 1
}

$checksumAsset = $release.assets | Where-Object { $_.name -match "SHA256SUMS\.txt|checksums\.txt" }

# 4. Target Directory & Temp Staging
$installDir = Join-Path $env:LOCALAPPDATA "Programs\Dmanga"
$tempRoot = Join-Path ([System.IO.Path]::GetTempPath()) ("dmanga-install-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $tempRoot -Force | Out-Null
$zipPath = Join-Path $tempRoot $assetName

try {
    # 5. Download Release Bundle
    Write-Host "[*] Downloading $assetName..." -ForegroundColor Gray
    Invoke-WebRequest -Uri $bundleAsset.browser_download_url -OutFile $zipPath -UseBasicParsing

    # 6. Verify SHA-256 Checksum if present
    if ($checksumAsset) {
        Write-Host "[*] Verifying SHA-256 checksum..." -ForegroundColor Gray
        try {
            $checksumsText = Invoke-RestMethod -Uri $checksumAsset.browser_download_url -Headers @{ "User-Agent" = "Dmanga-Installer" }
            $expectedHash = ""
            foreach ($line in ($checksumsText -split "`r?`n")) {
                $parts = $line.Trim() -split "\s+"
                if ($parts.Count -ge 2 -and $parts[1].TrimStart("*") -eq $assetName) {
                    $expectedHash = $parts[0]
                    break
                }
            }
            if ($expectedHash) {
                $actualHash = (Get-FileHash -Path $zipPath -Algorithm SHA256).Hash.ToLower()
                if ($actualHash -ne $expectedHash.ToLower()) {
                    Write-Error "Checksum verification failed! Expected: $expectedHash, Got: $actualHash"
                    exit 1
                }
                Write-Host "[OK] Checksum verified successfully." -ForegroundColor Green
            }
        } catch {
            Write-Warning "Could not verify checksum, continuing installation..."
        }
    }

    # 7. Extract and Install Bundle (dmanga.exe + keiyoushi-engine.jar + haruneko-engine.js + bundled jre/)
    Write-Host "[*] Extracting bundle to $installDir..." -ForegroundColor Gray
    $extractDir = Join-Path $tempRoot "extract"
    Expand-Archive -Path $zipPath -DestinationPath $extractDir -Force

    $payloadDir = Join-Path $extractDir $bundleName
    if (-not (Test-Path $payloadDir)) {
        $payloadDir = $extractDir
    }

    if (Test-Path $installDir) {
        Remove-Item -Path $installDir -Recurse -Force
    }
    New-Item -ItemType Directory -Path $installDir -Force | Out-Null
    Copy-Item -Path (Join-Path $payloadDir "*") -Destination $installDir -Recurse -Force
} finally {
    Remove-Item -Path $tempRoot -Recurse -Force -ErrorAction SilentlyContinue
}

# 8. Add to User PATH if not present
$userPath = [Environment]::GetEnvironmentVariable("Path", "User")
$pathEntries = @()
if ($userPath) {
    $pathEntries = @($userPath -split ";" | Where-Object { $_.Trim() -ne "" })
}
$targetNorm = $installDir.TrimEnd('\')
$alreadyPresent = @($pathEntries | Where-Object { $_.Trim().TrimEnd('\') -ieq $targetNorm }).Count -gt 0
if (-not $alreadyPresent) {
    Write-Host "[*] Adding '$installDir' to your User PATH..." -ForegroundColor Cyan
    $newPath = (($pathEntries + $installDir) -join ";")
    [Environment]::SetEnvironmentVariable("Path", $newPath, "User")
    $env:Path = "$env:Path;$installDir"
}

$exePath = Join-Path $installDir "dmanga.exe"
Write-Host ""
Write-Host "[OK] Dmanga $tag was successfully installed to:" -ForegroundColor Green
Write-Host "     $installDir" -ForegroundColor White
Write-Host ""
Write-Host "Run 'dmanga' to launch the TUI, or 'dmanga doctor' to verify your setup." -ForegroundColor Yellow
