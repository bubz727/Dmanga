mod browse;
mod download;
mod ext;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};

use tokio::sync::{Semaphore, mpsc};
use tokio::task::AbortHandle;

use crate::config::AppConfig;
use crate::downloader::Downloader;
use crate::providers::keiyoushi::provider::KeiyoushiJvmProvider;
use crate::providers::keiyoushi::store::ExtensionStore;
use crate::reader::launch::open_reader_window;
use crate::reader::{ReaderHandle, ReaderSessionConfig, start_reader_server};
use crate::tui::state::BgEvent;

/// Spawns non-blocking background `tokio` tasks for TUI actions and reports results over `tx`.
pub struct TuiWorker {
    pub(super) store: Arc<ExtensionStore>,
    pub(super) provider: Arc<KeiyoushiJvmProvider>,
    pub(super) downloader: Arc<Downloader>,
    pub(super) tx: mpsc::UnboundedSender<BgEvent>,
    pub(super) chapter_limiter: RwLock<Arc<Semaphore>>,
    pub(super) download_tasks: Arc<Mutex<HashMap<u64, AbortHandle>>>,
    readers: Arc<Mutex<Vec<ReaderHandle>>>,
}

impl TuiWorker {
    pub fn new(
        store: Arc<ExtensionStore>,
        provider: Arc<KeiyoushiJvmProvider>,
        downloader: Arc<Downloader>,
        tx: mpsc::UnboundedSender<BgEvent>,
        max_concurrent_chapters: usize,
    ) -> Self {
        let permits = max_concurrent_chapters.clamp(1, 8);
        Self {
            store,
            provider,
            downloader,
            tx,
            chapter_limiter: RwLock::new(Arc::new(Semaphore::new(permits))),
            download_tasks: Arc::new(Mutex::new(HashMap::new())),
            readers: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Updates the concurrency limit applied to subsequently enqueued chapter downloads.
    pub fn set_max_concurrent_chapters(&self, max_chapters: usize) {
        let permits = max_chapters.clamp(1, 8);
        if let Ok(mut guard) = self.chapter_limiter.write() {
            *guard = Arc::new(Semaphore::new(permits));
        }
    }

    /// Persists user configuration asynchronously to `<data_dir>/config.json`.
    pub fn save_config(&self, config: AppConfig) {
        let path = self.store.paths().config_json();
        let tx = self.tx.clone();
        tokio::spawn(async move {
            if let Err(e) = config.save(&path).await {
                let _ = tx.send(BgEvent::Error(format!("Failed to save config: {e}")));
            }
        });
    }

    /// Starts a local chapter reader server and opens the standalone reader window.
    pub fn open_reader(&self, config: ReaderSessionConfig) {
        let provider = Arc::clone(&self.provider);
        let downloader = Arc::clone(&self.downloader);
        let readers = Arc::clone(&self.readers);
        let tx = self.tx.clone();
        let chapter_label = config
            .chapters
            .get(config.initial_chapter_idx)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| "chapter".to_string());

        tokio::spawn(async move {
            let _ = tx.send(BgEvent::Status(format!(
                "Opening reader for {chapter_label}..."
            )));
            match start_reader_server(config, provider, downloader).await {
                Ok(handle) => {
                    let url = handle.url().to_string();
                    let launch_msg = match open_reader_window(&url) {
                        Ok(msg) => format!("{msg}: {chapter_label}"),
                        Err(e) => format!("Reader running at {url} (launch failed: {e})"),
                    };
                    if let Ok(mut guard) = readers.lock() {
                        guard.push(handle);
                    }
                    let _ = tx.send(BgEvent::Status(launch_msg));
                }
                Err(e) => {
                    let _ = tx.send(BgEvent::Error(format!("Failed to start reader: {e}")));
                }
            }
        });
    }
}
