use std::path::Path;
use std::sync::Arc;

use serde_json::json;

use crate::bridge::JvmSidecar;
use crate::bridge::protocol::{ChaptersResult, LoadExtResult, PagesResult};
use crate::error::Result;
use crate::model::{Chapter, Manga, MangasPage, Page, SourceInfo};
use crate::provider::ExtensionProvider;

/// Keiyoushi extension backend implemented over [JvmSidecar].
pub struct KeiyoushiJvmProvider {
    sidecar: Arc<JvmSidecar>,
}

impl KeiyoushiJvmProvider {
    pub fn new(sidecar: Arc<JvmSidecar>) -> Self {
        Self { sidecar }
    }
}

impl ExtensionProvider for KeiyoushiJvmProvider {
    async fn load_extension(&self, pkg: &str, artifact_path: &Path) -> Result<Vec<SourceInfo>> {
        let res: LoadExtResult = self
            .sidecar
            .call(
                "ext.load",
                json!({
                    "pkg": pkg,
                    "jarPath": artifact_path.to_string_lossy(),
                }),
            )
            .await?;
        self.sidecar.track_loaded_extension(pkg, artifact_path).await;
        Ok(res.sources)
    }

    async fn search(&self, source_id: &str, query: &str, page: u32) -> Result<MangasPage> {
        self.sidecar
            .call(
                "source.search",
                json!({
                    "sourceId": source_id,
                    "query": query,
                    "page": page,
                }),
            )
            .await
    }

    async fn manga_details(&self, source_id: &str, manga_url: &str) -> Result<Manga> {
        self.sidecar
            .call(
                "source.mangaDetails",
                json!({
                    "sourceId": source_id,
                    "mangaUrl": manga_url,
                }),
            )
            .await
    }

    async fn chapters(&self, source_id: &str, manga_url: &str) -> Result<Vec<Chapter>> {
        let res: ChaptersResult = self
            .sidecar
            .call(
                "source.chapters",
                json!({
                    "sourceId": source_id,
                    "mangaUrl": manga_url,
                }),
            )
            .await?;
        Ok(res.chapters)
    }

    async fn pages(&self, source_id: &str, chapter_url: &str) -> Result<Vec<Page>> {
        let res: PagesResult = self
            .sidecar
            .call(
                "source.pages",
                json!({
                    "sourceId": source_id,
                    "chapterUrl": chapter_url,
                }),
            )
            .await?;
        Ok(res.pages)
    }
}
