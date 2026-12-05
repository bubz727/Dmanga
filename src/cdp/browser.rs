use std::path::PathBuf;

/// Locates a local Chromium-based browser executable (Brave, Chrome, Edge, Chromium).
/// Respects `DMANGA_BROWSER_PATH` override when set.
pub fn discover_chromium_browser() -> Option<PathBuf> {
    if let Ok(custom) = std::env::var("DMANGA_BROWSER_PATH") {
        let p = PathBuf::from(custom.trim());
        if p.is_file() {
            return Some(p);
        }
    }

    #[cfg(windows)]
    {
        let mut candidates: Vec<PathBuf> = vec![
            PathBuf::from(r"C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe"),
            PathBuf::from(
                r"C:\Program Files (x86)\BraveSoftware\Brave-Browser\Application\brave.exe",
            ),
            PathBuf::from(r"C:\Program Files\Google\Chrome\Application\chrome.exe"),
            PathBuf::from(r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe"),
            PathBuf::from(r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"),
            PathBuf::from(r"C:\Program Files\Microsoft\Edge\Application\msedge.exe"),
        ];

        if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
            let base = PathBuf::from(local_app_data);
            candidates.push(base.join(r"BraveSoftware\Brave-Browser\Application\brave.exe"));
            candidates.push(base.join(r"Google\Chrome\Application\chrome.exe"));
            candidates.push(base.join(r"Microsoft\Edge\Application\msedge.exe"));
            candidates.push(base.join(r"Chromium\Application\chrome.exe"));
        }

        for candidate in candidates {
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        let app_suffixes = [
            "Brave Browser.app/Contents/MacOS/Brave Browser",
            "Google Chrome.app/Contents/MacOS/Google Chrome",
            "Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
            "Chromium.app/Contents/MacOS/Chromium",
            "Vivaldi.app/Contents/MacOS/Vivaldi",
        ];
        for suffix in app_suffixes {
            let sys_path = PathBuf::from("/Applications").join(suffix);
            if sys_path.is_file() {
                return Some(sys_path);
            }
            if let Some(home) = std::env::var_os("HOME") {
                let user_path = PathBuf::from(home).join("Applications").join(suffix);
                if user_path.is_file() {
                    return Some(user_path);
                }
            }
        }
    }

    #[cfg(not(windows))]
    {
        for name in [
            "brave",
            "brave-browser",
            "google-chrome-stable",
            "google-chrome",
            "chromium",
            "chromium-browser",
            "microsoft-edge",
            "vivaldi",
        ] {
            if let Ok(out) = std::process::Command::new("which").arg(name).output()
                && out.status.success()
            {
                let path_str = String::from_utf8_lossy(&out.stdout).trim().to_string();
                let p = PathBuf::from(path_str);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }

    None
}
