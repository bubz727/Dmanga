use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::repo::paths::AppPaths;

/// Uninstalls Dmanga from the local system, optionally purging cached data/extensions.
///
/// Safety invariants:
/// - Never deletes Cargo dev build directories (`target/debug` or `target/release`).
/// - Never touches the user's manga `downloads/` directory.
/// - Prompts for explicit `[y/N]` confirmation unless `assume_yes` is true.
pub async fn handle(paths: &AppPaths, purge_data: bool, assume_yes: bool) -> Result<()> {
    let exe_path = current_exe_clean()?;
    let install_dir = exe_path
        .parent()
        .context("could not determine current executable directory")?
        .to_path_buf();

    if is_cargo_dev_dir(&install_dir) {
        bail!(
            "refusing to uninstall a dev build in '{}'; run this command from an installed Dmanga binary or use uninstall.ps1 / uninstall.sh",
            install_dir.display()
        );
    }

    let data_dir = resolve_purge_root(paths);
    let unix_symlink = detect_unix_symlink(&exe_path);

    println!("The following items will be removed:");
    println!("  Install directory : {}", install_dir.display());
    if let Some(ref link) = unix_symlink {
        println!("  Symlink           : {}", link.display());
    }
    #[cfg(windows)]
    println!("  User PATH entry   : {}", install_dir.display());
    if purge_data {
        println!("  App data directory: {}", data_dir.display());
    } else {
        println!(
            "  App data directory: kept ({}) (pass --purge to remove)",
            data_dir.display()
        );
    }
    println!("  Manga downloads   : kept (never deleted by uninstall)");

    if !assume_yes {
        print!("\nProceed with uninstall? [y/N]: ");
        std::io::stdout().flush()?;
        let mut answer = String::new();
        std::io::stdin().read_line(&mut answer)?;
        let trimmed = answer.trim();
        if !trimmed.eq_ignore_ascii_case("y") && !trimmed.eq_ignore_ascii_case("yes") {
            println!("Uninstall cancelled.");
            return Ok(());
        }
    }

    if purge_data && data_dir.exists() {
        std::fs::remove_dir_all(&data_dir)
            .with_context(|| format!("failed to remove data directory '{}'", data_dir.display()))?;
        println!("Removed app data: {}", data_dir.display());
    }

    #[cfg(windows)]
    {
        remove_from_windows_user_path(&install_dir).await?;
        schedule_windows_self_delete(&install_dir)?;
        println!(
            "Uninstalling Dmanga from '{}'. Close this terminal or open a new one to refresh PATH.",
            install_dir.display()
        );
    }

    #[cfg(not(windows))]
    {
        if let Some(link) = unix_symlink
            && link.symlink_metadata().is_ok()
        {
            std::fs::remove_file(&link)
                .with_context(|| format!("failed to remove symlink '{}'", link.display()))?;
            println!("Removed symlink: {}", link.display());
        }
        std::fs::remove_dir_all(&install_dir).with_context(|| {
            format!(
                "failed to remove install directory '{}'",
                install_dir.display()
            )
        })?;
        println!("Removed Dmanga from '{}'.", install_dir.display());
    }

    Ok(())
}

/// Resolves the parent app-data directory to purge (e.g. `%LOCALAPPDATA%\Dmanga` when `paths.root()`
/// ends with `data`, so no empty wrapper folder is left behind).
fn resolve_purge_root(paths: &AppPaths) -> PathBuf {
    let root = paths.root();
    if root
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("data"))
        && let Some(parent) = root.parent()
    {
        return parent.to_path_buf();
    }
    root.to_path_buf()
}

fn detect_unix_symlink(canonical_exe: &Path) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let _ = canonical_exe;
        None
    }

    #[cfg(not(windows))]
    {
        let raw_exe = std::env::current_exe().ok()?;
        if raw_exe != canonical_exe
            && raw_exe
                .symlink_metadata()
                .map(|m| m.file_type().is_symlink())
                .unwrap_or(false)
        {
            return Some(raw_exe);
        }
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let candidates = [
            home.map(|h| h.join(".local").join("bin").join("dmanga")),
            Some(PathBuf::from("/usr/local/bin/dmanga")),
        ];
        for cand in candidates.into_iter().flatten() {
            if let Ok(target) = std::fs::canonicalize(&cand)
                && target == canonical_exe
            {
                return Some(cand);
            }
        }
        None
    }
}

#[cfg(windows)]
async fn remove_from_windows_user_path(install_dir: &Path) -> Result<()> {
    let target = install_dir.to_string_lossy().replace('\'', "''");
    let script = format!(
        "$target = '{target}'.TrimEnd('\\'); \
         $p = [Environment]::GetEnvironmentVariable('Path', 'User'); \
         if ($p) {{ \
             $kept = $p -split ';' | Where-Object {{ $_.Trim() -ne '' -and $_.Trim().TrimEnd('\\') -ine $target }}; \
             [Environment]::SetEnvironmentVariable('Path', ($kept -join ';'), 'User') \
         }}"
    );
    let status = tokio::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .status()
        .await
        .context("failed to update Windows User PATH")?;
    if !status.success() {
        bail!("PowerShell failed to update User PATH (exit status: {status})");
    }
    Ok(())
}

#[cfg(windows)]
fn schedule_windows_self_delete(install_dir: &Path) -> Result<()> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const DETACHED_PROCESS: u32 = 0x0000_0008;

    let dir_str = install_dir.to_string_lossy();
    let cmd_arg = format!("ping 127.0.0.1 -n 2 >NUL & rmdir /S /Q \"{dir_str}\"");
    Command::new("cmd")
        .args(["/C", &cmd_arg])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS)
        .spawn()
        .context("failed to schedule directory cleanup after exit")?;
    Ok(())
}

fn current_exe_clean() -> Result<PathBuf> {
    let exe = std::env::current_exe().context("could not resolve current executable path")?;
    let resolved = std::fs::canonicalize(&exe).unwrap_or(exe);
    #[cfg(windows)]
    {
        let s = resolved.to_string_lossy();
        if let Some(stripped) = s.strip_prefix(r"\\?\") {
            return Ok(PathBuf::from(stripped));
        }
    }
    Ok(resolved)
}

fn is_cargo_dev_dir(dir: &Path) -> bool {
    let Some(name) = dir.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let Some(parent_name) = dir
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
    else {
        return false;
    };
    parent_name.eq_ignore_ascii_case("target")
        && (name.eq_ignore_ascii_case("debug") || name.eq_ignore_ascii_case("release"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn purge_root_strips_trailing_data_segment() {
        let base = PathBuf::from("Users").join("me").join("Dmanga");
        let paths = AppPaths::from_root(base.join("data"));
        assert_eq!(resolve_purge_root(&paths), base);

        let custom_root = PathBuf::from("custom").join("dmanga_state");
        let custom = AppPaths::from_root(custom_root.clone());
        assert_eq!(resolve_purge_root(&custom), custom_root);
    }

    #[test]
    fn protects_cargo_dev_directories() {
        let debug_dir = PathBuf::from("repo").join("target").join("debug");
        let release_dir = PathBuf::from("repo").join("target").join("release");
        let install_dir = PathBuf::from("programs").join("Dmanga");
        assert!(is_cargo_dev_dir(&debug_dir));
        assert!(is_cargo_dev_dir(&release_dir));
        assert!(!is_cargo_dev_dir(&install_dir));
    }
}
