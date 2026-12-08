use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::error::{DmangaError, Result};
use crate::model::Page;
use crate::providers::ExtensionProvider;
use crate::reader::ReaderState;
use crate::utils::image::detect_image_extension;
use crate::utils::naming::format_chapter_folder;

const MAX_CACHED_IMAGES: usize = 180;
const PREFETCH_CONCURRENCY: usize = 4;
const PREFETCH_CURRENT_CHAPTER_IMAGES: usize = 16;
const PREFETCH_NEXT_CHAPTER_IMAGES: usize = 12;
const PREFETCH_NEXT_NEXT_CHAPTER_IMAGES: usize = 6;

#[derive(Debug, Clone)]
pub(super) enum ChapterPagesSource {
    Remote(Vec<Page>),
    LocalFiles(Vec<PathBuf>),
}

impl ChapterPagesSource {
    pub(super) fn len(&self) -> usize {
        match self {
            Self::Remote(pages) => pages.len(),
            Self::LocalFiles(files) => files.len(),
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct CachedImage {
    pub(super) bytes: Arc<Vec<u8>>,
    pub(super) content_type: &'static str,
}

pub(super) struct ImageCache {
    entries: HashMap<(usize, usize), CachedImage>,
    order: VecDeque<(usize, usize)>,
}

impl ImageCache {
    pub(super) fn new() -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    pub(super) fn get(&self, key: &(usize, usize)) -> Option<CachedImage> {
        self.entries.get(key).cloned()
    }

    pub(super) fn insert(&mut self, key: (usize, usize), value: CachedImage) {
        if let std::collections::hash_map::Entry::Occupied(mut e) = self.entries.entry(key) {
            e.insert(value);
            return;
        }
        while self.entries.len() >= MAX_CACHED_IMAGES {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
            } else {
                break;
            }
        }
        self.order.push_back(key);
        self.entries.insert(key, value);
    }
}

pub(super) async fn load_chapter_pages<P: ExtensionProvider>(
    state: &ReaderState<P>,
    ch_idx: usize,
) -> Result<ChapterPagesSource> {
    if let Some(existing) = state.pages_cache.read().await.get(&ch_idx).cloned() {
        return Ok(existing);
    }

    let chapter = state
        .chapters
        .get(ch_idx)
        .ok_or_else(|| DmangaError::Reader("chapter index out of range".to_string()))?;

    // Prefer already-downloaded local chapter folder when present on disk.
    if let Some(local_root) = state.local_manga_dir.as_ref() {
        let chapter_dir = local_root.join(format_chapter_folder(chapter));
        if let Some(files) = scan_local_chapter_images(&chapter_dir).await {
            let src = ChapterPagesSource::LocalFiles(files);
            state.pages_cache.write().await.insert(ch_idx, src.clone());
            return Ok(src);
        }
    }

    let pages = state.provider.pages(&state.source_id, chapter).await?;
    let src = ChapterPagesSource::Remote(pages);
    state.pages_cache.write().await.insert(ch_idx, src.clone());
    Ok(src)
}

pub(super) async fn load_page_image<P: ExtensionProvider>(
    state: &ReaderState<P>,
    ch_idx: usize,
    page_idx: usize,
) -> Result<CachedImage> {
    if let Some(hit) = state.image_cache.lock().await.get(&(ch_idx, page_idx)) {
        return Ok(hit);
    }

    let source = load_chapter_pages(state, ch_idx).await?;
    let cached = match source {
        ChapterPagesSource::LocalFiles(files) => {
            let file_path = files
                .get(page_idx)
                .ok_or_else(|| DmangaError::Reader(format!("page {page_idx} out of range")))?;
            let bytes = tokio::fs::read(file_path).await?;
            let ext = detect_image_extension(&bytes).unwrap_or("jpg");
            CachedImage {
                bytes: Arc::new(bytes),
                content_type: ext_to_mime(ext),
            }
        }
        ChapterPagesSource::Remote(pages) => {
            let page = pages
                .get(page_idx)
                .ok_or_else(|| DmangaError::Reader(format!("page {page_idx} out of range")))?;
            let (bytes, ext) = state
                .downloader
                .fetch_page_bytes(state.provider.as_ref(), &state.source_id, page)
                .await?;
            CachedImage {
                bytes: Arc::new(bytes),
                content_type: ext_to_mime(ext),
            }
        }
    };

    state
        .image_cache
        .lock()
        .await
        .insert((ch_idx, page_idx), cached.clone());
    Ok(cached)
}

pub(super) async fn load_cover_image<P: ExtensionProvider>(
    state: &ReaderState<P>,
) -> Result<CachedImage> {
    if let Some(hit) = state.cover_cache.read().await.clone() {
        return Ok(hit);
    }

    let raw_thumb = state
        .manga
        .thumbnail_url
        .as_deref()
        .map(str::trim)
        .filter(|u| !u.is_empty())
        .ok_or_else(|| DmangaError::Reader("manga has no cover thumbnail URL".to_string()))?;

    let resolved_thumb = if raw_thumb.starts_with("http://") || raw_thumb.starts_with("https://") {
        raw_thumb.to_string()
    } else if raw_thumb.starts_with("//") {
        format!("https:{raw_thumb}")
    } else if !state.source_base_url.trim().is_empty() {
        format!(
            "{}/{}",
            state.source_base_url.trim_end_matches('/'),
            raw_thumb.trim_start_matches('/')
        )
    } else {
        raw_thumb.to_string()
    };

    let mut headers = HashMap::new();
    if !state.source_base_url.trim().is_empty() {
        headers.insert(
            "Referer".to_string(),
            format!("{}/", state.source_base_url.trim_end_matches('/')),
        );
    }
    headers.insert(
        "Accept".to_string(),
        "image/avif,image/webp,image/apng,image/*,*/*;q=0.8".to_string(),
    );

    let cover_page = Page {
        index: 0,
        url: resolved_thumb.clone(),
        image_url: Some(resolved_thumb),
        headers,
        requires_provider_fetch: false,
    };

    let (bytes, ext) = state
        .downloader
        .fetch_page_bytes(state.provider.as_ref(), &state.source_id, &cover_page)
        .await?;
    let cached = CachedImage {
        bytes: Arc::new(bytes),
        content_type: ext_to_mime(ext),
    };
    *state.cover_cache.write().await = Some(cached.clone());
    Ok(cached)
}

pub(super) async fn prefetch_chapter<P: ExtensionProvider + 'static>(
    state: Arc<ReaderState<P>>,
    ch_idx: usize,
    max_images: usize,
) {
    if ch_idx >= state.chapters.len() {
        return;
    }
    {
        let mut inflight = state.prefetch_inflight.lock().await;
        if !inflight.insert(ch_idx) {
            return;
        }
    }

    if let Ok(source) = load_chapter_pages(&state, ch_idx).await {
        let count = source.len().min(max_images);
        let sem = Arc::new(tokio::sync::Semaphore::new(PREFETCH_CONCURRENCY));
        let mut handles = Vec::with_capacity(count);
        for page_idx in 0..count {
            if state
                .image_cache
                .lock()
                .await
                .get(&(ch_idx, page_idx))
                .is_some()
            {
                continue;
            }
            let Ok(permit) = sem.clone().acquire_owned().await else {
                break;
            };
            let bg_state = Arc::clone(&state);
            handles.push(tokio::spawn(async move {
                let _permit = permit;
                let _ = load_page_image(&bg_state, ch_idx, page_idx).await;
            }));
        }
        for h in handles {
            let _ = h.await;
        }
    }

    state.prefetch_inflight.lock().await.remove(&ch_idx);
}

/// Priority-ordered background pre-warmer invoked when the reader opens `current_ch_idx`.
///
/// Warms the current chapter's images first so page turns are instant, then prepares the
/// next two chapters (`+1` and `+2`) so advancing chapters requires no waiting.
pub(super) async fn warm_chapter_pipeline<P: ExtensionProvider + 'static>(
    state: Arc<ReaderState<P>>,
    current_ch_idx: usize,
) {
    prefetch_chapter(
        Arc::clone(&state),
        current_ch_idx,
        PREFETCH_CURRENT_CHAPTER_IMAGES,
    )
    .await;
    if current_ch_idx + 1 < state.chapters.len() {
        prefetch_chapter(
            Arc::clone(&state),
            current_ch_idx + 1,
            PREFETCH_NEXT_CHAPTER_IMAGES,
        )
        .await;
    }
    if current_ch_idx + 2 < state.chapters.len() {
        prefetch_chapter(
            Arc::clone(&state),
            current_ch_idx + 2,
            PREFETCH_NEXT_NEXT_CHAPTER_IMAGES,
        )
        .await;
    }
}

pub(super) async fn scan_local_chapter_images(chapter_dir: &Path) -> Option<Vec<PathBuf>> {
    let mut rd = tokio::fs::read_dir(chapter_dir).await.ok()?;
    let mut files = Vec::new();
    while let Ok(Some(entry)) = rd.next_entry().await {
        let path = entry.path();
        if path.is_file()
            && let Some(ext) = path.extension().and_then(|e| e.to_str())
        {
            let lower = ext.to_ascii_lowercase();
            if matches!(
                lower.as_str(),
                "jpg" | "jpeg" | "png" | "webp" | "gif" | "avif"
            ) {
                files.push(path);
            }
        }
    }
    if files.is_empty() {
        return None;
    }
    files.sort();
    Some(files)
}

fn ext_to_mime(ext: &str) -> &'static str {
    match ext {
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "avif" => "image/avif",
        _ => "image/jpeg",
    }
}
