use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};

use tokio::sync::{Semaphore, mpsc};

use crate::bridge::provider::KeiyoushiJvmProvider;
use crate::downloader::{DownloadConfig, Downloader};
use crate::model::{Chapter, FilterItem, Manga, SourceInfo};
use crate::provider::ExtensionProvider;
use crate::reader::launch::open_reader_window;
use crate::reader::{ReaderHandle, ReaderSessionConfig, start_reader_server};
use crate::repo::ExtensionStore;
use crate::repo::config::AppConfig;
use crate::repo::registry::InstalledExtension;
use crate::tui::state::{BgEvent, BrowseMode, JobStatus};

/// Spawns non-blocking background `tokio` tasks for TUI actions and reports results over `tx`.
pub struct TuiWorker {
    store: Arc<ExtensionStore>,
    provider: Arc<KeiyoushiJvmProvider>,
    downloader: Arc<Downloader>,
    tx: mpsc::UnboundedSender<BgEvent>,
    chapter_limiter: RwLock<Arc<Semaphore>>,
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

    pub fn load_initial_catalog(&self, force_sync: bool) {
        let store = Arc::clone(&self.store);
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let catalog_res = if force_sync {
                match store.sync().await {
                    Ok(_) => store.load_catalog().await,
                    Err(e) => Err(e),
                }
            } else {
                store.load_or_sync_catalog().await
            };
            match catalog_res {
                Ok(index) => {
                    let installed = store
                        .load_installed()
                        .await
                        .map(|r| r.extensions.into_values().collect())
                        .unwrap_or_default();
                    let _ = tx.send(BgEvent::CatalogLoaded {
                        extensions: index.extension_list.extensions,
                        installed,
                    });
                }
                Err(e) => {
                    let _ = tx.send(BgEvent::Error(e.to_string()));
                }
            }
        });
    }

    pub fn install_extension(&self, pkg: String) {
        let store = Arc::clone(&self.store);
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let _ = tx.send(BgEvent::Status(format!("Installing {pkg}...")));
            match store.install(&pkg).await {
                Ok(ext) => {
                    let _ = tx.send(BgEvent::Status(format!(
                        "Installed {} v{}.",
                        ext.name, ext.version_name
                    )));
                    if let Ok(reg) = store.load_installed().await {
                        let _ = tx.send(BgEvent::InstalledRefreshed(
                            reg.extensions.into_values().collect(),
                        ));
                    }
                }
                Err(e) => {
                    let _ = tx.send(BgEvent::Error(e.to_string()));
                }
            }
        });
    }

    pub fn update_extensions(&self, pkg: Option<String>) {
        let store = Arc::clone(&self.store);
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let label = pkg.as_deref().unwrap_or("all extensions");
            let _ = tx.send(BgEvent::Status(format!("Updating {label}...")));
            match store.update(pkg.as_deref()).await {
                Ok(report) => {
                    let _ = tx.send(BgEvent::Status(format!(
                        "Updated {} extension(s), {} already up-to-date.",
                        report.updated.len(),
                        report.up_to_date
                    )));
                    if let Ok(index) = store.load_catalog().await {
                        let installed = store
                            .load_installed()
                            .await
                            .map(|r| r.extensions.into_values().collect())
                            .unwrap_or_default();
                        let _ = tx.send(BgEvent::CatalogLoaded {
                            extensions: index.extension_list.extensions,
                            installed,
                        });
                    }
                }
                Err(e) => {
                    let _ = tx.send(BgEvent::Error(e.to_string()));
                }
            }
        });
    }

    pub fn remove_extension(&self, pkg: String) {
        let store = Arc::clone(&self.store);
        let tx = self.tx.clone();
        tokio::spawn(async move {
            match store.remove(&pkg).await {
                Ok(removed) => {
                    let _ = tx.send(BgEvent::Status(format!("Removed {}.", removed.name)));
                    if let Ok(reg) = store.load_installed().await {
                        let _ = tx.send(BgEvent::InstalledRefreshed(
                            reg.extensions.into_values().collect(),
                        ));
                    }
                }
                Err(e) => {
                    let _ = tx.send(BgEvent::Error(e.to_string()));
                }
            }
        });
    }

    pub fn load_and_browse_popular(&self, pkg: String, jar_path: PathBuf) {
        let provider = Arc::clone(&self.provider);
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let _ = tx.send(BgEvent::Status(format!("Loading extension {pkg}...")));
            match provider.load_extension(&pkg, &jar_path).await {
                Ok(sources) => {
                    let chosen = sources
                        .iter()
                        .find(|s| s.lang.eq_ignore_ascii_case("en"))
                        .or_else(|| sources.first())
                        .cloned();
                    let _ = tx.send(BgEvent::SourcesLoaded { pkg, sources });

                    if let Some(src) = chosen {
                        match provider.popular(&src.id, 1).await {
                            Ok(page) => {
                                let _ = tx.send(BgEvent::BrowseResults {
                                    mode: BrowseMode::Popular,
                                    page: 1,
                                    mangas: page.mangas,
                                    has_next_page: page.has_next_page,
                                });
                            }
                            Err(e) => {
                                let _ = tx.send(BgEvent::Error(e.to_string()));
                            }
                        }
                        match provider.filters(&src.id).await {
                            Ok(filters) => {
                                let _ = tx.send(BgEvent::FiltersLoaded {
                                    source_id: src.id,
                                    filters,
                                });
                            }
                            Err(e) => {
                                let _ = tx.send(BgEvent::Status(format!(
                                    "Loaded popular manga (filters unavailable: {e})"
                                )));
                            }
                        }
                    }
                }
                Err(e) => {
                    let _ = tx.send(BgEvent::Error(e.to_string()));
                }
            }
        });
    }

    pub fn fetch_filters(&self, source_id: String) {
        let provider = Arc::clone(&self.provider);
        let tx = self.tx.clone();
        tokio::spawn(async move {
            match provider.filters(&source_id).await {
                Ok(filters) => {
                    let _ = tx.send(BgEvent::FiltersLoaded { source_id, filters });
                    let _ = tx.send(BgEvent::Status("Filters refreshed.".to_string()));
                }
                Err(e) => {
                    let _ = tx.send(BgEvent::Error(e.to_string()));
                }
            }
        });
    }

    pub fn fetch_browse_page(
        &self,
        source_id: String,
        mode: BrowseMode,
        query: String,
        page: u32,
        filters: Vec<FilterItem>,
    ) {
        let provider = Arc::clone(&self.provider);
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let _ = tx.send(BgEvent::Status(format!("Fetching page {page}...")));
            let res = match mode {
                BrowseMode::Popular => provider.popular(&source_id, page).await,
                BrowseMode::Latest => provider.latest(&source_id, page).await,
                BrowseMode::Search | BrowseMode::GlobalSearch => {
                    provider.search(&source_id, &query, page, &filters).await
                }
            };
            match res {
                Ok(mp) => {
                    let _ = tx.send(BgEvent::BrowseResults {
                        mode,
                        page,
                        mangas: mp.mangas,
                        has_next_page: mp.has_next_page,
                    });
                }
                Err(e) => {
                    let _ = tx.send(BgEvent::Error(e.to_string()));
                }
            }
        });
    }

    /// Searches a query across all installed extensions, streaming each extension's results live.
    pub fn global_search(
        &self,
        search_id: u64,
        query: String,
        installed: Vec<InstalledExtension>,
        preferred_lang: String,
    ) {
        let provider = Arc::clone(&self.provider);
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let total = installed.len();
            let pref = if preferred_lang.eq_ignore_ascii_case("all") {
                "en"
            } else {
                preferred_lang.as_str()
            };

            for (idx, ext) in installed.into_iter().enumerate() {
                let completed = idx + 1;
                let ext_name = ext.name.clone();
                let _ = tx.send(BgEvent::Status(format!(
                    "Global search '{query}': searching {ext_name} ({completed}/{total})..."
                )));

                let loaded = provider
                    .load_extension(&ext.package_name, &ext.jar_path)
                    .await;
                let sources = match loaded {
                    Ok(s) if !s.is_empty() => s,
                    Ok(_) => {
                        let _ = tx.send(BgEvent::GlobalSearchChunk {
                            search_id,
                            source: None,
                            ext_name,
                            mangas: Vec::new(),
                            error: Some("extension returned zero sources".to_string()),
                            completed,
                            total,
                        });
                        continue;
                    }
                    Err(e) => {
                        let _ = tx.send(BgEvent::GlobalSearchChunk {
                            search_id,
                            source: None,
                            ext_name,
                            mangas: Vec::new(),
                            error: Some(e.to_string()),
                            completed,
                            total,
                        });
                        continue;
                    }
                };

                let chosen = sources
                    .iter()
                    .find(|s| s.lang.eq_ignore_ascii_case(pref))
                    .or_else(|| sources.iter().find(|s| s.lang.eq_ignore_ascii_case("en")))
                    .or_else(|| sources.first())
                    .cloned();

                let Some(src) = chosen else {
                    continue;
                };

                match provider.search(&src.id, &query, 1, &[]).await {
                    Ok(mp) => {
                        let _ = tx.send(BgEvent::GlobalSearchChunk {
                            search_id,
                            source: Some(src),
                            ext_name,
                            mangas: mp.mangas,
                            error: None,
                            completed,
                            total,
                        });
                    }
                    Err(e) => {
                        let _ = tx.send(BgEvent::GlobalSearchChunk {
                            search_id,
                            source: None,
                            ext_name,
                            mangas: Vec::new(),
                            error: Some(e.to_string()),
                            completed,
                            total,
                        });
                    }
                }
            }
        });
    }

    pub fn fetch_manga_detail(&self, source: SourceInfo, manga: Manga) {
        let provider = Arc::clone(&self.provider);
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let _ = tx.send(BgEvent::Status(format!(
                "Loading details & chapters for '{}'...",
                manga.title
            )));
            let details = match provider.manga_details(&source.id, &manga.url).await {
                Ok(d) => d,
                Err(e) => {
                    let _ = tx.send(BgEvent::Error(e.to_string()));
                    return;
                }
            };
            let chapters = match provider.chapters(&source.id, &manga.url).await {
                Ok(c) => c,
                Err(e) => {
                    let _ = tx.send(BgEvent::Error(e.to_string()));
                    return;
                }
            };
            let _ = tx.send(BgEvent::MangaDetailLoaded {
                source,
                manga: Box::new(details),
                chapters,
            });
        });
    }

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
        let limiter = self
            .chapter_limiter
            .read()
            .map(|g| Arc::clone(&g))
            .unwrap_or_else(|_| Arc::new(Semaphore::new(2)));
        tokio::spawn(async move {
            let Ok(_chapter_permit) = limiter.acquire_owned().await else {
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
