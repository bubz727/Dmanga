use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::Instant;

use crate::model::{Chapter, FilterItem, Manga, SourceInfo};
use crate::repo::catalog::ExtensionEntry;
use crate::repo::config::AppConfig;
use crate::repo::registry::InstalledExtension;
use crate::tui::theme::{self, THEMES, Theme};

/// Top-level navigation tabs in the interactive TUI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveTab {
    Browse,
    Extensions,
    Downloads,
    Settings,
}

/// Active focus pane inside the Browse tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowsePane {
    Sources,
    Results,
}

/// Listing mode for the Browse results pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowseMode {
    Popular,
    Latest,
    Search,
    GlobalSearch,
}

/// Modal input focus so typing characters does not trigger global navigation keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputMode {
    Normal,
    SearchManga,
    GlobalSearch,
    FilterExtensions,
    ChapterRange,
    FilterPopup,
    FilterText,
    SettingsOutputDir,
    SettingsPagePrefix,
}

/// Filter mode for the Extensions tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtFilterMode {
    All,
    Installed,
    Updates,
}

impl ExtFilterMode {
    pub fn next(self) -> Self {
        match self {
            Self::All => Self::Installed,
            Self::Installed => Self::Updates,
            Self::Updates => Self::All,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Installed => "Installed",
            Self::Updates => "Updates",
        }
    }
}

/// Status of a single chapter download job in the Downloads tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobStatus {
    Queued,
    FetchingPages,
    Downloading,
    Done,
    Failed(String),
}

/// Live state for a queued/active/completed chapter download.
#[derive(Debug, Clone)]
pub struct DownloadJob {
    pub id: u64,
    pub manga_title: String,
    pub chapter_name: String,
    pub done_pages: usize,
    pub total_pages: usize,
    pub skipped_pages: usize,
    pub failed_pages: usize,
    pub status: JobStatus,
    pub output_dir: PathBuf,
}

/// Collapsible per-source result group for Global Search across installed extensions.
#[derive(Debug, Clone)]
pub struct GlobalSourceGroup {
    pub source: Option<SourceInfo>,
    pub label: String,
    pub mangas: Vec<Manga>,
    pub error: Option<String>,
    pub expanded: bool,
}

/// Flattened visible row inside the collapsible Global Search list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GlobalRow {
    Header(usize),
    Item(usize, usize),
}

/// Sub-screen state when viewing a manga's metadata and chapter list.
#[derive(Debug, Clone)]
pub struct DetailView {
    pub source: SourceInfo,
    pub manga: Manga,
    pub chapters: Vec<Chapter>,
    pub selected_chapter_idx: usize,
    pub checked_indices: BTreeSet<usize>,
    pub synopsis_scroll: u16,
}

/// Events delivered from background `tokio` tasks to the TUI render/event loop.
#[derive(Debug)]
pub enum BgEvent {
    Status(String),
    Error(String),
    CatalogLoaded {
        extensions: Vec<ExtensionEntry>,
        installed: Vec<InstalledExtension>,
    },
    InstalledRefreshed(Vec<InstalledExtension>),
    SourcesLoaded {
        pkg: String,
        sources: Vec<SourceInfo>,
    },
    FiltersLoaded {
        source_id: String,
        filters: Vec<FilterItem>,
    },
    BrowseResults {
        mode: BrowseMode,
        page: u32,
        mangas: Vec<Manga>,
        has_next_page: bool,
    },
    GlobalSearchChunk {
        search_id: u64,
        source: Option<SourceInfo>,
        ext_name: String,
        mangas: Vec<Manga>,
        error: Option<String>,
        completed: usize,
        total: usize,
    },
    MangaDetailLoaded {
        source: SourceInfo,
        manga: Box<Manga>,
        chapters: Vec<Chapter>,
    },
    JobStatus {
        job_id: u64,
        status: JobStatus,
    },
    JobProgress {
        job_id: u64,
        done: usize,
        total: usize,
    },
    JobCompleted {
        job_id: u64,
        downloaded: usize,
        skipped: usize,
        failed: usize,
        total: usize,
    },
}

/// Root state container for the Dmanga interactive TUI.
pub struct AppState {
    pub tab: ActiveTab,
    pub input_mode: InputMode,
    pub status_line: String,
    pub busy: bool,
    /// Index into [THEMES]; cycled with the `t` key.
    pub theme_idx: usize,
    /// Animation clock origin for spinners and shimmer bars.
    started: Instant,

    // Browse tab state
    pub browse_pane: BrowsePane,
    pub browse_mode: BrowseMode,
    pub installed: Vec<InstalledExtension>,
    pub selected_installed_idx: usize,
    pub active_source: Option<SourceInfo>,
    pub active_pkg: Option<String>,
    pub search_input: String,
    pub browse_page: u32,
    pub browse_has_next: bool,
    pub browse_results: Vec<Manga>,
    pub global_groups: Vec<GlobalSourceGroup>,
    pub global_search_id: u64,
    pub global_search_done: usize,
    pub global_search_total: usize,
    pub global_search_errors: usize,
    pub selected_result_idx: usize,
    pub detail: Option<DetailView>,
    pub range_input: String,
    pub source_filters: Vec<FilterItem>,
    pub source_filters_default: Vec<FilterItem>,
    pub filter_selected_idx: usize,
    pub expanded_filter_groups: BTreeSet<usize>,

    // Extensions tab state
    pub catalog: Vec<ExtensionEntry>,
    pub ext_filter_input: String,
    pub ext_filter_mode: ExtFilterMode,
    pub ext_lang_idx: usize,
    pub selected_ext_idx: usize,

    // Downloads tab state
    pub jobs: Vec<DownloadJob>,
    pub selected_job_idx: usize,
    pub next_job_id: u64,
    pub output_root: PathBuf,

    // Settings tab state
    pub config: AppConfig,
    pub config_path: PathBuf,
    pub selected_setting_idx: usize,
    pub output_dir_input: String,
    pub page_prefix_input: String,
}

pub const LANG_FILTERS: &[&str] = &["all", "en", "ja", "id"];

impl AppState {
    pub fn new(config: AppConfig, config_path: PathBuf, output_override: Option<PathBuf>) -> Self {
        let theme_idx = theme::index_by_name(&config.theme);
        let ext_lang_idx = LANG_FILTERS
            .iter()
            .position(|l| l.eq_ignore_ascii_case(&config.default_lang))
            .unwrap_or(0);
        let output_root = output_override.unwrap_or_else(|| config.output_dir.clone());
        Self {
            tab: ActiveTab::Browse,
            input_mode: InputMode::Normal,
            status_line: "Loading extension catalog...".to_string(),
            busy: true,
            theme_idx,
            started: Instant::now(),

            browse_pane: BrowsePane::Sources,
            browse_mode: BrowseMode::Popular,
            installed: Vec::new(),
            selected_installed_idx: 0,
            active_source: None,
            active_pkg: None,
            search_input: String::new(),
            browse_page: 1,
            browse_has_next: false,
            browse_results: Vec::new(),
            global_groups: Vec::new(),
            global_search_id: 0,
            global_search_done: 0,
            global_search_total: 0,
            global_search_errors: 0,
            selected_result_idx: 0,
            detail: None,
            range_input: String::new(),
            source_filters: Vec::new(),
            source_filters_default: Vec::new(),
            filter_selected_idx: 0,
            expanded_filter_groups: BTreeSet::new(),

            catalog: Vec::new(),
            ext_filter_input: String::new(),
            ext_filter_mode: ExtFilterMode::All,
            ext_lang_idx,
            selected_ext_idx: 0,

            jobs: Vec::new(),
            selected_job_idx: 0,
            next_job_id: 1,
            output_root,

            config,
            config_path,
            selected_setting_idx: 0,
            output_dir_input: String::new(),
            page_prefix_input: String::new(),
        }
    }

    pub fn theme(&self) -> Theme {
        THEMES[self.theme_idx % THEMES.len()]
    }

    pub fn cycle_theme(&mut self) {
        self.set_theme_idx(theme::next_index(self.theme_idx));
    }

    pub fn set_theme_idx(&mut self, idx: usize) {
        self.theme_idx = idx % THEMES.len();
        self.config.theme = self.theme().name.to_string();
        self.status_line = format!("Theme: {}", self.theme().name);
    }

    /// Milliseconds since startup, driving all frame-based animations.
    pub fn anim_ms(&self) -> u128 {
        self.started.elapsed().as_millis()
    }

    pub fn global_rows(&self) -> Vec<GlobalRow> {
        let mut rows = Vec::new();
        for (g_idx, group) in self.global_groups.iter().enumerate() {
            rows.push(GlobalRow::Header(g_idx));
            if group.expanded {
                for m_idx in 0..group.mangas.len() {
                    rows.push(GlobalRow::Item(g_idx, m_idx));
                }
            }
        }
        rows
    }

    pub fn global_total_hits(&self) -> usize {
        self.global_groups.iter().map(|g| g.mangas.len()).sum()
    }

    pub fn active_lang_filter(&self) -> &'static str {
        LANG_FILTERS[self.ext_lang_idx % LANG_FILTERS.len()]
    }

    /// True when the active source has filters modified from their default state.
    pub fn has_active_filters(&self) -> bool {
        !self.source_filters.is_empty() && self.source_filters != self.source_filters_default
    }

    pub fn active_job_count(&self) -> usize {
        self.jobs
            .iter()
            .filter(|j| {
                matches!(
                    j.status,
                    JobStatus::Queued | JobStatus::FetchingPages | JobStatus::Downloading
                )
            })
            .count()
    }

    pub fn find_installed(&self, pkg: &str) -> Option<&InstalledExtension> {
        self.installed.iter().find(|e| e.package_name == pkg)
    }

    /// Returns filtered extension catalog rows matching current language, status, and search query.
    pub fn filtered_extensions(&self) -> Vec<&ExtensionEntry> {
        let q = self.ext_filter_input.trim().to_ascii_lowercase();
        let lang = self.active_lang_filter();

        self.catalog
            .iter()
            .filter(|ext| {
                if lang != "all"
                    && !ext
                        .sources
                        .iter()
                        .any(|s| s.language.eq_ignore_ascii_case(lang))
                {
                    return false;
                }
                match self.ext_filter_mode {
                    ExtFilterMode::All => {}
                    ExtFilterMode::Installed => {
                        if self.find_installed(&ext.package_name).is_none() {
                            return false;
                        }
                    }
                    ExtFilterMode::Updates => {
                        let Some(inst) = self.find_installed(&ext.package_name) else {
                            return false;
                        };
                        if ext.version_code_num() <= inst.version_code {
                            return false;
                        }
                    }
                }
                if !q.is_empty() {
                    let in_name = ext.name.to_ascii_lowercase().contains(&q);
                    let in_pkg = ext.package_name.to_ascii_lowercase().contains(&q);
                    if !in_name && !in_pkg {
                        return false;
                    }
                }
                true
            })
            .collect()
    }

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
                    "Ready: {} catalog extensions, {} installed. Press '?' or see footer shortcuts.",
                    self.catalog.len(),
                    self.installed.len()
                );
            }
            BgEvent::InstalledRefreshed(installed) => {
                self.busy = false;
                self.installed = installed;
                self.clamp_selections();
            }
            BgEvent::SourcesLoaded { pkg, sources } => {
                self.busy = false;
                let chosen = sources
                    .iter()
                    .find(|s| s.lang.eq_ignore_ascii_case("en"))
                    .or_else(|| sources.first())
                    .cloned();
                self.active_pkg = Some(pkg);
                if let Some(src) = chosen {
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
                    "Loaded '{}' ({} chapters). Space: select, r: range, d: download, Esc: back.",
                    manga.title,
                    chapters.len()
                );
                self.detail = Some(DetailView {
                    source,
                    manga,
                    chapters,
                    selected_chapter_idx: 0,
                    checked_indices: BTreeSet::new(),
                    synopsis_scroll: 0,
                });
            }
            BgEvent::JobStatus { job_id, status } => {
                if let Some(job) = self.jobs.iter_mut().find(|j| j.id == job_id) {
                    job.status = status;
                }
            }
            BgEvent::JobProgress {
                job_id,
                done,
                total,
            } => {
                if let Some(job) = self.jobs.iter_mut().find(|j| j.id == job_id) {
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
                if let Some(job) = self.jobs.iter_mut().find(|j| j.id == job_id) {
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

    pub fn clamp_selections(&mut self) {
        if !self.installed.is_empty() {
            self.selected_installed_idx = self.selected_installed_idx.min(self.installed.len() - 1);
        } else {
            self.selected_installed_idx = 0;
        }
        let ext_len = self.filtered_extensions().len();
        if ext_len > 0 {
            self.selected_ext_idx = self.selected_ext_idx.min(ext_len - 1);
        } else {
            self.selected_ext_idx = 0;
        }
        if !self.jobs.is_empty() {
            self.selected_job_idx = self.selected_job_idx.min(self.jobs.len() - 1);
        } else {
            self.selected_job_idx = 0;
        }
    }
}
