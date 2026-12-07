use std::path::Path;
use std::sync::Arc;

use serde_json::json;

use crate::providers::keiyoushi::JvmSidecar;
use crate::providers::keiyoushi::protocol::{
    ChaptersResult, FetchImageResult, FiltersResult, LoadExtResult, PagesResult,
};
use crate::error::Result;
use crate::model::{Chapter, FilterItem, Manga, MangasPage, Page, SourceInfo};
use crate::providers::ExtensionProvider;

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
        self.sidecar
            .track_loaded_extension(pkg, artifact_path)
            .await;
        Ok(res.sources)
    }

    async fn popular(&self, source_id: &str, page: u32) -> Result<MangasPage> {
        self.sidecar
            .call(
                "source.popular",
                json!({
                    "sourceId": source_id,
                    "page": page,
                }),
            )
            .await
    }

    async fn latest(&self, source_id: &str, page: u32) -> Result<MangasPage> {
        self.sidecar
            .call(
                "source.latest",
                json!({
                    "sourceId": source_id,
                    "page": page,
                }),
            )
            .await
    }

    async fn filters(&self, source_id: &str) -> Result<Vec<FilterItem>> {
        let res: FiltersResult = self
            .sidecar
            .call(
                "source.filters",
                json!({
                    "sourceId": source_id,
                }),
            )
            .await?;
        Ok(res.filters)
    }

    async fn search(
        &self,
        source_id: &str,
        query: &str,
        page: u32,
        filters: &[FilterItem],
    ) -> Result<MangasPage> {
        let mut params = json!({
            "sourceId": source_id,
            "query": query,
            "page": page,
        });
        if !filters.is_empty()
            && let Some(map) = params.as_object_mut()
        {
            map.insert("filters".to_string(), json!(filters));
        }
        self.sidecar.call("source.search", params).await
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

    async fn pages(&self, source_id: &str, chapter: &Chapter) -> Result<Vec<Page>> {
        let res: PagesResult = self
            .sidecar
            .call(
                "source.pages",
                json!({
                    "sourceId": source_id,
                    "chapterUrl": chapter.url,
                    "memo": chapter.memo,
                }),
            )
            .await?;
        Ok(res.pages)
    }

    async fn fetch_image(&self, source_id: &str, page: &Page, dest_path: &Path) -> Result<u64> {
        let image_url = page.image_url.as_deref().unwrap_or(&page.url);
        let res: FetchImageResult = self
            .sidecar
            .call(
                "source.fetchImage",
                json!({
                    "sourceId": source_id,
                    "index": page.index,
                    "pageUrl": page.url,
                    "imageUrl": image_url,
                    "destPath": dest_path.to_string_lossy(),
                }),
            )
            .await?;
        Ok(res.bytes)
    }
}
