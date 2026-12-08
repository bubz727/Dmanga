use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use serde::Serialize;

use crate::downloader::DownloadConfig;
use crate::providers::ExtensionProvider;
use crate::reader::ReaderState;
use crate::reader::pages::{ChapterPagesSource, scan_local_chapter_images};
use crate::utils::naming::format_chapter_folder;

/// Lifecycle state of a chapter download initiated from the local web reader.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum DownloadStateKind {
    Idle,
    Queued,
    Downloading,
    Downloaded,
    Failed,
}

/// Snapshot of a single chapter's download status exposed over `/api/session` and `/api/downloads`.
#[derive(Debug, Clone, Serialize)]
pub(super) struct ChapterDownloadStatus {
    pub(super) state: DownloadStateKind,
    pub(super) done: usize,
    pub(super) total: usize,
    pub(super) failed: usize,
    pub(super) error: Option<String>,
}

impl ChapterDownloadStatus {
    pub(super) fn idle() -> Self {
        Self {
            state: DownloadStateKind::Idle,
            done: 0,
            total: 0,
            failed: 0,
            error: None,
        }
    }

    pub(super) fn downloaded(total: usize) -> Self {
        Self {
            state: DownloadStateKind::Downloaded,
            done: total,
            total,
            failed: 0,
            error: None,
        }
    }
}

/// Scans `local_manga_dir` once at session startup to detect chapters already saved on disk.
///
/// Reads the parent directory once to avoid issuing one `read_dir` syscall per chapter on
/// long-running series with hundreds of chapters.
pub(super) async fn detect_initial_downloads(
    local_manga_dir: Option<&Path>,
    chapters: &[crate::model::Chapter],
) -> HashMap<usize, ChapterDownloadStatus> {
    let mut map = HashMap::new();
    let Some(root) = local_manga_dir else {
        return map;
    };

    let Ok(mut rd) = tokio::fs::read_dir(root).await else {
        return map;
    };
    let mut existing_dirs = HashSet::new();
    while let Ok(Some(entry)) = rd.next_entry().await {
        if let Ok(ft) = entry.file_type().await
            && ft.is_dir()
            && let Some(name) = entry.file_name().to_str()
        {
            existing_dirs.insert(name.to_string());
        }
    }
    if existing_dirs.is_empty() {
        return map;
    }

    for (idx, chapter) in chapters.iter().enumerate() {
        let folder = format_chapter_folder(chapter);
        if existing_dirs.contains(&folder)
            && let Some(files) = scan_local_chapter_images(&root.join(&folder)).await
        {
            map.insert(idx, ChapterDownloadStatus::downloaded(files.len()));
        }
    }
    map
}

/// Enqueues a background download for `ch_idx` into `state.local_manga_dir`.
///
/// Idempotent while a chapter is already `Queued`, `Downloading`, or `Downloaded`.
pub(super) async fn enqueue_chapter_download<P: ExtensionProvider + 'static>(
    state: Arc<ReaderState<P>>,
    ch_idx: usize,
) -> Result<ChapterDownloadStatus, &'static str> {
    let Some(local_root) = state.local_manga_dir.clone() else {
        return Err("downloads are unavailable: no output directory configured");
    };
    if ch_idx >= state.chapters.len() {
        return Err("chapter index out of range");
    }

    {
        let mut guard = state.downloads.write().await;
        if let Some(existing) = guard.get(&ch_idx)
            && matches!(
                existing.state,
                DownloadStateKind::Queued
                    | DownloadStateKind::Downloading
                    | DownloadStateKind::Downloaded
            )
        {
            return Ok(existing.clone());
        }
        let queued = ChapterDownloadStatus {
            state: DownloadStateKind::Queued,
            done: 0,
            total: 0,
            failed: 0,
            error: None,
        };
        guard.insert(ch_idx, queued.clone());
    }

    let bg_state = Arc::clone(&state);
    tokio::spawn(async move {
        run_chapter_download(bg_state, ch_idx, local_root).await;
    });

    Ok(ChapterDownloadStatus {
        state: DownloadStateKind::Queued,
        done: 0,
        total: 0,
        failed: 0,
        error: None,
    })
}

async fn run_chapter_download<P: ExtensionProvider + 'static>(
    state: Arc<ReaderState<P>>,
    ch_idx: usize,
    local_root: std::path::PathBuf,
) {
    let Ok(_permit) = state.download_semaphore.clone().acquire_owned().await else {
        return;
    };

    let Some(chapter) = state.chapters.get(ch_idx).cloned() else {
        return;
    };
    let chapter_dir = local_root.join(format_chapter_folder(&chapter));

    set_status(
        &state,
        ch_idx,
        ChapterDownloadStatus {
            state: DownloadStateKind::Downloading,
            done: 0,
            total: 0,
            failed: 0,
            error: None,
        },
    )
    .await;

    // If pages are already cached as Remote, reuse them; otherwise resolve from provider.
    let cached_source = state.pages_cache.read().await.get(&ch_idx).cloned();
    let pages = match cached_source {
        Some(ChapterPagesSource::LocalFiles(files)) => {
            set_status(
                &state,
                ch_idx,
                ChapterDownloadStatus::downloaded(files.len()),
            )
            .await;
            return;
        }
        Some(ChapterPagesSource::Remote(pages)) => pages,
        None => match state.provider.pages(&state.source_id, &chapter).await {
            Ok(pages) => {
                state
                    .pages_cache
                    .write()
                    .await
                    .insert(ch_idx, ChapterPagesSource::Remote(pages.clone()));
                pages
            }
            Err(e) => {
                set_status(
                    &state,
                    ch_idx,
                    ChapterDownloadStatus {
                        state: DownloadStateKind::Failed,
                        done: 0,
                        total: 0,
                        failed: 0,
                        error: Some(e.to_string()),
                    },
                )
                .await;
                return;
            }
        },
    };

    if pages.is_empty() {
        set_status(
            &state,
            ch_idx,
            ChapterDownloadStatus {
                state: DownloadStateKind::Failed,
                done: 0,
                total: 0,
                failed: 0,
                error: Some("chapter returned no pages".to_string()),
            },
        )
        .await;
        return;
    }

    let total_pages = pages.len();
    set_status(
        &state,
        ch_idx,
        ChapterDownloadStatus {
            state: DownloadStateKind::Downloading,
            done: 0,
            total: total_pages,
            failed: 0,
            error: None,
        },
    )
    .await;

    let progress_state = Arc::clone(&state);
    let config = DownloadConfig::default();
    let result = state
        .downloader
        .download_chapter(
            Arc::clone(&state.provider),
            &state.source_id,
            &pages,
            &chapter_dir,
            &config,
            move |done, total, _msg| {
                if let Ok(mut guard) = progress_state.downloads.try_write()
                    && let Some(entry) = guard.get_mut(&ch_idx)
                    && entry.state == DownloadStateKind::Downloading
                {
                    entry.done = done;
                    entry.total = total;
                }
            },
        )
        .await;

    match result {
        Ok(stats) if stats.failed == 0 => {
            if let Some(files) = scan_local_chapter_images(&chapter_dir).await {
                state
                    .pages_cache
                    .write()
                    .await
                    .insert(ch_idx, ChapterPagesSource::LocalFiles(files));
            }
            set_status(
                &state,
                ch_idx,
                ChapterDownloadStatus::downloaded(stats.total),
            )
            .await;
        }
        Ok(stats) => {
            set_status(
                &state,
                ch_idx,
                ChapterDownloadStatus {
                    state: DownloadStateKind::Failed,
                    done: stats.downloaded + stats.skipped,
                    total: stats.total,
                    failed: stats.failed,
                    error: Some(format!("{} page(s) failed", stats.failed)),
                },
            )
            .await;
        }
        Err(e) => {
            set_status(
                &state,
                ch_idx,
                ChapterDownloadStatus {
                    state: DownloadStateKind::Failed,
                    done: 0,
                    total: total_pages,
                    failed: total_pages,
                    error: Some(e.to_string()),
                },
            )
            .await;
        }
    }
}

async fn set_status<P: ExtensionProvider>(
    state: &ReaderState<P>,
    ch_idx: usize,
    status: ChapterDownloadStatus,
) {
    state.downloads.write().await.insert(ch_idx, status);
}
