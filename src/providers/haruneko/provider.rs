use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use tokio::sync::RwLock;

use crate::error::{DmangaError, Result};
use crate::model::{Chapter, FilterItem, Manga, MangaStatus, MangasPage, Page, SourceInfo};
use crate::providers::ExtensionProvider;
use crate::providers::haruneko::proxy::base64_decode;
use crate::providers::haruneko::runtime::{HaruNekoManga, HaruNekoRuntime};
use crate::utils::filter::extract_number_from_name;
use crate::utils::fs::write_atomic;

const PAGE_SIZE: usize = 30;
const DISK_CACHE_TTL: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Clone)]
struct ChapterMeta {
    manga_id: String,
    manga_title: String,
    chapter_title: String,
}

/// Backend-agnostic [`ExtensionProvider`] implementation powered by HaruNeko's headless
/// Chromium CDP runtime (`HaruNekoRuntime`).
pub struct HaruNekoProvider {
    runtime: Arc<HaruNekoRuntime>,
    cache_dir: Option<PathBuf>,
    manga_cache: RwLock<HashMap<String, Vec<HaruNekoManga>>>,
    /// Maps `(source_id, chapter_url)` -> [`ChapterMeta`] for `pages`/`fetch_image`.
    chapter_meta: RwLock<HashMap<(String, String), ChapterMeta>>,
}

impl HaruNekoProvider {
    pub fn new(runtime: Arc<HaruNekoRuntime>) -> Self {
        Self {
            runtime,
            cache_dir: None,
            manga_cache: RwLock::new(HashMap::new()),
            chapter_meta: RwLock::new(HashMap::new()),
        }
    }

    pub fn with_cache_dir(runtime: Arc<HaruNekoRuntime>, cache_dir: PathBuf) -> Self {
        Self {
            runtime,
            cache_dir: Some(cache_dir),
            manga_cache: RwLock::new(HashMap::new()),
            chapter_meta: RwLock::new(HashMap::new()),
        }
    }

    fn disk_cache_path(&self, source_id: &str) -> Option<PathBuf> {
        let dir = self.cache_dir.as_ref()?;
        let safe_id: String = source_id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        Some(dir.join(format!("{safe_id}.json")))
    }

    async fn load_disk_cache(&self, source_id: &str) -> Option<Vec<HaruNekoManga>> {
        let path = self.disk_cache_path(source_id)?;
        let meta = tokio::fs::metadata(&path).await.ok()?;
        let modified = meta.modified().ok()?;
        let age = SystemTime::now().duration_since(modified).ok()?;
        if age > DISK_CACHE_TTL {
            return None;
        }
        let raw = tokio::fs::read(&path).await.ok()?;
        serde_json::from_slice::<Vec<HaruNekoManga>>(&raw).ok()
    }

    async fn save_disk_cache(&self, source_id: &str, mangas: &[HaruNekoManga]) {
        let Some(path) = self.disk_cache_path(source_id) else {
            return;
        };
        if let Ok(bytes) = serde_json::to_vec(mangas) {
            let _ = write_atomic(&path, &bytes).await;
        }
    }

    async fn get_cached_mangas(&self, source_id: &str) -> Result<Vec<HaruNekoManga>> {
        if let Some(list) = self.manga_cache.read().await.get(source_id) {
            return Ok(list.clone());
        }
        if let Some(from_disk) = self.load_disk_cache(source_id).await {
            self.manga_cache
                .write()
                .await
                .insert(source_id.to_string(), from_disk.clone());
            return Ok(from_disk);
        }
        let fetched = self.runtime.fetch_mangas(source_id).await?;
        if !fetched.is_empty() {
            self.save_disk_cache(source_id, &fetched).await;
        }
        self.manga_cache
            .write()
            .await
            .insert(source_id.to_string(), fetched.clone());
        Ok(fetched)
    }

    fn paginate(list: &[HaruNekoManga], page: u32) -> MangasPage {
        let p = page.saturating_sub(1) as usize;
        let start = p * PAGE_SIZE;
        let end = (start + PAGE_SIZE).min(list.len());
        let mangas = if start < list.len() {
            list[start..end]
                .iter()
                .map(|m| Manga {
                    url: m.id.clone(),
                    title: m.title.clone(),
                    author: None,
                    artist: None,
                    description: None,
                    genres: Vec::new(),
                    status: MangaStatus::Unknown,
                    thumbnail_url: None,
                    memo: serde_json::Value::Null,
                })
                .collect()
        } else {
            Vec::new()
        };
        MangasPage {
            mangas,
            has_next_page: end < list.len(),
        }
    }
}

impl ExtensionProvider for HaruNekoProvider {
    async fn load_extension(&self, _pkg: &str, _artifact_path: &Path) -> Result<Vec<SourceInfo>> {
        let websites = self.runtime.list_websites().await?;
        Ok(websites
            .into_iter()
            .map(|w| SourceInfo {
                id: w.id,
                name: w.title,
                lang: "all".to_string(),
                base_url: w.url,
                supports_latest: false,
            })
            .collect())
    }

    async fn popular(&self, source_id: &str, page: u32) -> Result<MangasPage> {
        let list = self.get_cached_mangas(source_id).await?;
        Ok(Self::paginate(&list, page))
    }

    async fn latest(&self, source_id: &str, page: u32) -> Result<MangasPage> {
        self.popular(source_id, page).await
    }

    async fn filters(&self, _source_id: &str) -> Result<Vec<FilterItem>> {
        Ok(Vec::new())
    }

    async fn search(
        &self,
        source_id: &str,
        query: &str,
        page: u32,
        _filters: &[FilterItem],
    ) -> Result<MangasPage> {
        let list = self.get_cached_mangas(source_id).await?;
        let needle = query.trim().to_ascii_lowercase();
        let filtered: Vec<HaruNekoManga> = if needle.is_empty() {
            list
        } else {
            list.into_iter()
                .filter(|m| m.title.to_ascii_lowercase().contains(&needle))
                .collect()
        };
        Ok(Self::paginate(&filtered, page))
    }

    async fn manga_details(&self, source_id: &str, manga_url: &str) -> Result<Manga> {
        if let Some(m) = self
            .runtime
            .get_manga_from_url(source_id, manga_url)
            .await?
        {
            return Ok(Manga {
                url: m.id,
                title: m.title,
                author: None,
                artist: None,
                description: None,
                genres: Vec::new(),
                status: MangaStatus::Unknown,
                thumbnail_url: None,
                memo: serde_json::Value::Null,
            });
        }
        Ok(Manga {
            url: manga_url.to_string(),
            title: manga_url.to_string(),
            author: None,
            artist: None,
            description: None,
            genres: Vec::new(),
            status: MangaStatus::Unknown,
            thumbnail_url: None,
            memo: serde_json::Value::Null,
        })
    }

    async fn chapters(&self, source_id: &str, manga_url: &str) -> Result<Vec<Chapter>> {
        let raw = self
            .runtime
            .fetch_chapters(source_id, manga_url, manga_url)
            .await?;
        let mut meta = self.chapter_meta.write().await;
        let mut out = Vec::with_capacity(raw.len());
        for ch in raw {
            let parsed_number = extract_number_from_name(&ch.title).unwrap_or(-1.0);
            meta.insert(
                (source_id.to_string(), ch.id.clone()),
                ChapterMeta {
                    manga_id: manga_url.to_string(),
                    manga_title: manga_url.to_string(),
                    chapter_title: ch.title.clone(),
                },
            );
            out.push(Chapter {
                url: ch.id,
                name: ch.title,
                number: parsed_number,
                date_upload: 0,
                scanlator: None,
                memo: serde_json::Value::Null,
            });
        }
        Ok(out)
    }

    async fn pages(&self, source_id: &str, chapter: &Chapter) -> Result<Vec<Page>> {
        let meta = self
            .chapter_meta
            .read()
            .await
            .get(&(source_id.to_string(), chapter.url.clone()))
            .cloned()
            .unwrap_or_else(|| ChapterMeta {
                manga_id: chapter.url.clone(),
                manga_title: chapter.name.clone(),
                chapter_title: chapter.name.clone(),
            });

        let raw = self
            .runtime
            .fetch_pages(
                source_id,
                &meta.manga_id,
                &meta.manga_title,
                &chapter.url,
                &meta.chapter_title,
            )
            .await?;
        Ok(raw
            .into_iter()
            .map(|p| {
                let is_empty = p.url.is_empty();
                Page {
                    index: p.index,
                    url: chapter.url.clone(),
                    image_url: if is_empty { None } else { Some(p.url) },
                    headers: HashMap::new(),
                    // Always route HaruNeko images through `scraper.FetchImage` so
                    // per-site Canvas descramblers (e.g. Comic Days / CoreView), XOR
                    // decryptors (e.g. MANGA Plus), and custom referer headers always run.
                    requires_provider_fetch: true,
                }
            })
            .collect())
    }

    async fn fetch_image(&self, source_id: &str, page: &Page, dest_path: &Path) -> Result<u64> {
        let meta = self
            .chapter_meta
            .read()
            .await
            .get(&(source_id.to_string(), page.url.clone()))
            .cloned()
            .unwrap_or_else(|| ChapterMeta {
                manga_id: page.url.clone(),
                manga_title: String::new(),
                chapter_title: String::new(),
            });

        let img = self
            .runtime
            .fetch_image(
                source_id,
                &meta.manga_id,
                &meta.manga_title,
                &page.url,
                &meta.chapter_title,
                page.index,
            )
            .await?;
        let bytes = base64_decode(&img.data_base64).map_err(|e| DmangaError::Rpc {
            code: -32025,
            kind: "HARUNEKO_IMAGE_DECODE".to_string(),
            message: e,
        })?;
        write_atomic(dest_path, &bytes).await?;
        Ok(bytes.len() as u64)
    }
}
