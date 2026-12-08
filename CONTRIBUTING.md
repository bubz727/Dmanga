# Contributing to Dmanga

## Prerequisites

- **Rust** (stable toolchain, edition 2024) with `clippy`
- **Java 17+** (`java` and `jlink` available on `PATH` or `JAVA_HOME`)
- **Node.js 20+** (for building the HaruNeko engine bundle)
- **Chromium-based browser** (Brave, Chrome, Edge, Chromium, or Vivaldi) for Cloudflare/WebView/QuickJS and HaruNeko connectors

---

## Local Setup

1. Clone the repository:

   ```bash
   git clone https://github.com/bubz727/Dmanga.git
   cd Dmanga
   ```

2. Build the Keiyoushi Kotlin/JVM engine fat JAR:

   ```powershell
   # Windows
   cd engines\keiyoushi
   .\gradlew.bat test shadowJar
   cd ..\..
   ```

   ```bash
   # Linux / macOS
   cd engines/keiyoushi && ./gradlew test shadowJar && cd ../..
   ```

   This generates `engines/keiyoushi/build/libs/keiyoushi-engine.jar`, which `dmanga` discovers automatically in dev mode.

3. Build the HaruNeko headless JS engine bundle and static catalog:

   ```bash
   cd engines/haruneko && npm ci && npm run build && cd ../..
   ```

   This auto-clones `manga-download/haruneko` into `engines/haruneko/.haruneko-src` on first run and outputs `engines/haruneko/dist/haruneko-engine.js` and `haruneko-catalog.json`.

4. Verify your local environment:

   ```bash
   cargo run -- doctor
   ```

5. Run TUI or CLI:

   ```bash
   cargo run
   cargo run -- ext sync
   cargo run -- search "frieren"
   ```

---

## Verification Checklist

Run these checks before opening a pull request (matching [.github/workflows/ci.yml](./.github/workflows/ci.yml)):

```bash
# Rust lint and tests (unit + soak integration tests)
cargo clippy --all-targets -- -D warnings
cargo test

# Keiyoushi engine tests and fat JAR build
cd engines/keiyoushi && ./gradlew test shadowJar --no-daemon

# HaruNeko engine bundle and static catalog build
cd engines/haruneko && npm ci && npm run build
```
