use std::collections::BTreeSet;

use crate::tui::state::{AppState, BgEvent, BrowsePane, DetailView, GlobalSourceGroup, JobStatus};

impl AppState {
    pub fn apply_event(&mut self, event: BgEvent) {
        match event {
            BgEvent::Status(msg) => {
                self.status_line = msg;
            }
            BgEvent::Error(err) => {
                self.busy = false;
                self.status_line = format!("Error: {err}");
            }
            BgEvent::CatalogLoaded {
                extensions,
                installed,
            } => {
                self.busy = false;
                self.catalog = extensions;
                self.installed = installed;
                self.clamp_selections();
                self.status_line = format!(
                    "Ready: {} catalog extensions, {} installed.",
                    self.catalog.len(),
                    self.installed.len()
                );
            }
            BgEvent::CatalogSilentlyRefreshed {
                extensions,
                installed,
            } => {
                self.catalog = extensions;
                self.installed = installed;
                self.clamp_selections();
            }
            BgEvent::InstalledRefreshed(installed) => {
                self.busy = false;
                self.installed = installed;
                self.clamp_selections();
            }
            BgEvent::SourcesLoaded { pkg, sources } => {
                let chosen = sources
                    .iter()
                    .find(|s| s.lang.eq_ignore_ascii_case("en"))
                    .or_else(|| sources.first())
                    .cloned();
                self.active_pkg = Some(pkg);
                if let Some(src) = chosen {
                    // Keep `busy = true` until `BrowseResults` (or `Error`) arrives so the
                    // footer spinner, header shimmer, and loading view stay active.
                    self.busy = true;
                    self.status_line = format!(
                        "Loaded {} ({}). Loading popular manga...",
                        src.name, src.lang
                    );
                    self.active_source = Some(src);
                    self.source_filters.clear();
                    self.source_filters_default.clear();
                    self.filter_selected_idx = 0;
                    self.expanded_filter_groups.clear();
                } else {
                    self.busy = false;
                    self.status_line = "Extension returned zero sources.".to_string();
                }
            }
            BgEvent::FiltersLoaded { source_id, filters } => {
                if self.active_source.as_ref().map(|s| s.id.as_str()) == Some(source_id.as_str()) {
                    self.source_filters_default = filters.clone();
                    self.source_filters = filters;
                    self.filter_selected_idx = 0;
                    self.expanded_filter_groups.clear();
                }
            }
            BgEvent::BrowseResults {
                mode,
                page,
                mangas,
                has_next_page,
            } => {
                self.busy = false;
                self.browse_mode = mode;
                self.browse_page = page;
                self.browse_has_next = has_next_page;
                self.browse_results = mangas;
                self.selected_result_idx = 0;
                self.browse_pane = BrowsePane::Results;
                self.status_line = format!(
                    "Loaded {} manga (page {}, hasNext={}).",
                    self.browse_results.len(),
                    page,
                    has_next_page
                );
            }
            BgEvent::GlobalSearchChunk {
                search_id,
                source,
                ext_name,
                mangas,
                error,
                completed,
                total,
            } => {
                if search_id != self.global_search_id {
                    return;
                }
                self.global_search_done = completed;
                self.global_search_total = total;
                let label = source
                    .as_ref()
                    .map(|s| format!("{} ({})", s.name, s.lang))
                    .unwrap_or_else(|| ext_name.clone());
                if error.is_some() {
                    self.global_search_errors += 1;
                }
                self.global_groups.push(GlobalSourceGroup {
                    source,
                    label,
                    mangas,
                    error,
                    expanded: false,
                });
                let total_hits = self.global_total_hits();
                self.busy = completed < total;
                if completed < total {
                    self.status_line = format!(
                        "Global search '{}': {completed}/{total} extensions ({total_hits} hits, last: {ext_name})...",
                        self.search_input.trim(),
                    );
                } else if self.global_search_errors > 0 {
                    self.status_line = format!(
                        "Global search '{}': {total_hits} hit(s) across {total} extension(s) ({} failed). Enter: expand/open.",
                        self.search_input.trim(),
                        self.global_search_errors
                    );
                } else {
                    self.status_line = format!(
                        "Global search '{}': {total_hits} hit(s) across {total} extension(s). Enter: expand/open.",
                        self.search_input.trim(),
                    );
                }
            }
            BgEvent::MangaDetailLoaded {
                source,
                manga,
                chapters,
            } => {
                self.busy = false;
                let manga = *manga;
                self.status_line = format!(
                    "Loaded '{}' ({} chapters).",
                    crate::tui::ui::widgets::short_title(&manga.title),
                    chapters.len()
                );
                let scanlators = DetailView::collect_scanlators(&chapters);
                self.detail = Some(DetailView {
                    source,
                    manga,
                    chapters,
                    chapters_asc: false,
                    scanlators,
                    selected_scanlator: None,
                    selected_chapter_idx: 0,
                    checked_indices: BTreeSet::new(),
                    synopsis_scroll: 0,
                });
            }
            BgEvent::JobStatus { job_id, status } => {
                if let Some(job) = self.jobs.iter_mut().find(|j| j.id == job_id)
                    && !matches!(job.status, JobStatus::Cancelled)
                {
                    job.status = status;
                }
            }
            BgEvent::JobProgress {
                job_id,
                done,
                total,
            } => {
                if let Some(job) = self.jobs.iter_mut().find(|j| j.id == job_id)
                    && !matches!(job.status, JobStatus::Cancelled)
                {
                    job.done_pages = done;
                    job.total_pages = total;
                    job.status = JobStatus::Downloading;
                }
            }
            BgEvent::JobCompleted {
                job_id,
                downloaded,
                skipped,
                failed,
                total,
            } => {
                if let Some(job) = self.jobs.iter_mut().find(|j| j.id == job_id)
                    && !matches!(job.status, JobStatus::Cancelled)
                {
                    job.done_pages = downloaded + skipped;
                    job.total_pages = total;
                    job.skipped_pages = skipped;
                    job.failed_pages = failed;
                    job.status = if failed > 0 && downloaded == 0 && skipped == 0 {
                        JobStatus::Failed(format!("{failed}/{total} pages failed"))
                    } else {
                        JobStatus::Done
                    };
                }
            }
        }
    }
}
