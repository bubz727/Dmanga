use std::process::{Command, Stdio};

use crate::cdp::browser::discover_chromium_browser;
use crate::error::{DmangaError, Result};

/// Launches the local chapter reader URL in a minimal, chromeless application window.
///
/// Prefers a local Chromium-based browser (`Brave`, `Chrome`, `Edge`, or `DMANGA_BROWSER_PATH`)
/// with `--app=<url>` so the reader behaves like a dedicated lightweight desktop viewer without
/// browser tabs or address chrome. Falls back to the OS default browser if no Chromium binary is
/// detected.
pub fn open_reader_window(url: &str) -> Result<String> {
    open_reader_window_with_options(url, false)
}

/// Launches the local chapter reader URL in a minimal, chromeless application window,
/// optionally starting directly in native fullscreen mode (`--start-fullscreen`).
pub fn open_reader_window_with_options(url: &str, fullscreen: bool) -> Result<String> {
    if let Some(browser) = discover_chromium_browser() {
        let mut cmd = Command::new(&browser);
        cmd.arg(format!("--app={url}"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if fullscreen {
            cmd.arg("--start-fullscreen");
        } else {
            cmd.arg("--window-size=1100,900");
        }

        if cmd.spawn().is_ok() {
            let name = browser
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("chromium");
            let suffix = if fullscreen { " [fullscreen]" } else { "" };
            return Ok(format!("Opened reader app ({name}){suffix}"));
        }
    }

    open_in_default_browser(url)?;
    Ok("Opened reader in default browser".to_string())
}

fn open_in_default_browser(url: &str) -> Result<()> {
    #[cfg(windows)]
    let mut cmd = {
        let mut c = Command::new("cmd");
        c.args(["/C", "start", "", url]);
        c
    };

    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = Command::new("open");
        c.arg(url);
        c
    };

    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = {
        let mut c = Command::new("xdg-open");
        c.arg(url);
        c
    };

    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| DmangaError::Reader(format!("failed to launch browser for reader: {e}")))?;

    Ok(())
}
