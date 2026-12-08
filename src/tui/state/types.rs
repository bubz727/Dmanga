use std::collections::BTreeSet;
use std::path::PathBuf;

use crate::model::{Chapter, FilterItem, Manga, SourceInfo};
use crate::providers::keiyoushi::catalog::ExtensionEntry;
use crate::providers::keiyoushi::registry::InstalledExtension;

pub const LANG_FILTERS: &[&str] = &["all", "en", "ja", "id"];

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

/// Backend provider filter for the Extensions tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderFilter {
    All,
    Keiyoushi,
    HaruNeko,
}

impl ProviderFilter {
    pub fn next(self) -> Self {
        match self {
            Self::All => Self::Keiyoushi,
            Self::Keiyoushi => Self::HaruNeko,
            Self::HaruNeko => Self::All,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Keiyoushi => "Keiyoushi",
            Self::HaruNeko => "HaruNeko",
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
    Cancelled,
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
    pub chapter_dir: PathBuf,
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
    pub chapters_asc: bool,
    pub scanlators: Vec<String>,
    pub selected_scanlator: Option<usize>,
    pub selected_chapter_idx: usize,
    pub checked_indices: BTreeSet<usize>,
    pub synopsis_scroll: u16,
}

impl DetailView {
    /// Collects unique non-empty scanlator names sorted alphabetically.
    pub fn collect_scanlators(chapters: &[Chapter]) -> Vec<String> {
        let mut set: BTreeSet<String> = BTreeSet::new();
        for ch in chapters {
            if let Some(scan) = ch.scanlator.as_deref().map(str::trim)
                && !scan.is_empty()
            {
                set.insert(scan.to_string());
            }
        }
        set.into_iter().collect()
    }

    /// Returns the active scanlator filter label, or `"All"` when unfiltered.
    pub fn active_scanlator(&self) -> Option<&str> {
        self.selected_scanlator
            .and_then(|i| self.scanlators.get(i))
            .map(String::as_str)
    }

    /// Returns the underlying indices in `self.chapters` matching the active scanlator filter,
    /// ordered according to `self.chapters_asc`.
    pub fn visible_chapter_indices(&self) -> Vec<usize> {
        let filter = self.active_scanlator();
        let mut indices: Vec<usize> = self
            .chapters
            .iter()
            .enumerate()
            .filter(|(_, ch)| match filter {
                Some(target) => ch.scanlator.as_deref().map(str::trim) == Some(target),
                None => true,
            })
            .map(|(idx, _)| idx)
            .collect();
        if self.chapters_asc {
            indices.reverse();
        }
        indices
    }

    /// Maps a visible chapter list row index to the underlying index in `self.chapters`.
    pub fn chapter_index_at(&self, display_row: usize) -> Option<usize> {
        self.visible_chapter_indices().get(display_row).copied()
    }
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
    CatalogSilentlyRefreshed {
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
