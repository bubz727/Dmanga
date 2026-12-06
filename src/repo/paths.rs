use std::path::{Path, PathBuf};

use directories::ProjectDirs;

use crate::error::{DmangaError, Result};

/// Resolves and initializes standard application data directories.
///
/// Layout:
/// - `<data_dir>/repo/`       (`index.json`, `index.etag`, `installed.json`)
/// - `<data_dir>/extensions/` (downloaded `.jar` extension artifacts)
/// - `<data_dir>/prefs/`      (persistent `SharedPreferences` JSON files per package)
/// - `<data_dir>/cookies/`    (persistent cookies and CF clearance storage)
#[derive(Debug, Clone)]
pub struct AppPaths {
    root: PathBuf,
}

impl AppPaths {
    /// Resolves the application data directory, honoring `DMANGA_DATA_DIR` when set.
    ///
    /// - In debug/dev builds (`cfg!(debug_assertions)`), defaults to `<repo>/.dmanga-dev` so local
    ///   development never pollutes the installed user data directory.
    /// - In release builds, resolves to the OS data directory (`%LOCALAPPDATA%\Dmanga\data` on
    ///   Windows). If an older installation exists at `%LOCALAPPDATA%\dmanga\Dmanga\data` and the
    ///   new location is still empty, existing state is migrated once.
    pub fn resolve() -> Result<Self> {
        let custom = std::env::var("DMANGA_DATA_DIR").ok();
        let root = resolve_root(custom.as_deref(), cfg!(debug_assertions));
        Ok(Self { root })
    }

    /// Creates an [AppPaths] rooted at an explicit directory (primarily for tests).
    pub fn from_root(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn repo_dir(&self) -> PathBuf {
        self.root.join("repo")
    }

    pub fn index_json(&self) -> PathBuf {
        self.repo_dir().join("index.json")
    }

    pub fn index_etag(&self) -> PathBuf {
        self.repo_dir().join("index.etag")
    }

    pub fn installed_json(&self) -> PathBuf {
        self.repo_dir().join("installed.json")
    }

    pub fn extensions_dir(&self) -> PathBuf {
        self.root.join("extensions")
    }

    pub fn prefs_dir(&self) -> PathBuf {
        self.root.join("prefs")
    }

    pub fn cookies_dir(&self) -> PathBuf {
        self.root.join("cookies")
    }

    pub fn themes_dir(&self) -> PathBuf {
        self.root.join("themes")
    }

    pub fn config_json(&self) -> PathBuf {
        self.root.join("config.json")
    }

    /// Ensures all required subdirectories exist on disk.
    pub async fn ensure_dirs(&self) -> Result<()> {
        tokio::fs::create_dir_all(self.repo_dir()).await?;
        tokio::fs::create_dir_all(self.extensions_dir()).await?;
        tokio::fs::create_dir_all(self.prefs_dir()).await?;
        tokio::fs::create_dir_all(self.cookies_dir()).await?;
        tokio::fs::create_dir_all(self.themes_dir()).await?;
        Ok(())
    }
}

/// Resolves the root data directory from an optional `DMANGA_DATA_DIR` override and build mode.
fn resolve_root(custom_env: Option<&str>, is_dev: bool) -> PathBuf {
    if let Some(custom) = custom_env.map(str::trim).filter(|s| !s.is_empty()) {
        return PathBuf::from(custom);
    }

    if is_dev {
        return PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".dmanga-dev");
    }

    let root = ProjectDirs::from("", "", "Dmanga")
        .map(|dirs| dirs.data_local_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from(".dmanga"));

    if let Some(legacy_dirs) = ProjectDirs::from("io", "dmanga", "Dmanga") {
        let legacy_root = legacy_dirs.data_local_dir();
        if legacy_root != root {
            let _ = migrate_legacy_data_dir(legacy_root, &root);
        }
    }

    root
}

/// Atomically writes bytes to `target` via a sibling `.tmp` file to prevent partial/corrupted state.
///
/// On Windows, `rename` fails if the destination already exists unless replaced; we write to a
/// unique temporary sibling, flush, and replace cleanly.
pub async fn write_atomic(target: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = target.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }

    let file_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("artifact");
    let tmp_path = target.with_file_name(format!("{file_name}.tmp"));

    tokio::fs::write(&tmp_path, bytes).await?;

    // Windows rename does not overwrite existing files atomically via std::fs::rename when target exists.
    #[cfg(windows)]
    if tokio::fs::try_exists(target).await.unwrap_or(false) {
        tokio::fs::remove_file(target).await?;
    }

    tokio::fs::rename(&tmp_path, target)
        .await
        .map_err(DmangaError::Io)
}

/// One-time migration from the legacy `io/dmanga/Dmanga/data` layout into `Dmanga/data`.
///
/// Only runs when `legacy` exists and `target` has not yet been populated with application state.
/// Never overwrites files that already exist in `target`.
fn migrate_legacy_data_dir(legacy: &Path, target: &Path) -> std::io::Result<bool> {
    if !legacy.is_dir() {
        return Ok(false);
    }

    let target_has_state = target.join("repo").join("installed.json").is_file()
        || target.join("config.json").is_file();
    if target_has_state {
        return Ok(false);
    }

    if !target.exists() {
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if std::fs::rename(legacy, target).is_ok() {
            cleanup_empty_legacy_parents(legacy);
            return Ok(true);
        }
    }

    std::fs::create_dir_all(target)?;
    merge_dir_non_destructive(legacy, target)?;
    cleanup_empty_legacy_parents(legacy);
    Ok(true)
}

fn merge_dir_non_destructive(src: &Path, dst: &Path) -> std::io::Result<()> {
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());
        let file_type = entry.file_type()?;

        if file_type.is_dir() {
            std::fs::create_dir_all(&dst_path)?;
            merge_dir_non_destructive(&src_path, &dst_path)?;
            let _ = std::fs::remove_dir(&src_path);
        } else if !dst_path.exists() && std::fs::rename(&src_path, &dst_path).is_err() {
            std::fs::copy(&src_path, &dst_path)?;
            let _ = std::fs::remove_file(&src_path);
        }
    }
    Ok(())
}

fn cleanup_empty_legacy_parents(legacy: &Path) {
    let _ = std::fs::remove_dir(legacy);
    if let Some(app_dir) = legacy.parent() {
        let _ = std::fs::remove_dir(app_dir);
        if let Some(org_dir) = app_dir.parent() {
            let _ = std::fs::remove_dir(org_dir);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dev_mode_uses_isolated_repo_data_dir() {
        let resolved = resolve_root(None, true);
        assert_eq!(
            resolved,
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".dmanga-dev")
        );
    }

    #[test]
    fn custom_env_overrides_dev_and_release_modes() {
        let custom = PathBuf::from("/tmp/dmanga-custom");
        let custom_str = custom.to_string_lossy();
        assert_eq!(resolve_root(Some(&custom_str), true), custom);
        assert_eq!(resolve_root(Some(&custom_str), false), custom);
        assert_eq!(
            resolve_root(Some("   "), true),
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".dmanga-dev")
        );
    }

    #[test]
    fn windows_default_path_omits_duplicate_org_segment() {
        let dirs = ProjectDirs::from("", "", "Dmanga").expect("project dirs");
        let path = dirs.data_local_dir();
        #[cfg(windows)]
        {
            let rendered = path.to_string_lossy();
            assert!(
                rendered.ends_with(r"\Dmanga\data"),
                "expected path ending with \\Dmanga\\data, got {rendered}"
            );
            assert!(
                !rendered.contains(r"\dmanga\Dmanga\"),
                "path should not contain duplicate org segment: {rendered}"
            );
        }
        let _ = path;
    }

    #[test]
    fn migrates_legacy_data_directory_into_new_root() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let legacy = tmp.path().join("dmanga").join("Dmanga").join("data");
        let target = tmp.path().join("Dmanga").join("data");

        std::fs::create_dir_all(legacy.join("repo")).expect("create repo");
        std::fs::create_dir_all(legacy.join("extensions")).expect("create extensions");
        std::fs::write(legacy.join("repo").join("installed.json"), b"{}").expect("write installed");
        std::fs::write(legacy.join("config.json"), b"{\"theme_index\":1}").expect("write config");
        std::fs::write(legacy.join("extensions").join("test.jar"), b"PK\x03\x04").expect("write jar");

        let migrated = migrate_legacy_data_dir(&legacy, &target).expect("migrate");
        assert!(migrated);
        assert!(target.join("repo").join("installed.json").is_file());
        assert!(target.join("config.json").is_file());
        assert!(target.join("extensions").join("test.jar").is_file());
        assert!(!legacy.exists());
    }

    #[test]
    fn skips_migration_when_target_already_has_state() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let legacy = tmp.path().join("dmanga").join("Dmanga").join("data");
        let target = tmp.path().join("Dmanga").join("data");

        std::fs::create_dir_all(&legacy).expect("create legacy");
        std::fs::write(legacy.join("config.json"), b"old").expect("write old");
        std::fs::create_dir_all(&target).expect("create target");
        std::fs::write(target.join("config.json"), b"new").expect("write new");

        let migrated = migrate_legacy_data_dir(&legacy, &target).expect("migrate");
        assert!(!migrated);
        assert_eq!(
            std::fs::read_to_string(target.join("config.json")).expect("read new"),
            "new"
        );
    }
}
