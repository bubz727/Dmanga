use serde::{Deserialize, Serialize};
use url::Url;

use crate::error::{DmangaError, Result};

/// Default Keiyoushi extension repository catalog URL.
pub const DEFAULT_KEIYOUSHI_INDEX_URL: &str =
    "https://raw.githubusercontent.com/keiyoushi/extensions/repo/index.json";

/// Root schema of Keiyoushi's `index.json`.
/// Uses defensive `#[serde(default)]` annotations so upstream field additions never break parsing.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoIndex {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub extension_list: ExtensionList,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionList {
    #[serde(default)]
    pub extensions: Vec<ExtensionEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionEntry {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub package_name: String,
    #[serde(default)]
    pub resources: ExtensionResources,
    #[serde(default)]
    pub extension_lib: String,
    #[serde(default)]
    pub version_code: String,
    #[serde(default)]
    pub version_name: String,
    #[serde(default)]
    pub content_warning: String,
    #[serde(default)]
    pub sources: Vec<CatalogSourceEntry>,
}

impl ExtensionEntry {
    /// Parses `version_code` as an integer for reliable upgrade comparisons.
    pub fn version_code_num(&self) -> u64 {
        self.version_code.parse::<u64>().unwrap_or(0)
    }

    /// Returns unique language codes advertised by this extension's sources.
    pub fn languages(&self) -> Vec<&str> {
        let mut langs: Vec<&str> = self.sources.iter().map(|s| s.language.as_str()).collect();
        langs.sort_unstable();
        langs.dedup();
        langs
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionResources {
    #[serde(default)]
    pub apk_url: Option<String>,
    #[serde(default)]
    pub icon_url: Option<String>,
    #[serde(default)]
    pub jar_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogSourceEntry {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub language: String,
    #[serde(default)]
    pub home_url: String,
}

/// Normalizes a URL host by lowercasing and stripping a leading `www.` prefix.
pub fn normalize_host(raw_url: &str) -> Result<String> {
    let parsed = Url::parse(raw_url)
        .map_err(|e| DmangaError::InvalidUrl(raw_url.to_string(), e.to_string()))?;
    let host = parsed
        .host_str()
        .ok_or_else(|| DmangaError::InvalidUrl(raw_url.to_string(), "missing host".to_string()))?;
    let lower = host.to_ascii_lowercase();
    Ok(lower.strip_prefix("www.").unwrap_or(&lower).to_string())
}

/// Checks whether an input URL host matches a source's `home_url` host (exact or subdomain match).
pub fn host_matches(input_host: &str, home_url: &str) -> bool {
    let Ok(home_host) = normalize_host(home_url) else {
        return false;
    };
    input_host == home_host || input_host.ends_with(&format!(".{home_host}"))
}

impl RepoIndex {
    /// Finds an extension by exact package name or case-insensitive display name.
    pub fn find_by_pkg_or_name(&self, query: &str) -> Option<&ExtensionEntry> {
        let q = query.trim();
        self.extension_list
            .extensions
            .iter()
            .find(|ext| ext.package_name.eq_ignore_ascii_case(q))
            .or_else(|| {
                self.extension_list
                    .extensions
                    .iter()
                    .find(|ext| ext.name.eq_ignore_ascii_case(q))
            })
            .or_else(|| {
                let q_lower = q.to_ascii_lowercase();
                self.extension_list.extensions.iter().find(|ext| {
                    ext.package_name
                        .to_ascii_lowercase()
                        .ends_with(&format!(".{q_lower}"))
                })
            })
    }

    /// Finds all extensions whose `sources[].homeUrl` matches the given URL's host.
    pub fn find_by_url(&self, raw_url: &str) -> Result<Vec<&ExtensionEntry>> {
        let host = normalize_host(raw_url)?;
        let matches = self
            .extension_list
            .extensions
            .iter()
            .filter(|ext| {
                ext.sources
                    .iter()
                    .any(|src| host_matches(&host, &src.home_url))
            })
            .collect();
        Ok(matches)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_www_and_matches_subdomains() {
        assert_eq!(
            normalize_host("https://www.MangaDex.org/title/abc").unwrap(),
            "mangadex.org"
        );
        assert!(host_matches("mangadex.org", "https://mangadex.org"));
        assert!(host_matches("api.mangadex.org", "https://mangadex.org"));
        assert!(!host_matches("notmangadex.org", "https://mangadex.org"));
    }

    #[test]
    fn finds_extension_by_url_and_short_name() {
        let index: RepoIndex = serde_json::from_str(
            r#"{
                "name": "Keiyoushi",
                "extensionList": {
                    "extensions": [{
                        "name": "MangaDex",
                        "packageName": "eu.kanade.tachiyomi.extension.all.mangadex",
                        "versionCode": "106006",
                        "versionName": "1.6.6",
                        "extensionLib": "1.6",
                        "resources": {
                            "jarUrl": "https://example.com/mangadex.jar"
                        },
                        "sources": [{
                            "id": "2499283573021220255",
                            "name": "MangaDex",
                            "language": "en",
                            "homeUrl": "https://mangadex.org"
                        }]
                    }]
                }
            }"#,
        )
        .unwrap();

        assert!(index.find_by_pkg_or_name("mangadex").is_some());
        assert!(index.find_by_pkg_or_name("MangaDex").is_some());
        let matches = index
            .find_by_url("https://www.mangadex.org/title/12345")
            .unwrap();
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].version_code_num(), 106006);
    }
}
