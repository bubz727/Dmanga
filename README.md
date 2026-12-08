# Dmanga

Interactive TUI and CLI manga hub, reader, and downloader written in **Rust**, supporting dual extension backends:

- **Keiyoushi** (`.jar` extensions, `extensionLib 1.6`) executed through an isolated **Kotlin/JVM** sidecar (`keiyoushi-engine.jar`) over NDJSON JSON-RPC 2.0.
- **HaruNeko** (780+ website connectors) executed as a headless JS bundle (`haruneko-engine.js`) inside a hidden Chromium CDP tab with native Canvas descrambling.

## Installation (Prebuilt Bundle with Mini-JRE)

### Windows (PowerShell)

```powershell
irm https://raw.githubusercontent.com/bubz727/Dmanga/main/install.ps1 | iex
```

### Linux / macOS

```bash
curl -fsSL https://raw.githubusercontent.com/bubz727/Dmanga/main/install.sh | bash
```

### Updating & Uninstalling

```bash
dmanga update --check
dmanga update

dmanga uninstall
dmanga uninstall --purge
```

Uninstall:

```powershell
irm https://raw.githubusercontent.com/bubz727/Dmanga/main/uninstall.ps1 | iex
```

```bash
curl -fsSL https://raw.githubusercontent.com/bubz727/Dmanga/main/uninstall.sh | bash
```

---

## Building from Source

### Requirements

- **Rust** (edition 2024 / Cargo)
- **Java 17+** (`java` & `jlink` on `PATH` or `JAVA_HOME`)
- **Node.js 20+** (build-time only, to bundle `haruneko-engine.js`)
- **Chromium-based browser** (for Cloudflare/WebView and HaruNeko connectors)

### Build a Self-Contained Release Bundle

```powershell
# Windows (produces dist/dmanga-windows-<arch>.zip + SHA256SUMS.txt)
.\scripts\build-release.ps1
```

```bash
# Linux / macOS (produces dist/dmanga-<os>-<arch>.tar.gz + SHA256SUMS.txt)
./scripts/build-release.sh
```

### Quick Start

```bash
# 1. Build the Keiyoushi Kotlin/JVM engine (keiyoushi-engine.jar)
cd engines/keiyoushi && ./gradlew shadowJar && cd ../..   # Windows: .\gradlew.bat shadowJar

# 2. Build the HaruNeko headless JS engine (auto-clones upstream on first run)
cd engines/haruneko && npm ci && npm run build && cd ../..

# 3. Verify environment
cargo run -- doctor

# 4. Launch TUI
cargo run
```

---

## Quick Usage

```bash
# Launch the interactive TUI (shortcuts are shown in the footer)
dmanga

# Inspect all commands and options
dmanga --help
dmanga <command> --help

# Common commands
dmanga doctor
dmanga ext sync
dmanga search "frieren"
dmanga read <url>                      # Auto-detects backend (Keiyoushi, then HaruNeko fallback)
dmanga read <url> -e haru              # Force HaruNeko auto-detection by URL host
dmanga download <url> --latest 3 -e kei
dmanga update
dmanga uninstall
```

---

## Acknowledgments

Special thanks to the open-source manga extension ecosystems powering Dmanga:

- [keiyoushi/extensions-source](https://github.com/keiyoushi/extensions-source) — Open-source Keiyoushi extension implementations and `extensionLib` ecosystem
- [manga-download/haruneko](https://github.com/manga-download/haruneko) — Open-source HaruNeko website connectors and image descramblers

