# Contributing to Dmanga

## Prerequisites

- **Rust** (stable toolchain, edition 2024) with `clippy`
- **Java 17+** (`java` and `jlink` available on `PATH` or `JAVA_HOME`)
- **Chromium-based browser** (optional: Brave, Chrome, Edge, Chromium, or Vivaldi) for testing Cloudflare/WebView/QuickJS-backed extensions

---

## Local Setup

1. Clone the repository:

   ```bash
   git clone https://github.com/bubz727/Dmanga.git
   cd Dmanga
   ```

2. Build the Kotlin/JVM extension runner fat JAR:

   ```powershell
   # Windows
   cd runner
   .\gradlew.bat test shadowJar
   cd ..
   ```

   ```bash
   # Linux / macOS
   cd runner && ./gradlew test shadowJar && cd ..
   ```

   This generates `runner/build/libs/dmanga-runner.jar`, which `dmanga` discovers automatically in dev mode.

3. Verify your local environment:

   ```bash
   cargo run -- doctor
   ```

4. Run TUI or CLI:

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

# Kotlin runner tests and fat JAR build
cd runner && ./gradlew test shadowJar --no-daemon
```
