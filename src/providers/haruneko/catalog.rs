use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{DmangaError, Result};
use crate::utils::fs::write_atomic;
use crate::utils::host::{host_matches, normalize_host};

/// Static metadata catalog of HaruNeko website connectors (`haruneko-catalog.json`).
///
/// Allows Dmanga to list connectors and match URLs instantaneously in Rust without spawning
/// a Chromium CDP session until a connector is actually invoked.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HaruNekoCatalog {
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub generated_at: String,
    #[serde(default)]
    pub websites: Vec<HaruNekoCatalogEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HaruNekoCatalogEntry {
    pub id: String,
    pub title: String,
    pub url: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

impl HaruNekoCatalogEntry {
    /// Extracts short language tags (e.g. `English` -> `en`, `Indonesian` -> `id`) if advertised.
    pub fn languages(&self) -> Vec<&'static str> {
        let mut langs = Vec::new();
        for tag in &self.tags {
            let code = match tag.as_str() {
                "Language.English" => Some("en"),
                "Language.Indonesian" => Some("id"),
                "Language.Japanese" => Some("ja"),
                "Language.Korean" => Some("ko"),
                "Language.Chinese" => Some("zh"),
                "Language.Spanish" => Some("es"),
                "Language.French" => Some("fr"),
                "Language.Portuguese" => Some("pt"),
                "Language.German" => Some("de"),
                "Language.Russian" => Some("ru"),
                "Language.Arabic" => Some("ar"),
                "Language.Thai" => Some("th"),
                "Language.Vietnamese" => Some("vi"),
                "Language.Multilingual" => Some("all"),
                _ => None,
            };
            if let Some(c) = code
                && !langs.contains(&c)
            {
                langs.push(c);
            }
        }
        if langs.is_empty() {
            langs.push("all");
        }
        langs
    }
}

impl HaruNekoCatalog {
    /// Loads `haruneko-catalog.json` from disk.
    pub async fn load(path: &Path) -> Result<Self> {
        if !tokio::fs::try_exists(path).await.unwrap_or(false) {
            return Err(DmangaError::CatalogNotSynced);
        }
        let raw = tokio::fs::read(path).await?;
        Ok(serde_json::from_slice(&raw)?)
    }

    /// Finds a connector by exact ID (with or without `haruneko:` prefix) or case-insensitive title.
    pub fn find_by_id_or_name(&self, query: &str) -> Option<&HaruNekoCatalogEntry> {
        let q = query.trim();
        let q = q
            .strip_prefix("haruneko:")
            .or_else(|| q.strip_prefix("HARUNEKO:"))
            .unwrap_or(q)
            .trim();
        self.websites
            .iter()
            .find(|w| w.id.eq_ignore_ascii_case(q))
            .or_else(|| {
                self.websites
                    .iter()
                    .find(|w| w.title.eq_ignore_ascii_case(q))
            })
    }

    /// Finds all HaruNeko connectors whose base URL host matches `raw_url`.
    pub fn find_by_url(&self, raw_url: &str) -> Result<Vec<&HaruNekoCatalogEntry>> {
        let host = normalize_host(raw_url)?;
        Ok(self
            .websites
            .iter()
            .filter(|w| host_matches(&host, &w.url))
            .collect())
    }
}

/// Persistent record of a user-enabled HaruNeko website connector (`haruneko-enabled.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnabledHaruNekoSite {
    pub id: String,
    pub title: String,
    pub url: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HaruNekoEnabledRegistry {
    #[serde(default)]
    pub sites: BTreeMap<String, EnabledHaruNekoSite>,
}

impl HaruNekoEnabledRegistry {
    pub async fn load(path: &Path) -> Result<Self> {
        if !tokio::fs::try_exists(path).await.unwrap_or(false) {
            return Ok(Self::default());
        }
        let raw = tokio::fs::read(path).await?;
        Ok(serde_json::from_slice(&raw)?)
    }

    pub async fn save(&self, path: &Path) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(self)?;
        write_atomic(path, &bytes).await
    }

    pub fn enable(&mut self, entry: &HaruNekoCatalogEntry) -> EnabledHaruNekoSite {
        let rec = EnabledHaruNekoSite {
            id: entry.id.clone(),
            title: entry.title.clone(),
            url: entry.url.clone(),
        };
        self.sites.insert(rec.id.clone(), rec.clone());
        rec
    }

    pub fn disable(&mut self, id_or_name: &str) -> Option<EnabledHaruNekoSite> {
        let q = id_or_name.trim();
        let q = q.strip_prefix("haruneko:").unwrap_or(q).trim();
        let key = self
            .sites
            .iter()
            .find(|(id, site)| id.eq_ignore_ascii_case(q) || site.title.eq_ignore_ascii_case(q))
            .map(|(id, _)| id.clone())?;
        self.sites.remove(&key)
    }

    pub fn is_enabled(&self, id: &str) -> bool {
        self.sites.contains_key(id)
    }
}

/// Discovers `haruneko-engine.js` from env override, `<data_root>/engines/`, exe dir, or dev tree.
pub fn discover_haruneko_engine(data_root: &Path) -> Option<PathBuf> {
    if let Ok(env_path) = std::env::var("DMANGA_HARUNEKO_ENGINE") {
        let p = PathBuf::from(env_path);
        if p.is_file() {
            return Some(p);
        }
    }

    let data_candidate = data_root.join("engines").join("haruneko-engine.js");
    if data_candidate.is_file() {
        return Some(data_candidate);
    }

    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let sibling = dir.join("haruneko-engine.js");
        if sibling.is_file() {
            return Some(sibling);
        }
    }

    let dev = PathBuf::from("engines/haruneko/dist/haruneko-engine.js");
    if dev.is_file() {
        return Some(dev);
    }

    None
}

/// Discovers `haruneko-catalog.json` from `<data_root>/engines/`, exe dir, or dev tree.
pub fn discover_haruneko_catalog(data_root: &Path) -> Option<PathBuf> {
    let data_candidate = data_root.join("engines").join("haruneko-catalog.json");
    if data_candidate.is_file() {
        return Some(data_candidate);
    }

    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let sibling = dir.join("haruneko-catalog.json");
        if sibling.is_file() {
            return Some(sibling);
        }
    }

    let dev = PathBuf::from("engines/haruneko/dist/haruneko-catalog.json");
    if dev.is_file() {
        return Some(dev);
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn catalog_lookup_url_matching_and_enabled_registry_roundtrip() {
        let catalog = HaruNekoCatalog {
            version: "1".to_string(),
            generated_at: "2026-12-07T00:00:00Z".to_string(),
            websites: vec![
                HaruNekoCatalogEntry {
                    id: "shueishamangaplus".to_string(),
                    title: "MANGA Plus by Shueisha".to_string(),
                    url: "https://mangaplus.shueisha.co.jp".to_string(),
                    tags: vec!["Language.English".to_string(), "Media.Manga".to_string()],
                },
                HaruNekoCatalogEntry {
                    id: "weebcentral".to_string(),
                    title: "WeebCentral".to_string(),
                    url: "https://weebcentral.com".to_string(),
                    tags: vec!["Language.English".to_string()],
                },
            ],
        };

        assert_eq!(
            catalog
                .find_by_id_or_name("haruneko:shueishamangaplus")
                .unwrap()
                .title,
            "MANGA Plus by Shueisha"
        );
        assert_eq!(
            catalog.find_by_id_or_name("weebcentral").unwrap().id,
            "weebcentral"
        );
        let url_hits = catalog
            .find_by_url("https://mangaplus.shueisha.co.jp/titles/100269")
            .unwrap();
        assert_eq!(url_hits.len(), 1);
        assert_eq!(url_hits[0].id, "shueishamangaplus");
        assert_eq!(url_hits[0].languages(), vec!["en"]);

        let tmp = tempfile::tempdir().unwrap();
        let reg_path = tmp.path().join("haruneko-enabled.json");
        let mut reg = HaruNekoEnabledRegistry::load(&reg_path).await.unwrap();
        assert!(reg.sites.is_empty());

        reg.enable(url_hits[0]);
        assert!(reg.is_enabled("shueishamangaplus"));
        reg.save(&reg_path).await.unwrap();

        let mut loaded = HaruNekoEnabledRegistry::load(&reg_path).await.unwrap();
        assert!(loaded.is_enabled("shueishamangaplus"));
        assert!(loaded.disable("haruneko:shueishamangaplus").is_some());
        assert!(!loaded.is_enabled("shueishamangaplus"));
    }
}
