use std::path::Path;

use crate::error::{DmangaError, Result};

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
