use std::time::Duration;

use reqwest::StatusCode;
use reqwest::header::{ETAG, IF_NONE_MATCH};
use sha2::{Digest, Sha256};

use crate::config::AppPaths;
use crate::error::{DmangaError, Result};
use crate::providers::keiyoushi::catalog::{
    DEFAULT_KEIYOUSHI_INDEX_URL, ExtensionEntry, RepoIndex,
};
use crate::providers::keiyoushi::registry::{InstalledExtension, InstalledRegistry};
use crate::utils::fs::write_atomic;
use crate::utils::host::normalize_host;

/// Outcome of synchronizing the remote extension catalog.
#[derive(Debug, Clone)]
pub struct SyncReport {
    pub updated: bool,
    pub total_extensions: usize,
    pub repo_name: String,
}

/// Outcome of updating one or more installed extensions.
#[derive(Debug, Clone)]
pub struct UpdateReport {
    pub updated: Vec<InstalledExtension>,
    pub up_to_date: usize,
}

/// High-level manager for the Keiyoushi extension catalog and locally installed `.jar` artifacts.
pub struct ExtensionStore {
    paths: AppPaths,
    http: reqwest::Client,
    index_url: String,
}

impl ExtensionStore {
    /// Creates an [ExtensionStore] pointing at the default Keiyoushi repository.
    pub fn new(paths: AppPaths) -> Result<Self> {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(20))
            .timeout(Duration::from_secs(60))
            .user_agent("Dmanga/2.0.0-alpha.1")
            .build()?;
        Ok(Self {
            paths,
            http,
            index_url: DEFAULT_KEIYOUSHI_INDEX_URL.to_string(),
        })
    }

    /// Creates an [ExtensionStore] pointing at a custom catalog URL (used in tests).
    #[cfg(test)]
    pub(crate) fn with_index_url(paths: AppPaths, index_url: String) -> Result<Self> {
        let mut store = Self::new(paths)?;
        store.index_url = index_url;
        Ok(store)
    }

    pub fn paths(&self) -> &AppPaths {
        &self.paths
    }

    /// Synchronizes `index.json` using HTTP `ETag` conditional requests to avoid redundant downloads.
    pub async fn sync(&self) -> Result<SyncReport> {
        self.paths.ensure_dirs().await?;

        let mut req = self.http.get(&self.index_url);
        if tokio::fs::try_exists(self.paths.index_json())
            .await
            .unwrap_or(false)
            && let Ok(etag) = tokio::fs::read_to_string(self.paths.index_etag()).await
        {
            let trimmed = etag.trim();
            if !trimmed.is_empty() {
                req = req.header(IF_NONE_MATCH, trimmed);
            }
        }

        let resp = req.send().await?;
        if resp.status() == StatusCode::NOT_MODIFIED {
            let index = self.load_catalog().await?;
            return Ok(SyncReport {
                updated: false,
                total_extensions: index.extension_list.extensions.len(),
                repo_name: index.name,
            });
        }

        let resp = resp.error_for_status()?;
        let new_etag = resp
            .headers()
            .get(ETAG)
            .and_then(|v| v.to_str().ok())
            .map(ToOwned::to_owned);
        let bytes = resp.bytes().await?;

        // Validate JSON before atomically replacing the cached index.
        let index: RepoIndex = serde_json::from_slice(&bytes)?;
        write_atomic(&self.paths.index_json(), &bytes).await?;
        if let Some(etag) = new_etag {
            write_atomic(&self.paths.index_etag(), etag.as_bytes()).await?;
        }

        Ok(SyncReport {
            updated: true,
            total_extensions: index.extension_list.extensions.len(),
            repo_name: index.name,
        })
    }

    /// Loads the cached `index.json` from disk.
    pub async fn load_catalog(&self) -> Result<RepoIndex> {
        let path = self.paths.index_json();
        if !tokio::fs::try_exists(&path).await.unwrap_or(false) {
            return Err(DmangaError::CatalogNotSynced);
        }
        let raw = tokio::fs::read(&path).await?;
        Ok(serde_json::from_slice(&raw)?)
    }

    /// Loads the cached catalog, syncing automatically if no local cache exists yet.
    pub async fn load_or_sync_catalog(&self) -> Result<RepoIndex> {
        let (index, _) = self.load_or_sync_catalog_tracked().await?;
        Ok(index)
    }

    async fn load_or_sync_catalog_tracked(&self) -> Result<(RepoIndex, bool)> {
        match self.load_catalog().await {
            Ok(index) => Ok((index, false)),
            Err(DmangaError::CatalogNotSynced) => {
                self.sync().await?;
                Ok((self.load_catalog().await?, true))
            }
            Err(e) => Err(e),
        }
    }

    /// Loads the local `installed.json` registry.
    pub async fn load_installed(&self) -> Result<InstalledRegistry> {
        InstalledRegistry::load(&self.paths.installed_json()).await
    }

    /// Installs (or reinstalls) an extension by package name or display name.
    ///
    /// Automatically syncs the catalog once if the requested extension is absent from a stale
    /// local cache or if its cached `jarUrl` returns `404 Not Found`.
    pub async fn install(&self, pkg_or_name: &str) -> Result<InstalledExtension> {
        self.paths.ensure_dirs().await?;
        let (mut index, mut synced) = self.load_or_sync_catalog_tracked().await?;
        if index.find_by_pkg_or_name(pkg_or_name).is_none() && !synced {
            let report = self.sync().await?;
            synced = true;
            if report.updated {
                index = self.load_catalog().await?;
            }
        }
        let entry = index
            .find_by_pkg_or_name(pkg_or_name)
            .ok_or_else(|| DmangaError::ExtensionNotFound(pkg_or_name.to_string()))?;
        if synced {
            self.download_and_register(entry).await
        } else {
            self.download_and_register_with_resync(entry).await
        }
    }

    /// Updates a specific installed extension, or all installed extensions when `pkg_or_name` is `None`.
    pub async fn update(&self, pkg_or_name: Option<&str>) -> Result<UpdateReport> {
        self.sync().await?;
        let index = self.load_catalog().await?;
        let installed = self.load_installed().await?;

        let targets: Vec<InstalledExtension> = match pkg_or_name {
            Some(q) => {
                let entry = index
                    .find_by_pkg_or_name(q)
                    .ok_or_else(|| DmangaError::ExtensionNotFound(q.to_string()))?;
                let existing = installed
                    .extensions
                    .get(&entry.package_name)
                    .cloned()
                    .ok_or_else(|| DmangaError::ExtensionNotFound(q.to_string()))?;
                vec![existing]
            }
            None => installed.extensions.values().cloned().collect(),
        };

        let mut updated = Vec::new();
        let mut up_to_date = 0usize;

        for current in targets {
            let Some(latest) = index.find_by_pkg_or_name(&current.package_name) else {
                continue;
            };
            let jar_missing = !tokio::fs::try_exists(&current.jar_path)
                .await
                .unwrap_or(false);
            if latest.version_code_num() > current.version_code || jar_missing {
                let new_ext = self.download_and_register(latest).await?;
                if current.jar_path != new_ext.jar_path {
                    let _ = tokio::fs::remove_file(&current.jar_path).await;
                }
                updated.push(new_ext);
            } else {
                up_to_date += 1;
            }
        }

        Ok(UpdateReport {
            updated,
            up_to_date,
        })
    }

    /// Removes an installed extension `.jar` and deletes its registry entry.
    pub async fn remove(&self, pkg_or_name: &str) -> Result<InstalledExtension> {
        let mut installed = self.load_installed().await?;
        let q = pkg_or_name.trim();
        let key = installed
            .extensions
            .iter()
            .find(|(pkg, ext)| {
                pkg.eq_ignore_ascii_case(q)
                    || ext.name.eq_ignore_ascii_case(q)
                    || pkg
                        .to_ascii_lowercase()
                        .ends_with(&format!(".{}", q.to_ascii_lowercase()))
            })
            .map(|(pkg, _)| pkg.clone())
            .ok_or_else(|| DmangaError::ExtensionNotFound(pkg_or_name.to_string()))?;

        let removed = installed
            .extensions
            .remove(&key)
            .ok_or_else(|| DmangaError::ExtensionNotFound(pkg_or_name.to_string()))?;
        let _ = tokio::fs::remove_file(&removed.jar_path).await;
        installed.save(&self.paths.installed_json()).await?;
        Ok(removed)
    }

    /// Finds the best matching extension for `raw_url` and installs it automatically if not yet cached.
    pub async fn ensure_installed_for_url(&self, raw_url: &str) -> Result<InstalledExtension> {
        let (mut index, mut synced) = self.load_or_sync_catalog_tracked().await?;
        if index.find_by_url(raw_url)?.is_empty() && !synced {
            let report = self.sync().await?;
            synced = true;
            if report.updated {
                index = self.load_catalog().await?;
            }
        }
        let matches = index.find_by_url(raw_url)?;
        if matches.is_empty() {
            let host = normalize_host(raw_url)?;
            return Err(DmangaError::NoExtensionForHost(host));
        }

        let installed = self.load_installed().await?;
        // Prefer an already-installed matching extension first.
        if let Some(existing) = matches
            .iter()
            .find_map(|entry| installed.extensions.get(&entry.package_name))
            && tokio::fs::try_exists(&existing.jar_path)
                .await
                .unwrap_or(false)
        {
            return Ok(existing.clone());
        }

        // Otherwise pick the first matching extension (preferring English/multi-language sources).
        let chosen = matches
            .iter()
            .find(|e| {
                e.sources
                    .iter()
                    .any(|s| s.language == "en" || s.language == "all")
            })
            .copied()
            .unwrap_or(matches[0]);

        if synced {
            self.download_and_register(chosen).await
        } else {
            self.download_and_register_with_resync(chosen).await
        }
    }

    /// Downloads an extension `.jar` and retries once after refreshing `index.json` if the
    /// cached `jarUrl` returns `404 Not Found`.
    ///
    /// Keiyoushi rotates GitHub release tags on every repository build, which invalidates old
    /// `jarUrl` links in a stale local catalog.
    async fn download_and_register_with_resync(
        &self,
        entry: &ExtensionEntry,
    ) -> Result<InstalledExtension> {
        match self.download_and_register(entry).await {
            Ok(ext) => Ok(ext),
            Err(err) if is_http_not_found(&err) => {
                let report = self.sync().await?;
                if !report.updated {
                    return Err(err);
                }
                let refreshed = self.load_catalog().await?;
                let fresh_entry = refreshed
                    .find_by_pkg_or_name(&entry.package_name)
                    .ok_or_else(|| DmangaError::ExtensionNotFound(entry.package_name.clone()))?;
                self.download_and_register(fresh_entry).await
            }
            Err(err) => Err(err),
        }
    }

    async fn download_and_register(&self, entry: &ExtensionEntry) -> Result<InstalledExtension> {
        let jar_url = entry
            .resources
            .jar_url
            .as_deref()
            .filter(|u| !u.trim().is_empty())
            .ok_or_else(|| DmangaError::MissingJarUrl(entry.package_name.clone()))?;

        let bytes = self
            .http
            .get(jar_url)
            .send()
            .await?
            .error_for_status()?
            .bytes()
            .await?;
        // JAR files are ZIP archives starting with magic bytes `PK\x03\x04`.
        if bytes.len() < 4 || &bytes[..4] != b"PK\x03\x04" {
            return Err(DmangaError::CorruptedArtifact(format!(
                "{} is not a valid JAR archive",
                entry.package_name
            )));
        }

        let sha256 = sha256_hex(&bytes);
        let filename = format!("{}-v{}.jar", entry.package_name, entry.version_name);
        let jar_path = self.paths.extensions_dir().join(filename);
        write_atomic(&jar_path, &bytes).await?;

        let record = InstalledExtension {
            package_name: entry.package_name.clone(),
            name: entry.name.clone(),
            version_code: entry.version_code_num(),
            version_name: entry.version_name.clone(),
            extension_lib: entry.extension_lib.clone(),
            jar_path,
            sha256,
        };

        let mut registry = self.load_installed().await?;
        registry
            .extensions
            .insert(record.package_name.clone(), record.clone());
        registry.save(&self.paths.installed_json()).await?;
        Ok(record)
    }
}

fn is_http_not_found(err: &DmangaError) -> bool {
    matches!(err, DmangaError::Http(http_err) if http_err.status() == Some(StatusCode::NOT_FOUND))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn atomic_write_and_registry_roundtrip() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_root(tmp.path().to_path_buf());
        paths.ensure_dirs().await.unwrap();

        let mut reg = InstalledRegistry::default();
        reg.extensions.insert(
            "eu.kanade.tachiyomi.extension.all.mangadex".to_string(),
            InstalledExtension {
                package_name: "eu.kanade.tachiyomi.extension.all.mangadex".to_string(),
                name: "MangaDex".to_string(),
                version_code: 106006,
                version_name: "1.6.6".to_string(),
                extension_lib: "1.6".to_string(),
                jar_path: paths.extensions_dir().join("mangadex.jar"),
                sha256: "abc123".to_string(),
            },
        );
        reg.save(&paths.installed_json()).await.unwrap();

        let loaded = InstalledRegistry::load(&paths.installed_json())
            .await
            .unwrap();
        assert_eq!(loaded.extensions.len(), 1);
        assert_eq!(
            loaded.extensions["eu.kanade.tachiyomi.extension.all.mangadex"].version_code,
            106006
        );
    }

    #[tokio::test]
    async fn install_auto_resyncs_on_stale_jar_404() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://{addr}");

        let stale_index = format!(
            r#"{{
                "name": "Keiyoushi",
                "extensionList": {{
                    "extensions": [{{
                        "name": "DemoExt",
                        "packageName": "eu.kanade.tachiyomi.extension.en.demo",
                        "versionCode": "1",
                        "versionName": "1.6.1",
                        "extensionLib": "1.6",
                        "resources": {{
                            "jarUrl": "{base_url}/releases/old-tag/demo.jar"
                        }},
                        "sources": [{{
                            "id": "1",
                            "name": "Demo",
                            "language": "en",
                            "homeUrl": "https://demo.example"
                        }}]
                    }}]
                }}
            }}"#
        );
        let fresh_index = format!(
            r#"{{
                "name": "Keiyoushi",
                "extensionList": {{
                    "extensions": [{{
                        "name": "DemoExt",
                        "packageName": "eu.kanade.tachiyomi.extension.en.demo",
                        "versionCode": "2",
                        "versionName": "1.6.2",
                        "extensionLib": "1.6",
                        "resources": {{
                            "jarUrl": "{base_url}/releases/new-tag/demo.jar"
                        }},
                        "sources": [{{
                            "id": "1",
                            "name": "Demo",
                            "language": "en",
                            "homeUrl": "https://demo.example"
                        }}]
                    }}]
                }}
            }}"#
        );

        let server = tokio::spawn(async move {
            for _ in 0..3 {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 2048];
                let n = sock.read(&mut buf).await.unwrap();
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");

                let (status, content_type, body): (&str, &str, Vec<u8>) = match path {
                    "/releases/old-tag/demo.jar" => {
                        ("404 Not Found", "text/plain", b"Not Found".to_vec())
                    }
                    "/index.json" => (
                        "200 OK",
                        "application/json",
                        fresh_index.as_bytes().to_vec(),
                    ),
                    "/releases/new-tag/demo.jar" => (
                        "200 OK",
                        "application/java-archive",
                        b"PK\x03\x04dummy-jar-payload".to_vec(),
                    ),
                    _ => ("404 Not Found", "text/plain", b"Not Found".to_vec()),
                };

                let header = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                sock.write_all(header.as_bytes()).await.unwrap();
                sock.write_all(&body).await.unwrap();
            }
        });

        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_root(tmp.path().to_path_buf());
        paths.ensure_dirs().await.unwrap();
        write_atomic(&paths.index_json(), stale_index.as_bytes())
            .await
            .unwrap();

        let store =
            ExtensionStore::with_index_url(paths, format!("{base_url}/index.json")).unwrap();
        let installed = store.install("DemoExt").await.unwrap();
        assert_eq!(installed.version_code, 2);
        assert_eq!(installed.version_name, "1.6.2");

        server.await.unwrap();
    }

    #[tokio::test]
    async fn install_auto_resyncs_when_extension_missing_from_stale_cache() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://{addr}");

        let stale_index = r#"{
            "name": "Keiyoushi",
            "extensionList": {
                "extensions": []
            }
        }"#;
        let fresh_index = format!(
            r#"{{
                "name": "Keiyoushi",
                "extensionList": {{
                    "extensions": [{{
                        "name": "Voratoon",
                        "packageName": "eu.kanade.tachiyomi.extension.id.voratoon",
                        "versionCode": "1",
                        "versionName": "1.6.1",
                        "extensionLib": "1.6",
                        "resources": {{
                            "jarUrl": "{base_url}/releases/new-tag/voratoon.jar"
                        }},
                        "sources": [{{
                            "id": "99",
                            "name": "Voratoon",
                            "language": "id",
                            "homeUrl": "https://voratoon.example"
                        }}]
                    }}]
                }}
            }}"#
        );

        let server = tokio::spawn(async move {
            for _ in 0..2 {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 2048];
                let n = sock.read(&mut buf).await.unwrap();
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");

                let (status, content_type, body): (&str, &str, Vec<u8>) = match path {
                    "/index.json" => (
                        "200 OK",
                        "application/json",
                        fresh_index.as_bytes().to_vec(),
                    ),
                    "/releases/new-tag/voratoon.jar" => (
                        "200 OK",
                        "application/java-archive",
                        b"PK\x03\x04dummy-voratoon-jar".to_vec(),
                    ),
                    _ => ("404 Not Found", "text/plain", b"Not Found".to_vec()),
                };

                let header = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                sock.write_all(header.as_bytes()).await.unwrap();
                sock.write_all(&body).await.unwrap();
            }
        });

        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_root(tmp.path().to_path_buf());
        paths.ensure_dirs().await.unwrap();
        write_atomic(&paths.index_json(), stale_index.as_bytes())
            .await
            .unwrap();

        let store =
            ExtensionStore::with_index_url(paths, format!("{base_url}/index.json")).unwrap();
        let installed = store.install("voratoon").await.unwrap();
        assert_eq!(installed.name, "Voratoon");
        assert_eq!(installed.version_code, 1);

        server.await.unwrap();
    }
}
