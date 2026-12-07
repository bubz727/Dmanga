use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Semaphore;

use crate::downloader::DownloadConfig;
use crate::model::Chapter;
use crate::providers::ExtensionProvider;
use crate::tui::state::{BgEvent, JobStatus};
use crate::tui::worker::TuiWorker;

impl TuiWorker {
    pub fn enqueue_download(
        &self,
        job_id: u64,
        source_id: String,
        chapter: Chapter,
        chapter_dir: PathBuf,
        download_config: DownloadConfig,
    ) {
        let provider = Arc::clone(&self.provider);
        let downloader = Arc::clone(&self.downloader);
        let tx = self.tx.clone();
        let tasks = Arc::clone(&self.download_tasks);
        let limiter = self
            .chapter_limiter
            .read()
            .map(|g| Arc::clone(&g))
            .unwrap_or_else(|_| Arc::new(Semaphore::new(2)));
        let handle = tokio::spawn(async move {
            let Ok(_chapter_permit) = limiter.acquire_owned().await else {
                if let Ok(mut guard) = tasks.lock() {
                    guard.remove(&job_id);
                }
                return;
            };
            let _ = tx.send(BgEvent::JobStatus {
                job_id,
                status: JobStatus::FetchingPages,
            });

            let pages = match provider.pages(&source_id, &chapter).await {
                Ok(p) => p,
                Err(e) => {
                    let _ = tx.send(BgEvent::JobStatus {
                        job_id,
                        status: JobStatus::Failed(e.to_string()),
                    });
                    if let Ok(mut guard) = tasks.lock() {
                        guard.remove(&job_id);
                    }
                    return;
                }
            };

            let progress_tx = tx.clone();
            match downloader
                .download_chapter(
                    provider,
                    &source_id,
                    &pages,
                    &chapter_dir,
                    &download_config,
                    move |done, total, _status| {
                        let _ = progress_tx.send(BgEvent::JobProgress {
                            job_id,
                            done,
                            total,
                        });
                    },
                )
                .await
            {
                Ok(stats) => {
                    let _ = tx.send(BgEvent::JobCompleted {
                        job_id,
                        downloaded: stats.downloaded,
                        skipped: stats.skipped,
                        failed: stats.failed,
                        total: stats.total,
                    });
                }
                Err(e) => {
                    let _ = tx.send(BgEvent::JobStatus {
                        job_id,
                        status: JobStatus::Failed(e.to_string()),
                    });
                }
            }

            if let Ok(mut guard) = tasks.lock() {
                guard.remove(&job_id);
            }
        });

        if let Ok(mut guard) = self.download_tasks.lock() {
            guard.insert(job_id, handle.abort_handle());
        }
    }

    /// Aborts active/queued download tasks and removes any partially written files/folders.
    pub fn cancel_downloads(&self, targets: Vec<(u64, PathBuf, PathBuf)>) {
        if targets.is_empty() {
            return;
        }
        if let Ok(mut guard) = self.download_tasks.lock() {
            for (job_id, _, _) in &targets {
                if let Some(abort) = guard.remove(job_id) {
                    abort.abort();
                }
            }
        }

        tokio::spawn(async move {
            // Brief yield so aborted tasks release open file handles before cleanup on Windows.
            tokio::time::sleep(Duration::from_millis(80)).await;
            for (_, chapter_dir, output_path) in targets {
                let _ = tokio::fs::remove_dir_all(&chapter_dir).await;
                if output_path != chapter_dir {
                    let _ = tokio::fs::remove_file(&output_path).await;
                    let tmp_path = PathBuf::from(format!("{}.tmp", output_path.display()));
                    let _ = tokio::fs::remove_file(&tmp_path).await;
                }
                if let Some(parent) = chapter_dir.parent() {
                    // Only succeeds when the manga folder is now completely empty.
                    let _ = tokio::fs::remove_dir(parent).await;
                }
            }
        });
    }
}
