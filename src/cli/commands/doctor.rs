use std::path::Path;

use anyhow::Result;
use tokio::process::Command;

use crate::cdp::browser::discover_chromium_browser;
use crate::cli::commands::update::{VersionCheck, check_version_quick};
use crate::cli::ui::spinner::Spinner;
use crate::cli::ui::style::{bold_green, bold_red, bold_yellow, cyan};
use crate::providers::haruneko::catalog::{
    HaruNekoCatalog, HaruNekoEnabledRegistry, discover_haruneko_catalog, discover_haruneko_engine,
};
use crate::providers::keiyoushi::store::ExtensionStore;
use crate::providers::keiyoushi::{JvmSidecar, discover_java_binary, discover_runner_jar};

/// Runs environment and runtime diagnostics (`dmanga doctor`).
pub async fn handle(store: &ExtensionStore, runner_override: Option<&Path>) -> Result<()> {
    let ok = bold_green("[OK]  ");
    let warn = bold_yellow("[WARN]");
    let fail = bold_red("[FAIL]");

    // 0. Dmanga version & quick update check
    let ver_spinner = Spinner::start("Checking Dmanga version...");
    let ver_status = check_version_quick().await;
    ver_spinner.finish();
    match ver_status {
        VersionCheck::UpToDate { current } => {
            println!("{ok} {} v{current} (up-to-date)", cyan("Dmanga version :"));
        }
        VersionCheck::UpdateAvailable { current, latest } => {
            println!(
                "{warn} {} v{current} (update available: {latest} - run 'dmanga update')",
                cyan("Dmanga version :")
            );
        }
        VersionCheck::Unavailable { current } => {
            println!("{ok} {} v{current}", cyan("Dmanga version :"));
        }
    }

    // 1. Data directory check
    match store.paths().ensure_dirs().await {
        Ok(()) => println!(
            "{ok} {} {}",
            cyan("Data directory :"),
            store.paths().root().display()
        ),
        Err(e) => println!("{fail} {} {e}", cyan("Data directory :")),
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
                "{ok} {} {first_line} ({})",
                cyan("Java runtime   :"),
                java_bin.display()
            );
        }
        Ok(out) => println!(
            "{fail} {} {} exited with {}",
            cyan("Java runtime   :"),
            java_bin.display(),
            out.status
        ),
        Err(e) => println!(
            "{fail} {} {} not found ({e})",
            cyan("Java runtime   :"),
            java_bin.display()
        ),
    }

    // 3. Runner JAR & Sidecar ping check
    let runner_jar = runner_override
        .map(Path::to_path_buf)
        .or_else(discover_runner_jar);
    match runner_jar {
        Some(jar) if jar.is_file() => {
            println!("{ok} {} {}", cyan("Runner JAR     :"), jar.display());
            let spinner = Spinner::start("Checking JVM sidecar...");
            let spawn_res = JvmSidecar::spawn_quiet(&jar, Some(&store.paths().prefs_dir()), None);
            match spawn_res {
                Ok(sidecar) => {
                    let ping_res = sidecar.ping().await;
                    sidecar.shutdown().await;
                    spinner.finish();
                    match ping_res {
                        Ok(ping) => println!(
                            "{ok} {} status={} jvm={} extLib={}",
                            cyan("JVM sidecar    :"),
                            ping.status,
                            ping.jvm_version,
                            ping.ext_lib
                        ),
                        Err(e) => println!("{fail} {} ping failed ({e})", cyan("JVM sidecar    :")),
                    }
                }
                Err(e) => {
                    spinner.finish();
                    println!("{fail} {} spawn failed ({e})", cyan("JVM sidecar    :"));
                }
            }
        }
        Some(jar) => println!(
            "{fail} {} file not found at {}",
            cyan("Runner JAR     :"),
            jar.display()
        ),
        None => println!(
            "{fail} {} keiyoushi-engine.jar not found (build with 'engines/keiyoushi/gradlew shadowJar' or pass --runner-jar)",
            cyan("Runner JAR     :")
        ),
    }

    // 4. Local catalog & installed extensions check
    match store.load_catalog().await {
        Ok(index) => println!(
            "{ok} {} '{}' ({} extensions cached)",
            cyan("Repo catalog   :"),
            index.name,
            index.extension_list.extensions.len()
        ),
        Err(_) => println!(
            "{warn} {} not synced yet (run 'dmanga ext sync')",
            cyan("Repo catalog   :")
        ),
    }

    match store.load_installed().await {
        Ok(reg) => println!(
            "{ok} {} {} extension(s)",
            cyan("Installed exts :"),
            reg.extensions.len()
        ),
        Err(e) => println!(
            "{fail} {} failed to read registry ({e})",
            cyan("Installed exts :")
        ),
    }

    // 5. HaruNeko backend check
    match discover_haruneko_engine(store.paths().root()) {
        Some(path) => println!("{ok} {} {}", cyan("HaruNeko engine:"), path.display()),
        None => println!(
            "{warn} {} haruneko-engine.js not found (optional; build in engines/haruneko)",
            cyan("HaruNeko engine:")
        ),
    }

    match discover_haruneko_catalog(store.paths().root()) {
        Some(path) => match HaruNekoCatalog::load(&path).await {
            Ok(cat) => {
                let enabled_count =
                    HaruNekoEnabledRegistry::load(&store.paths().haruneko_enabled_json())
                        .await
                        .map(|r| r.sites.len())
                        .unwrap_or(0);
                println!(
                    "{ok} {} {} website(s) ({} enabled)",
                    cyan("HaruNeko sites :"),
                    cat.websites.len(),
                    enabled_count
                );
            }
            Err(e) => println!(
                "{warn} {} failed to parse catalog ({e})",
                cyan("HaruNeko sites :")
            ),
        },
        None => println!(
            "{warn} {} haruneko-catalog.json not found",
            cyan("HaruNeko sites :")
        ),
    }

    // 6. Chromium CDP browser check
    match discover_chromium_browser() {
        Some(path) => println!("{ok} {} {}", cyan("CDP browser    :"), path.display()),
        None => println!(
            "{warn} {} no Brave/Chrome/Edge found (set DMANGA_BROWSER_PATH for Cloudflare/WebView)",
            cyan("CDP browser    :")
        ),
    }

    Ok(())
}
