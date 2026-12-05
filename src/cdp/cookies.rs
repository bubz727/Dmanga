use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

use crate::error::Result;
use crate::repo::paths::write_atomic;

/// Single HTTP cookie persisted across sessions (including Cloudflare `cf_clearance`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CookieRecord {
    pub name: String,
    pub value: String,
    pub domain: String,
    #[serde(default = "default_path")]
    pub path: String,
    #[serde(default)]
    pub expires: Option<f64>,
    #[serde(default)]
    pub http_only: bool,
    #[serde(default)]
    pub secure: bool,
}

fn default_path() -> String {
    "/".to_string()
}

/// Persisted session entry for a single normalized host.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DomainSession {
    pub user_agent: Option<String>,
    #[serde(default)]
    pub cookies: Vec<CookieRecord>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct CookieFile {
    #[serde(default)]
    domains: BTreeMap<String, DomainSession>,
}

/// Thread-safe, atomically persisted cookie and User-Agent store (`<data_dir>/cookies/cookies.json`).
pub struct CookieStore {
    file_path: PathBuf,
    inner: RwLock<CookieFile>,
}

impl CookieStore {
    pub async fn load(cookies_dir: &Path) -> Result<Self> {
        let file_path = cookies_dir.join("cookies.json");
        let data = if tokio::fs::try_exists(&file_path).await.unwrap_or(false) {
            let raw = tokio::fs::read(&file_path).await?;
            serde_json::from_slice(&raw).unwrap_or_default()
        } else {
            CookieFile::default()
        };

        Ok(Self {
            file_path,
            inner: RwLock::new(data),
        })
    }

    pub async fn get_session(&self, host: &str) -> Option<DomainSession> {
        let key = normalize_key(host);
        let guard = self.inner.read().await;
        guard.domains.get(&key).cloned()
    }

    pub async fn save_session(&self, host: &str, session: DomainSession) -> Result<()> {
        let key = normalize_key(host);
        let bytes = {
            let mut guard = self.inner.write().await;
            guard.domains.insert(key, session);
            serde_json::to_vec_pretty(&*guard)?
        };
        write_atomic(&self.file_path, &bytes).await
    }

    /// Formats a standard HTTP `Cookie` request header for `host` if cookies are stored.
    pub async fn cookie_header(&self, host: &str) -> Option<String> {
        let session = self.get_session(host).await?;
        if session.cookies.is_empty() {
            return None;
        }
        let joined = session
            .cookies
            .iter()
            .map(|c| format!("{}={}", c.name, c.value))
            .collect::<Vec<_>>()
            .join("; ");
        Some(joined)
    }
}

fn normalize_key(host: &str) -> String {
    let lower = host.trim().to_ascii_lowercase();
    lower.strip_prefix("www.").unwrap_or(&lower).to_string()
}
