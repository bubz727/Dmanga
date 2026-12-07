# Dmanga

Interactive TUI and CLI manga hub and downloader written in **Rust**, executing **Keiyoushi** `.jar` extensions (`extensionLib 1.6`) through an isolated **Kotlin/JVM** sidecar over bidirectional JSON-RPC 2.0 (NDJSON stdio).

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
- **Chromium-based browser**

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
# 1. Build the Keiyoushi Kotlin/JVM sidecar engine
cd engines/keiyoushi && ./gradlew shadowJar && cd ../..   # Windows: .\gradlew.bat shadowJar

# 2. Verify environment
cargo run -- doctor

# 3. Launch TUI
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
dmanga update
dmanga uninstall
```

---

## Acknowledgments

Special thanks to the **Keiyoushi** team and community for maintaining the open manga extension ecosystem:

- [keiyoushi/extensions-source](https://github.com/keiyoushi/extensions-source) — Open-source extension implementations and `extensionLib` ecosystem

