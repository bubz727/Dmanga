pub mod paths;

pub use paths::AppPaths;

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::downloader::export::{ImageFormat, OutputFormat};
use crate::error::Result;
use crate::utils::fs::write_atomic;

/// Persistent user configuration stored atomically at `<data_dir>/config.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppConfig {
    /// Active TUI theme name (matched case-insensitively against built-in themes).
    pub theme: String,
    /// Root folder where downloaded manga chapters are saved.
    pub output_dir: PathBuf,
    /// Concurrent image download workers per chapter (`1..=32`).
    pub concurrency: usize,
    /// Maximum chapters downloaded concurrently in the TUI queue (`1..=8`).
    pub max_concurrent_chapters: usize,
    /// When true, existing downloaded pages are overwritten instead of skipped.
    pub force_redownload: bool,
    /// Default language filter in the Extensions tab (`all`, `en`, `ja`, `id`).
    pub default_lang: String,
    /// Optional filename prefix placed before the page number (e.g. `""` or `"page_"`).
    pub page_prefix: String,
    /// Minimum zero-padded digits for page numbers (`1..=6`, e.g. `3` -> `001`).
    pub page_padding: usize,
    /// Target image format for saved pages (`original`, `jpeg`, `png`, `webp`).
    pub image_format: ImageFormat,
    /// Chapter output container format (`folder`, `cbz`, `zip`, `sevenZ`, `pdf`).
    pub output_format: OutputFormat,
    /// When true, outdated installed Keiyoushi extensions are updated automatically on startup.
    pub auto_update_extensions: bool,
    /// When true, Dmanga checks and applies newer releases automatically in the background.
    pub auto_update_dmanga: bool,
    /// Ordered allowlist of extension names or package IDs searched by `dmanga go`.
    /// When empty, all locally installed extensions are searched.
    pub go_extensions: Vec<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            theme: "Mono".to_string(),
            output_dir: PathBuf::from("downloads"),
            concurrency: 10,
            max_concurrent_chapters: 2,
            force_redownload: false,
            default_lang: "all".to_string(),
            page_prefix: String::new(),
            page_padding: 3,
            image_format: ImageFormat::Original,
            output_format: OutputFormat::Folder,
            auto_update_extensions: false,
            auto_update_dmanga: false,
            go_extensions: Vec::new(),
        }
    }
}

impl AppConfig {
    /// Clamps numeric settings to safe runtime bounds.
    pub fn normalize(&mut self) {
        self.concurrency = self.concurrency.clamp(1, 32);
        self.max_concurrent_chapters = self.max_concurrent_chapters.clamp(1, 8);
        self.page_padding = self.page_padding.clamp(1, 6);
        if self.output_dir.as_os_str().is_empty() {
            self.output_dir = PathBuf::from("downloads");
        }
        let mut seen = std::collections::HashSet::new();
        self.go_extensions = self
            .go_extensions
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .filter(|s| seen.insert(s.to_ascii_lowercase()))
            .map(ToString::to_string)
            .collect();
    }

    /// Loads configuration from `path`, returning defaults when the file does not exist or is invalid.
    pub async fn load(path: &Path) -> Self {
        let Ok(bytes) = tokio::fs::read(path).await else {
            return Self::default();
        };
        let mut cfg = serde_json::from_slice::<Self>(&bytes).unwrap_or_default();
        cfg.normalize();
        cfg
    }

    /// Atomically writes configuration JSON to `path`.
    pub async fn save(&self, path: &Path) -> Result<()> {
        let mut normalized = self.clone();
        normalized.normalize();
        let bytes = serde_json::to_vec_pretty(&normalized)?;
        write_atomic(path, &bytes).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn roundtrip_and_clamp_config() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("config.json");

        let mut cfg = AppConfig {
            theme: "Nord".to_string(),
            output_dir: PathBuf::from("my_manga"),
            concurrency: 99,
            max_concurrent_chapters: 0,
            force_redownload: true,
            default_lang: "id".to_string(),
            page_prefix: "p_".to_string(),
            page_padding: 12,
            image_format: ImageFormat::Webp,
            output_format: OutputFormat::Cbz,
            auto_update_extensions: true,
            auto_update_dmanga: true,
            go_extensions: vec![
                " mangadex ".to_string(),
                "komikcast".to_string(),
                "MangaDex".to_string(),
            ],
        };
        cfg.save(&path).await.expect("save");

        let loaded = AppConfig::load(&path).await;
        assert_eq!(loaded.theme, "Nord");
        assert_eq!(loaded.output_dir, PathBuf::from("my_manga"));
        assert_eq!(loaded.concurrency, 32);
        assert_eq!(loaded.max_concurrent_chapters, 1);
        assert!(loaded.force_redownload);
        assert_eq!(loaded.default_lang, "id");
        assert_eq!(loaded.page_prefix, "p_");
        assert_eq!(loaded.page_padding, 6);
        assert_eq!(loaded.image_format, ImageFormat::Webp);
        assert_eq!(loaded.output_format, OutputFormat::Cbz);
        assert!(loaded.auto_update_extensions);
        assert!(loaded.auto_update_dmanga);
        cfg.normalize();
        assert_eq!(cfg, loaded);
    }
}
