# Builds a self-contained Windows release bundle for Dmanga:
#   dist/dmanga-windows-<arch>.zip
#     ├── dmanga.exe
#     ├── dmanga-runner.jar
#     └── jre/  (minimal jlink runtime)
#
# Usage: .\scripts\build-release.ps1 [-SkipRunner] [-SkipJre]

param(
    [switch]$SkipRunner,
    [switch]$SkipJre
)

$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
Set-Location $repoRoot

$arch = if ($env:PROCESSOR_ARCHITECTURE -eq "ARM64") { "arm64" } else { "x86_64" }
$bundleName = "dmanga-windows-$arch"
$distDir = Join-Path $repoRoot "dist"
$stageDir = Join-Path $distDir $bundleName
$zipPath = Join-Path $distDir "$bundleName.zip"

Write-Host "=== Building Dmanga Release ($bundleName) ===" -ForegroundColor Cyan

# 1. Build Rust release binary
Write-Host "[1/4] Building Rust binary (--release)..." -ForegroundColor Gray
cargo build --release
if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed" }

# 2. Build Kotlin/JVM sidecar fat JAR
$runnerJar = Join-Path $repoRoot "engines\keiyoushi\build\libs\dmanga-runner.jar"
if (-not $SkipRunner) {
    Write-Host "[2/4] Building dmanga-runner.jar..." -ForegroundColor Gray
    Push-Location (Join-Path $repoRoot "engines\keiyoushi")
    try {
        .\gradlew.bat shadowJar --no-daemon
        if ($LASTEXITCODE -ne 0) { throw "gradlew shadowJar failed" }
    } finally {
        Pop-Location
    }
}
if (-not (Test-Path $runnerJar)) {
    throw "Runner JAR not found at $runnerJar"
}

# 3. Assemble staging directory & mini-JRE
if (Test-Path $stageDir) {
    Remove-Item -Path $stageDir -Recurse -Force
}
New-Item -ItemType Directory -Path $stageDir -Force | Out-Null

Copy-Item (Join-Path $repoRoot "target\release\dmanga.exe") (Join-Path $stageDir "dmanga.exe")
Copy-Item $runnerJar (Join-Path $stageDir "dmanga-runner.jar")

if (-not $SkipJre) {
    Write-Host "[3/4] Creating minimal JRE via jlink..." -ForegroundColor Gray
    $jreDir = Join-Path $stageDir "jre"
    $modules = "java.base,java.desktop,java.logging,java.naming,java.net.http,java.sql,java.xml,jdk.crypto.ec,jdk.unsupported"
    jlink `
        --add-modules $modules `
        --strip-debug `
        --no-man-pages `
        --no-header-files `
        --compress=2 `
        --output $jreDir
    if ($LASTEXITCODE -ne 0) { throw "jlink failed" }
}

# 4. Package ZIP & SHA256SUMS.txt
Write-Host "[4/4] Packaging $zipPath..." -ForegroundColor Gray
if (Test-Path $zipPath) {
    Remove-Item -Path $zipPath -Force
}
Compress-Archive -Path $stageDir -DestinationPath $zipPath -CompressionLevel Optimal

$hash = (Get-FileHash -Path $zipPath -Algorithm SHA256).Hash.ToLower()
$checksumFile = Join-Path $distDir "SHA256SUMS.txt"
"$hash  $bundleName.zip" | Set-Content -Path $checksumFile -Encoding ASCII

$sizeMb = [Math]::Round((Get-Item $zipPath).Length / 1MB, 2)
Write-Host "[OK] Release bundle created: $zipPath ($sizeMb MB)" -ForegroundColor Green
Write-Host "[OK] SHA-256: $hash" -ForegroundColor Green
