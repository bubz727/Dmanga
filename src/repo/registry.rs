use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::repo::paths::write_atomic;

/// Record of an extension `.jar` installed locally in `<data_dir>/extensions/`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledExtension {
    pub package_name: String,
    pub name: String,
    pub version_code: u64,
    pub version_name: String,
    pub extension_lib: String,
    pub jar_path: PathBuf,
    pub sha256: String,
}

/// Persistent local registry stored at `<data_dir>/repo/installed.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledRegistry {
    #[serde(default)]
    pub extensions: BTreeMap<String, InstalledExtension>,
}

impl InstalledRegistry {
    /// Loads `installed.json` if present, or returns an empty registry.
    pub async fn load(path: &Path) -> Result<Self> {
        if !tokio::fs::try_exists(path).await.unwrap_or(false) {
            return Ok(Self::default());
        }
        let raw = tokio::fs::read(path).await?;
        Ok(serde_json::from_slice(&raw)?)
    }

    /// Persists `installed.json` atomically.
    pub async fn save(&self, path: &Path) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(self)?;
        write_atomic(path, &bytes).await
    }
}
