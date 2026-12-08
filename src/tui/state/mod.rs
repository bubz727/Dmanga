mod events;
mod types;

pub use types::*;

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::Instant;

use crate::config::AppConfig;
use crate::model::{FilterItem, Manga, SourceInfo};
use crate::providers::keiyoushi::catalog::ExtensionEntry;
use crate::providers::keiyoushi::registry::InstalledExtension;
use crate::providers::{ProviderKind, provider_kind_for_id};
use crate::tui::theme::{self, Theme};

/// Root state container for the Dmanga interactive TUI.
pub struct AppState {
    pub tab: ActiveTab,
    pub input_mode: InputMode,
    pub status_line: String,
    pub busy: bool,
    /// Loaded built-in and custom user themes; cycled with the `t` key.
    pub themes: Vec<Theme>,
    /// Index into `themes`.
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
    pub ext_provider_filter: ProviderFilter,
    pub ext_lang_idx: usize,
    pub selected_ext_idx: usize,

    // Downloads tab state
    pub jobs: Vec<DownloadJob>,
    pub selected_job_idx: usize,
    pub selected_job_ids: BTreeSet<u64>,
    pub next_job_id: u64,
    pub output_root: PathBuf,

    // Settings tab state
    pub config: AppConfig,
    pub config_path: PathBuf,
    pub selected_setting_idx: usize,
    pub output_dir_input: String,
    pub page_prefix_input: String,
}

impl AppState {
    pub fn new(
        config: AppConfig,
        config_path: PathBuf,
        themes: Vec<Theme>,
        output_override: Option<PathBuf>,
    ) -> Self {
        let themes = if themes.is_empty() {
            theme::builtin_themes()
        } else {
            themes
        };
        let theme_idx = theme::index_by_name(&themes, &config.theme);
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
            themes,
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
            ext_provider_filter: ProviderFilter::All,
            ext_lang_idx,
            selected_ext_idx: 0,

            jobs: Vec::new(),
            selected_job_idx: 0,
            selected_job_ids: BTreeSet::new(),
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
        self.themes[self.theme_idx % self.themes.len()].clone()
    }

    pub fn set_theme_idx(&mut self, idx: usize) {
        self.theme_idx = idx % self.themes.len();
        let name = self.themes[self.theme_idx].name.clone();
        self.config.theme = name.clone();
        self.status_line = format!("Theme: {name}");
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
                match self.ext_provider_filter {
                    ProviderFilter::All => {}
                    ProviderFilter::Keiyoushi => {
                        if provider_kind_for_id(&ext.package_name) != ProviderKind::Keiyoushi {
                            return false;
                        }
                    }
                    ProviderFilter::HaruNeko => {
                        if provider_kind_for_id(&ext.package_name) != ProviderKind::HaruNeko {
                            return false;
                        }
                    }
                }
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
