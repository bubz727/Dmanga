use serde::{Deserialize, Serialize};

/// Backend-agnostic representation of a manga publication status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum MangaStatus {
    #[default]
    Unknown,
    Ongoing,
    Completed,
    Licensed,
    PublishingFinished,
    Cancelled,
    OnHiatus,
}

impl std::fmt::Display for MangaStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let label = match self {
            Self::Unknown => "UNKNOWN",
            Self::Ongoing => "ONGOING",
            Self::Completed => "COMPLETED",
            Self::Licensed => "LICENSED",
            Self::PublishingFinished => "PUBLISHING_FINISHED",
            Self::Cancelled => "CANCELLED",
            Self::OnHiatus => "ON_HIATUS",
        };
        f.write_str(label)
    }
}

/// Backend-agnostic descriptor of a loaded content source.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceInfo {
    pub id: String,
    pub name: String,
    pub lang: String,
    pub base_url: String,
    pub supports_latest: bool,
}

/// Backend-agnostic manga metadata model shared across CLI, TUI, and downloader layers.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manga {
    pub url: String,
    pub title: String,
    pub thumbnail_url: Option<String>,
    pub author: Option<String>,
    pub artist: Option<String>,
    pub description: Option<String>,
    #[serde(default)]
    pub genres: Vec<String>,
    #[serde(default)]
    pub status: MangaStatus,
    /// Opaque provider-specific metadata carried between requests (e.g. extensionLib 1.6 `memo`).
    #[serde(default = "default_empty_object")]
    pub memo: serde_json::Value,
}

/// Paginated manga listing returned by popular, latest, and search queries.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MangasPage {
    pub mangas: Vec<Manga>,
    pub has_next_page: bool,
}

/// Backend-agnostic chapter metadata entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Chapter {
    pub url: String,
    pub name: String,
    pub number: f32,
    pub date_upload: i64,
    pub scanlator: Option<String>,
    /// Opaque provider-specific metadata carried between chapter list and page list calls.
    #[serde(default = "default_empty_object")]
    pub memo: serde_json::Value,
}

fn default_empty_object() -> serde_json::Value {
    serde_json::json!({})
}

/// Backend-agnostic chapter page entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub index: usize,
    pub url: String,
    pub image_url: Option<String>,
    #[serde(default)]
    pub headers: std::collections::HashMap<String, String>,
    /// True when the extension attaches a custom image interceptor (e.g. tile descrambling)
    /// so the downloader must route image fetching through `ExtensionProvider::fetch_image`.
    #[serde(default)]
    pub requires_provider_fetch: bool,
}

/// Backend-agnostic source search filter definition and mutable state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum FilterItem {
    Header {
        name: String,
    },
    Separator {
        #[serde(default)]
        name: String,
    },
    Text {
        name: String,
        #[serde(default)]
        state: String,
    },
    CheckBox {
        name: String,
        #[serde(default)]
        state: bool,
    },
    /// Three-state toggle: `0` = ignore, `1` = include, `2` = exclude.
    TriState {
        name: String,
        #[serde(default)]
        state: u8,
    },
    Select {
        name: String,
        #[serde(default)]
        values: Vec<String>,
        #[serde(default)]
        state: usize,
    },
    Sort {
        name: String,
        #[serde(default)]
        values: Vec<String>,
        #[serde(default)]
        index: Option<usize>,
        #[serde(default)]
        ascending: bool,
    },
    Group {
        name: String,
        #[serde(default)]
        items: Vec<FilterItem>,
    },
}
