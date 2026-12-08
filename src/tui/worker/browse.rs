use std::path::PathBuf;
use std::sync::Arc;

use crate::model::{FilterItem, Manga, SourceInfo};
use crate::providers::ExtensionProvider;
use crate::providers::keiyoushi::registry::InstalledExtension;
use crate::tui::state::{BgEvent, BrowseMode};
use crate::tui::worker::TuiWorker;

impl TuiWorker {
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
                crate::tui::ui::widgets::short_title(&manga.title)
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
}
