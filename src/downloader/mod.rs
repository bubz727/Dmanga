pub mod export;
mod fetch;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use tokio::sync::Semaphore;

use crate::cdp::cookies::CookieStore;
use crate::downloader::export::{ImageFormat, OutputFormat, chapter_output_path, package_chapter};
use crate::downloader::fetch::{
    MAX_PAGE_RETRIES, fetch_and_save_page, fetch_direct_bytes, fetch_via_provider_bytes,
    find_existing_image, is_non_retryable_error,
};
use crate::error::{DmangaError, Result};
use crate::model::Page;
use crate::providers::ExtensionProvider;
use crate::utils::image::detect_image_extension;
use crate::utils::naming::format_page_stem;

static READER_TMP_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Configuration for downloading a chapter's pages.
#[derive(Debug, Clone)]
pub struct DownloadConfig {
    pub concurrency: usize,
    pub force: bool,
    pub via_provider: bool,
    pub page_prefix: String,
    pub page_padding: usize,
    pub image_format: ImageFormat,
    pub output_format: OutputFormat,
}

impl Default for DownloadConfig {
    fn default() -> Self {
        Self {
            concurrency: 10,
            force: false,
            via_provider: false,
            page_prefix: String::new(),
            page_padding: 3,
            image_format: ImageFormat::Original,
            output_format: OutputFormat::Folder,
        }
    }
}

/// Summary of a completed chapter download.
#[derive(Debug, Clone, Default)]
pub struct ChapterDownloadStats {
    pub total: usize,
    pub downloaded: usize,
    pub skipped: usize,
    pub failed: usize,
}

/// Backend-agnostic concurrent image downloader with dual-path fetching,
/// stall-aware streaming timeouts, adaptive 429 backoff, magic-byte validation,
/// and atomic `.part` resume semantics.
pub struct Downloader {
    http: reqwest::Client,
    cookie_store: Arc<CookieStore>,
}

impl Downloader {
    pub fn new(cookie_store: Arc<CookieStore>) -> Result<Self> {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(20))
            .pool_max_idle_per_host(16)
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
            .build()?;
        Ok(Self { http, cookie_store })
    }

    /// Fetches a single page's raw image bytes and detected extension (`jpg`, `png`, `webp`, etc.)
    /// without persisting to a chapter folder.
    ///
    /// Reuses the downloader's Cloudflare cookie store, custom headers, retry logic, and
    /// provider-shim fallback for descrambled or relative-URL images.
    pub async fn fetch_page_bytes<P: ExtensionProvider>(
        &self,
        provider: &P,
        source_id: &str,
        page: &Page,
    ) -> Result<(Vec<u8>, &'static str)> {
        let image_url = page.image_url.as_deref().unwrap_or(&page.url);
        let can_direct = !page.requires_provider_fetch
            && (image_url.starts_with("http://") || image_url.starts_with("https://"));
        let seq = READER_TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp_name = format!(
            "dmanga-reader-{}-{}-{}-{}.part",
            std::process::id(),
            seq,
            page.index,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        );
        let tmp_path = std::env::temp_dir().join(tmp_name);

        for attempt in 0..MAX_PAGE_RETRIES {
            let attempt_res = if can_direct {
                match fetch_direct_bytes(&self.http, &self.cookie_store, image_url, &page.headers)
                    .await
                {
                    Ok(bytes) => Ok(bytes),
                    Err(_) if attempt + 1 == MAX_PAGE_RETRIES => {
                        fetch_via_provider_bytes(provider, source_id, page, &tmp_path).await
                    }
                    Err(e) => Err(e),
                }
            } else {
                fetch_via_provider_bytes(provider, source_id, page, &tmp_path).await
            };
            let _ = tokio::fs::remove_file(&tmp_path).await;

            match attempt_res {
                Ok(bytes) => {
                    if let Some(ext) = detect_image_extension(&bytes) {
                        return Ok((bytes, ext));
                    }
                    if attempt + 1 == MAX_PAGE_RETRIES {
                        return Err(DmangaError::CorruptedArtifact(format!(
                            "page {} is not a valid image ({} bytes)",
                            page.index,
                            bytes.len()
                        )));
                    }
                }
                Err(e) => {
                    if is_non_retryable_error(&e) || attempt + 1 == MAX_PAGE_RETRIES {
                        return Err(e);
                    }
                }
            }

            let backoff_ms = 400u64 * (1u64 << attempt);
            tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
        }

        Err(DmangaError::CorruptedArtifact(format!(
            "exhausted retries for page {}",
            page.index
        )))
    }

    /// Downloads all `pages` into `chapter_dir` using a bounded worker pool.
    pub async fn download_chapter<P, F>(
        &self,
        provider: Arc<P>,
        source_id: &str,
        pages: &[Page],
        chapter_dir: &Path,
        config: &DownloadConfig,
        on_progress: F,
    ) -> Result<ChapterDownloadStats>
    where
        P: ExtensionProvider + 'static,
        F: Fn(usize, usize, &str) + Send + Sync + 'static,
    {
        let total = pages.len();
        if config.output_format != OutputFormat::Folder && !config.force {
            let archive_path = chapter_output_path(chapter_dir, config.output_format);
            if tokio::fs::try_exists(&archive_path).await.unwrap_or(false) {
                on_progress(total, total, "skipped");
                return Ok(ChapterDownloadStats {
                    total,
                    downloaded: 0,
                    skipped: total,
                    failed: 0,
                });
            }
        }

        tokio::fs::create_dir_all(chapter_dir).await?;

        let workers = config.concurrency.clamp(1, 32);
        let semaphore = Arc::new(Semaphore::new(workers));
        let downloaded = Arc::new(AtomicUsize::new(0));
        let skipped = Arc::new(AtomicUsize::new(0));
        let failed = Arc::new(AtomicUsize::new(0));
        let completed = Arc::new(AtomicUsize::new(0));
        let on_progress = Arc::new(on_progress);

        let mut handles = Vec::with_capacity(total);
        for (idx, page) in pages.iter().enumerate() {
            let permit = semaphore
                .clone()
                .acquire_owned()
                .await
                .map_err(|_| DmangaError::SidecarClosed)?;
            let http = self.http.clone();
            let cookies = Arc::clone(&self.cookie_store);
            let provider = Arc::clone(&provider);
            let source_id = source_id.to_string();
            let page = page.clone();
            let chapter_dir = chapter_dir.to_path_buf();
            let force = config.force;
            let via_provider = config.via_provider;
            let page_prefix = config.page_prefix.clone();
            let page_padding = config.page_padding;
            let image_format = config.image_format;
            let downloaded = Arc::clone(&downloaded);
            let skipped = Arc::clone(&skipped);
            let failed = Arc::clone(&failed);
            let completed = Arc::clone(&completed);
            let on_progress = Arc::clone(&on_progress);

            handles.push(tokio::spawn(async move {
                let _permit = permit;
                let stem = format_page_stem(idx + 1, total, &page_prefix, page_padding);

                if !force && find_existing_image(&chapter_dir, &stem).await.is_some() {
                    skipped.fetch_add(1, Ordering::Relaxed);
                    let done = completed.fetch_add(1, Ordering::Relaxed) + 1;
                    on_progress(done, total, "skipped");
                    return;
                }

                let res = fetch_and_save_page(
                    &http,
                    &cookies,
                    provider.as_ref(),
                    &source_id,
                    &page,
                    &chapter_dir,
                    &stem,
                    via_provider,
                    image_format,
                )
                .await;

                let done = completed.fetch_add(1, Ordering::Relaxed) + 1;
                match res {
                    Ok(()) => {
                        downloaded.fetch_add(1, Ordering::Relaxed);
                        on_progress(done, total, "ok");
                    }
                    Err(e) => {
                        failed.fetch_add(1, Ordering::Relaxed);
                        on_progress(done, total, &format!("failed: {e}"));
                    }
                }
            }));
        }

        for handle in handles {
            let _ = handle.await;
        }

        let failed_count = failed.load(Ordering::Relaxed);
        if config.output_format != OutputFormat::Folder && failed_count == 0 && total > 0 {
            let dir_owned = chapter_dir.to_path_buf();
            let fmt = config.output_format;
            tokio::task::spawn_blocking(move || package_chapter(&dir_owned, fmt))
                .await
                .map_err(|e| DmangaError::CorruptedArtifact(format!("packager panicked: {e}")))??;
        }

        Ok(ChapterDownloadStats {
            total,
            downloaded: downloaded.load(Ordering::Relaxed),
            skipped: skipped.load(Ordering::Relaxed),
            failed: failed_count,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Chapter, Manga, MangasPage, SourceInfo};

    struct MockProvider {
        payload: Vec<u8>,
    }

    impl ExtensionProvider for MockProvider {
        async fn load_extension(
            &self,
            _pkg: &str,
            _artifact_path: &Path,
        ) -> Result<Vec<SourceInfo>> {
            Ok(vec![])
        }
        async fn popular(&self, _source_id: &str, _page: u32) -> Result<MangasPage> {
            Ok(MangasPage {
                mangas: vec![],
                has_next_page: false,
            })
        }
        async fn latest(&self, _source_id: &str, _page: u32) -> Result<MangasPage> {
            Ok(MangasPage {
                mangas: vec![],
                has_next_page: false,
            })
        }
        async fn filters(&self, _source_id: &str) -> Result<Vec<crate::model::FilterItem>> {
            Ok(Vec::new())
        }
        async fn search(
            &self,
            _source_id: &str,
            _query: &str,
            _page: u32,
            _filters: &[crate::model::FilterItem],
        ) -> Result<MangasPage> {
            Ok(MangasPage {
                mangas: vec![],
                has_next_page: false,
            })
        }
        async fn manga_details(&self, _source_id: &str, _manga_url: &str) -> Result<Manga> {
            unreachable!()
        }
        async fn chapters(&self, _source_id: &str, _manga_url: &str) -> Result<Vec<Chapter>> {
            Ok(vec![])
        }
        async fn pages(&self, _source_id: &str, _chapter: &Chapter) -> Result<Vec<Page>> {
            Ok(vec![])
        }
        async fn fetch_image(
            &self,
            _source_id: &str,
            _page: &Page,
            dest_path: &Path,
        ) -> Result<u64> {
            tokio::fs::write(dest_path, &self.payload).await?;
            Ok(self.payload.len() as u64)
        }
    }

    #[tokio::test]
    async fn downloads_atomically_and_skips_existing_on_resume() {
        let tmp = tempfile::tempdir().unwrap();
        let cookies = Arc::new(CookieStore::load(tmp.path()).await.unwrap());
        let downloader = Downloader::new(cookies).unwrap();

        let mut png_bytes = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
        png_bytes.resize(32, 0xAB);

        let provider = Arc::new(MockProvider { payload: png_bytes });
        let pages = vec![
            Page {
                index: 0,
                url: "/p1".to_string(),
                image_url: Some("/data/p1.png".to_string()),
                headers: Default::default(),
                requires_provider_fetch: false,
            },
            Page {
                index: 1,
                url: "/p2".to_string(),
                image_url: Some("/data/p2.png".to_string()),
                headers: Default::default(),
                requires_provider_fetch: false,
            },
        ];

        let out_dir = tmp.path().join("ch1");
        let cfg = DownloadConfig::default();

        let first = downloader
            .download_chapter(
                Arc::clone(&provider),
                "1",
                &pages,
                &out_dir,
                &cfg,
                |_, _, _| {},
            )
            .await
            .unwrap();
        assert_eq!(first.downloaded, 2);
        assert_eq!(first.skipped, 0);
        assert_eq!(first.failed, 0);
        assert!(out_dir.join("001.png").is_file());
        assert!(out_dir.join("002.png").is_file());

        let second = downloader
            .download_chapter(
                Arc::clone(&provider),
                "1",
                &pages,
                &out_dir,
                &cfg,
                |_, _, _| {},
            )
            .await
            .unwrap();
        assert_eq!(second.downloaded, 0);
        assert_eq!(second.skipped, 2);
        assert_eq!(second.failed, 0);
    }
}
