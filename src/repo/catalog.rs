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

const SHARED_HOSTING_SUFFIXES: &[&str] = &[
    "github.io",
    "blogspot.com",
    "wordpress.com",
    "netlify.app",
    "pages.dev",
    "vercel.app",
    "herokuapp.com",
    "tumblr.com",
];

/// Checks whether an input URL host matches a source's `home_url` host (exact or subdomain match).
pub fn host_matches(input_host: &str, home_url: &str) -> bool {
    let Ok(home_host) = normalize_host(home_url) else {
        return false;
    };
    input_host == home_host || input_host.ends_with(&format!(".{home_host}"))
}

/// Checks whether two hosts share the same registrable root domain (e.g. `v2.ikiru.wtf` and `v1.ikiru.wtf`),
/// excluding shared multi-tenant hosting suffixes like `github.io` or `blogspot.com`.
fn sibling_domain_matches(input_host: &str, home_url: &str) -> bool {
    let Ok(home_host) = normalize_host(home_url) else {
        return false;
    };
    let (Some(a), Some(b)) = (
        registrable_domain(input_host),
        registrable_domain(&home_host),
    ) else {
        return false;
    };
    a == b && !SHARED_HOSTING_SUFFIXES.contains(&a.as_str())
}

fn registrable_domain(host: &str) -> Option<String> {
    let parts: Vec<&str> = host.split('.').filter(|s| !s.is_empty()).collect();
    if parts.len() < 2 {
        return None;
    }
    let last2 = format!("{}.{}", parts[parts.len() - 2], parts[parts.len() - 1]);
    // Handle common two-level public suffixes (e.g. co.jp, co.id, com.br, co.uk).
    let two_level = matches!(
        last2.as_str(),
        "co.jp" | "ne.jp" | "or.jp" | "co.id" | "or.id" | "com.br" | "co.uk" | "com.au" | "co.kr"
    );
    if two_level && parts.len() >= 3 {
        Some(format!(
            "{}.{}.{}",
            parts[parts.len() - 3],
            parts[parts.len() - 2],
            parts[parts.len() - 1]
        ))
    } else {
        Some(last2)
    }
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
    /// Prefers exact/subdomain matches and falls back to sibling-subdomain mirror matches
    pub fn find_by_url(&self, raw_url: &str) -> Result<Vec<&ExtensionEntry>> {
        let host = normalize_host(raw_url)?;
        let exact: Vec<&ExtensionEntry> = self
            .extension_list
            .extensions
            .iter()
            .filter(|ext| {
                ext.sources
                    .iter()
                    .any(|src| host_matches(&host, &src.home_url))
            })
            .collect();
        if !exact.is_empty() {
            return Ok(exact);
        }

        let sibling: Vec<&ExtensionEntry> = self
            .extension_list
            .extensions
            .iter()
            .filter(|ext| {
                ext.sources
                    .iter()
                    .any(|src| sibling_domain_matches(&host, &src.home_url))
            })
            .collect();
        Ok(sibling)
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
        assert!(sibling_domain_matches(
            "v2.ikiru.wtf",
            "https://v1.ikiru.wtf"
        ));
        assert!(!sibling_domain_matches(
            "a.github.io",
            "https://b.github.io"
        ));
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
