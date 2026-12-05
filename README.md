# Dmanga

Interactive TUI and CLI manga hub and downloader written in **Rust**, executing official **Keiyoushi** `.jar` extensions (`extensionLib 1.6`) through an isolated **Kotlin/JVM** sidecar over bidirectional JSON-RPC 2.0 (NDJSON stdio).

---

## Features

- **Interactive TUI (`ratatui`):**
  - Clean tab bar with live download counter, active-loading shimmer bar, and location breadcrumb.
  - Plain terminal background with **6 built-in themes** (`t` to cycle: Tokyo Night, Catppuccin Mocha, Gruvbox, Nord, Dracula, Rose Pine).
  - Staged Browse workflow: centered source picker popup (`s`), full-width results list (`Popular` / `Latest` / `Search` / **Global Search** across all installed extensions via `g`), and **per-source search filters** (`f`) supporting `Group`, `CheckBox`, `TriState`, `Select`, `Sort`, and `Text` filters plus dynamic filter reload (`r`).
  - Manga Detail view with colored status badge, genre chips, scrollable synopsis (`J`/`K`), instant standalone **Chapter Reader** (`Enter` or `v`, with Next/Prev chapter, Long Strip / Webtoon seamless vertical mode, width/zoom slider, gap toggle, auto-scroll, and Single/Double page modes), and chapter multi-select (`Space`, range `r`, all `a`, download `d`).
  - Extension Manager tab (`2`) for searching, filtering by language/status, installing, updating, removing, and syncing Keiyoushi extensions.
  - Live Download Queue tab (`3`) with per-chapter mini progress bars, spinners, and detailed gauge.
  - Persistent Settings tab (`4`) saved atomically to `<data_dir>/config.json` (theme, download directory, output format Folder/CBZ/ZIP/7z/PDF, image format Original/JPEG/PNG/WebP, page filename prefix & zero-padding with live preview, image workers, max concurrent chapters, force re-download, default catalog language).
- **Scriptable CLI (`clap`):**
  - Manage extensions (`ext sync/list/install/update/remove`), browse/search sources, inspect manga metadata (`info`), authenticate Cloudflare (`auth`), run diagnostics (`doctor`), and download chapters with range/latest filtering (`download`).
- **Desktop Compatibility & Downloader Engine:**
  - Zero per-extension forks: Android compatibility shims (`Bitmap`/`Canvas`, `SharedPreferences`, `Context` cache/files dirs, `Log`, `WebView`, `QuickJs`, `JavaScriptEngine`, `Injekt` with `Json` + `ProtoBuf`) live in `runner/`.
  - Local Chromium CDP bridge (`Brave`, `Chrome`, `Edge`, or `DMANGA_BROWSER_PATH`) for Cloudflare verification and WebView/JS execution with persistent cookies.
  - Concurrent downloader with dual-path fetching (direct Rust `reqwest` or JVM provider path for descrambled images), adaptive 429/503 backoff, stall-aware timeouts, magic-byte validation, atomic `.part` writes, and Windows-safe folder naming.

---

## Installation (Prebuilt Bundle with Mini-JRE)

Release bundles include `dmanga`, `dmanga-runner.jar`, and a minimal `jlink` JRE — no system Java installation required.

### Windows (PowerShell)

```powershell
irm https://raw.githubusercontent.com/bubz727/Dmanga/main/install.ps1 | iex
```

### Linux / macOS

```bash
curl -fsSL https://raw.githubusercontent.com/bubz727/Dmanga/main/install.sh | bash
```

---

## Building from Source

### Requirements

- **Rust** (edition 2024 / Cargo)
- **Java 17+** (`java` & `jlink` on `PATH` or `JAVA_HOME`)
- **Chromium-based browser** (Brave, Chrome, or Edge; optional override via `DMANGA_BROWSER_PATH`) for Cloudflare/WebView/QuickJS-backed sources and the standalone `--app` Chapter Reader

### Build a Self-Contained Release Bundle

```powershell
# Windows (produces dist/dmanga-windows-<arch>.zip + SHA256SUMS.txt)
.\scripts\build-release.ps1
```

```bash
# Linux / macOS (produces dist/dmanga-<os>-<arch>.tar.gz + SHA256SUMS.txt)
./scripts/build-release.sh
```

### Quick Start (Dev Mode)

### 1. Build the Kotlin/JVM Sidecar Runner

```powershell
cd runner
.\gradlew.bat shadowJar
cd ..
```

On Linux/macOS:

```bash
cd runner && ./gradlew shadowJar && cd ..
```

This produces `runner/build/libs/dmanga-runner.jar`, which `dmanga` discovers automatically.

### 2. Verify Environment

```bash
cargo run -- doctor
```

### 3. Launch Interactive TUI

```bash
cargo run
```

---

## TUI Keybindings

| Context | Key | Action |
| :--- | :--- | :--- |
| Global | `1` / `2` / `3` / `4` | Switch tab (Browse, Extensions, Downloads, Settings) |
| Global | `t` | Cycle color theme |
| Global | `q` / `Ctrl+C` | Quit cleanly and shut down sidecar |
| Browse | `s` / `Esc` | Open or close source picker popup |
| Browse | `/` | Search active source |
| Browse | `g` | Global Search across all installed extensions (streams live results with source tags) |
| Browse | `f` | Open per-source filters popup (`Space` toggle, `h`/`l` change, `a` apply, `r` reset & reload) |
| Browse | `p` / `L` | Load Popular / Latest |
| Browse | `n` / `b` | Next / Previous page |
| Manga Detail | `Enter` / `v` | Open selected chapter in the standalone Reader window (with Next/Prev & Long Strip) |
| Manga Detail | `Space` / `a` / `r` | Toggle chapter / select all / select range (`1-10`, `1,5`, `latest 5`) |
| Manga Detail | `d` | Enqueue selected chapters and open Downloads |
| Manga Detail | `J` / `K` | Scroll synopsis |
| Extensions | `/` / `l` / `f` | Filter by text / language / status view |
| Extensions | `Enter` or `i` / `u` / `U` / `x` / `R` | Install / update / update all / remove / sync catalog |

---

## CLI Commands

```bash
# Launch interactive TUI (default)
dmanga [-o downloads]

# Extension management
dmanga ext sync
dmanga ext list [--lang en] [--search mangadex] [--installed]
dmanga ext install <name-or-package>
dmanga ext update [name-or-package]
dmanga ext remove <name-or-package>

# Browse, search (single extension or global across all installed), and inspect
dmanga browse -e <ext> [--latest] [-l en] [-p 1]
dmanga search <query> [-e <ext>] [-l en] [-p 1]
dmanga info <manga-url> [-l en]

# Read directly in standalone reader window (Long Strip / Single / Double + Next/Prev)
dmanga read <manga-url> [--chapter 1] [-l en] [-o downloads]

# Download chapters
dmanga download <manga-url> [--range 1-10] [--latest 5] [-c 10] [-o downloads] [--force] [--via-provider]

# Manual Cloudflare verification & diagnostics
dmanga auth <site-url>
dmanga doctor
```

---

## Architecture & Documentation

- [AGENTS.md](./AGENTS.md) — Engineering contract, stability invariants, and verification discipline
- [prd/README.md](./prd/README.md) — Architecture specifications and phased implementation roadmap
