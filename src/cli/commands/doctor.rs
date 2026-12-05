use std::path::Path;

use anyhow::Result;
use tokio::process::Command;

use crate::bridge::{JvmSidecar, discover_java_binary, discover_runner_jar};
use crate::cdp::browser::discover_chromium_browser;
use crate::cli::commands::update::{VersionCheck, check_version_quick};
use crate::cli::ui::spinner::Spinner;
use crate::repo::ExtensionStore;

/// Runs environment and runtime diagnostics (`dmanga doctor`).
pub async fn handle(store: &ExtensionStore, runner_override: Option<&Path>) -> Result<()> {
    // 0. Dmanga version & quick update check
    let ver_spinner = Spinner::start("Checking Dmanga version...");
    let ver_status = check_version_quick().await;
    ver_spinner.finish();
    match ver_status {
        VersionCheck::UpToDate { current } => {
            println!("[OK]   Dmanga version : v{current} (up-to-date)");
        }
        VersionCheck::UpdateAvailable { current, latest } => {
            println!(
                "[WARN] Dmanga version : v{current} (update available: {latest} - run 'dmanga update')"
            );
        }
        VersionCheck::Unavailable { current } => {
            println!("[OK]   Dmanga version : v{current}");
        }
    }

    // 1. Data directory check
    match store.paths().ensure_dirs().await {
        Ok(()) => println!("[OK]   Data directory : {}", store.paths().root().display()),
        Err(e) => println!("[FAIL] Data directory : {e}"),
    }

    // 2. Java JRE check
    let java_bin = discover_java_binary();
    let java_spinner = Spinner::start("Checking Java runtime...");
    let java_res = Command::new(&java_bin).arg("-version").output().await;
    java_spinner.finish();
    match java_res {
        Ok(out) if out.status.success() => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let first_line = stderr.lines().next().unwrap_or("java detected").trim();
            println!(
                "[OK]   Java runtime   : {first_line} ({})",
                java_bin.display()
            );
        }
        Ok(out) => println!(
            "[FAIL] Java runtime   : {} exited with {}",
            java_bin.display(),
            out.status
        ),
        Err(e) => println!(
            "[FAIL] Java runtime   : {} not found ({e})",
            java_bin.display()
        ),
    }

    // 3. Runner JAR & Sidecar ping check
    let runner_jar = runner_override
        .map(Path::to_path_buf)
        .or_else(discover_runner_jar);
    match runner_jar {
        Some(jar) if jar.is_file() => {
            println!("[OK]   Runner JAR     : {}", jar.display());
            let spinner = Spinner::start("Checking JVM sidecar...");
            let spawn_res = JvmSidecar::spawn_quiet(&jar, Some(&store.paths().prefs_dir()), None);
            match spawn_res {
                Ok(sidecar) => {
                    let ping_res = sidecar.ping().await;
                    sidecar.shutdown().await;
                    spinner.finish();
                    match ping_res {
                        Ok(ping) => println!(
                            "[OK]   JVM sidecar    : status={} jvm={} extLib={}",
                            ping.status, ping.jvm_version, ping.ext_lib
                        ),
                        Err(e) => println!("[FAIL] JVM sidecar    : ping failed ({e})"),
                    }
                }
                Err(e) => {
                    spinner.finish();
                    println!("[FAIL] JVM sidecar    : spawn failed ({e})");
                }
            }
        }
        Some(jar) => println!(
            "[FAIL] Runner JAR     : file not found at {}",
            jar.display()
        ),
        None => println!(
            "[FAIL] Runner JAR     : dmanga-runner.jar not found (build with 'runner/gradlew shadowJar' or pass --runner-jar)"
        ),
    }

    // 4. Local catalog & installed extensions check
    match store.load_catalog().await {
        Ok(index) => println!(
            "[OK]   Repo catalog   : '{}' ({} extensions cached)",
            index.name,
            index.extension_list.extensions.len()
        ),
        Err(_) => println!("[WARN] Repo catalog   : not synced yet (run 'dmanga ext sync')"),
    }

    match store.load_installed().await {
        Ok(reg) => println!(
            "[OK]   Installed exts : {} extension(s)",
            reg.extensions.len()
        ),
        Err(e) => println!("[FAIL] Installed exts : failed to read registry ({e})"),
    }

    // 5. Chromium CDP browser check
    match discover_chromium_browser() {
        Some(path) => println!("[OK]   CDP browser    : {}", path.display()),
        None => println!(
            "[WARN] CDP browser    : no Brave/Chrome/Edge found (set DMANGA_BROWSER_PATH for Cloudflare/WebView)"
        ),
    }

    Ok(())
}
