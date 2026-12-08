use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use crate::cdp::CdpController;
use crate::error::{DmangaError, Result};
use crate::providers::haruneko::proxy::{EngineBundleSource, HaruNekoProxyHandle};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HaruNekoPing {
    pub ok: bool,
    pub website_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HaruNekoWebsite {
    pub id: String,
    pub title: String,
    pub url: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HaruNekoManga {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HaruNekoChapter {
    pub id: String,
    pub title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HaruNekoPage {
    pub index: usize,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HaruNekoImage {
    pub mime_type: String,
    pub data_base64: String,
}

/// Manages a hidden Chromium CDP tab running `haruneko-engine.js` backed by the authenticated
/// localhost CORS proxy (`HaruNekoProxyHandle`).
pub struct HaruNekoRuntime {
    cdp: Arc<CdpController>,
    proxy: Mutex<HaruNekoProxyHandle>,
    session_id: Mutex<Option<String>>,
}

impl HaruNekoRuntime {
    /// Starts the localhost proxy and opens the hidden Chromium tab loading `haruneko-engine.js`.
    pub async fn start(cdp: Arc<CdpController>, bundle: EngineBundleSource) -> Result<Self> {
        let cookies = Arc::clone(cdp.cookie_store());
        let proxy = HaruNekoProxyHandle::start(bundle, cookies, Some(Arc::clone(&cdp))).await?;
        let engine_url = proxy.engine_url();

        let empty_headers = HashMap::new();
        let empty_ifaces = HashMap::new();
        let opened = cdp
            .webview_open(&engine_url, &empty_headers, None, &empty_ifaces)
            .await?;

        let runtime = Self {
            cdp,
            proxy: Mutex::new(proxy),
            session_id: Mutex::new(Some(opened.session_id)),
        };
        runtime.wait_until_ready().await?;
        Ok(runtime)
    }

    async fn wait_until_ready(&self) -> Result<()> {
        for _ in 0..40 {
            let ready: bool = self
                .eval_json("Boolean(window.__dmangaHaruNeko)")
                .await
                .unwrap_or(false);
            if ready {
                return Ok(());
            }
            if let Ok(Some(boot_err)) = self
                .eval_json::<Option<String>>("window.__DMANGA_BOOT_ERROR__")
                .await
            {
                return Err(DmangaError::Rpc {
                    code: -32021,
                    kind: "HARUNEKO_BOOT_ERROR".to_string(),
                    message: boot_err,
                });
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Err(DmangaError::Rpc {
            code: -32021,
            kind: "HARUNEKO_INIT_TIMEOUT".to_string(),
            message: "Timed out waiting for window.__dmangaHaruNeko to initialize".to_string(),
        })
    }

    async fn eval_json<T: DeserializeOwned>(&self, expr: &str) -> Result<T> {
        self.eval_json_with_timeout(expr, 45).await
    }

    async fn eval_json_with_timeout<T: DeserializeOwned>(
        &self,
        expr: &str,
        timeout_secs: u64,
    ) -> Result<T> {
        let session_id = self
            .session_id
            .lock()
            .await
            .clone()
            .ok_or_else(|| DmangaError::Rpc {
                code: -32022,
                kind: "HARUNEKO_CLOSED".to_string(),
                message: "HaruNeko runtime session is closed".to_string(),
            })?;

        let empty_ifaces = HashMap::new();
        let res = self
            .cdp
            .webview_eval_with_timeout(&session_id, expr, 0, &empty_ifaces, timeout_secs)
            .await?;
        if let Some(err) = res.script_error {
            return Err(DmangaError::Rpc {
                code: -32023,
                kind: "HARUNEKO_JS_ERROR".to_string(),
                message: err,
            });
        }
        let raw = res.script_result.ok_or_else(|| DmangaError::Rpc {
            code: -32024,
            kind: "HARUNEKO_EMPTY_RESULT".to_string(),
            message: "HaruNeko bridge returned empty result".to_string(),
        })?;
        Ok(serde_json::from_str(&raw)?)
    }

    pub async fn ping(&self) -> Result<HaruNekoPing> {
        self.eval_json("window.__dmangaHaruNeko.ping()").await
    }

    pub async fn list_websites(&self) -> Result<Vec<HaruNekoWebsite>> {
        self.eval_json("window.__dmangaHaruNeko.listWebsites()")
            .await
    }

    pub async fn get_manga_from_url(
        &self,
        website_id: &str,
        url: &str,
    ) -> Result<Option<HaruNekoManga>> {
        let w = serde_json::to_string(website_id)?;
        let u = serde_json::to_string(url)?;
        self.eval_json(&format!(
            "window.__dmangaHaruNeko.getMangaFromUrl({w}, {u})"
        ))
        .await
    }

    pub async fn fetch_mangas(&self, website_id: &str) -> Result<Vec<HaruNekoManga>> {
        let w = serde_json::to_string(website_id)?;
        // Paginated connectors (e.g. Voratoon) walk every browse page to build the full
        // site catalog, so allow a longer evaluation window than single-page calls.
        self.eval_json_with_timeout(
            &format!("window.__dmangaHaruNeko.fetchMangas({w})"),
            180,
        )
        .await
    }

    pub async fn fetch_chapters(
        &self,
        website_id: &str,
        manga_id: &str,
        manga_title: &str,
    ) -> Result<Vec<HaruNekoChapter>> {
        let w = serde_json::to_string(website_id)?;
        let mid = serde_json::to_string(manga_id)?;
        let mt = serde_json::to_string(manga_title)?;
        self.eval_json(&format!(
            "window.__dmangaHaruNeko.fetchChapters({w}, {mid}, {mt})"
        ))
        .await
    }

    pub async fn fetch_pages(
        &self,
        website_id: &str,
        manga_id: &str,
        manga_title: &str,
        chapter_id: &str,
        chapter_title: &str,
    ) -> Result<Vec<HaruNekoPage>> {
        let w = serde_json::to_string(website_id)?;
        let mid = serde_json::to_string(manga_id)?;
        let mt = serde_json::to_string(manga_title)?;
        let cid = serde_json::to_string(chapter_id)?;
        let ct = serde_json::to_string(chapter_title)?;
        self.eval_json(&format!(
            "window.__dmangaHaruNeko.fetchPages({w}, {mid}, {mt}, {cid}, {ct})"
        ))
        .await
    }

    pub async fn fetch_image(
        &self,
        website_id: &str,
        manga_id: &str,
        manga_title: &str,
        chapter_id: &str,
        chapter_title: &str,
        page_index: usize,
    ) -> Result<HaruNekoImage> {
        let w = serde_json::to_string(website_id)?;
        let mid = serde_json::to_string(manga_id)?;
        let mt = serde_json::to_string(manga_title)?;
        let cid = serde_json::to_string(chapter_id)?;
        let ct = serde_json::to_string(chapter_title)?;
        self.eval_json(&format!(
            "window.__dmangaHaruNeko.fetchImage({w}, {mid}, {mt}, {cid}, {ct}, {page_index})"
        ))
        .await
    }

    pub async fn shutdown(&self) {
        if let Some(sid) = self.session_id.lock().await.take() {
            self.cdp.webview_close(&sid).await;
        }
        self.proxy.lock().await.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cdp::browser::discover_chromium_browser;
    use crate::cdp::cookies::CookieStore;
    use crate::providers::ExtensionProvider;
    use crate::providers::haruneko::provider::HaruNekoProvider;

    #[tokio::test]
    async fn cdp_runtime_executes_mock_engine_and_provider_end_to_end() {
        if discover_chromium_browser().is_none() {
            return;
        }

        let mock_engine = br#"
            window.__dmangaHaruNeko = {
                ping() { return { ok: true, websiteCount: 1 }; },
                listWebsites() {
                    return [{ id: "demo", title: "DemoSite", url: "https://demo.example", tags: [] }];
                },
                async getMangaFromUrl(w, url) {
                    return { id: "/m/1", title: "Mock HaruNeko Manga", url };
                },
                async fetchMangas(w) {
                    return [
                        { id: "/m/1", title: "Mock HaruNeko Manga", url: "/m/1" },
                        { id: "/m/2", title: "Another Title", url: "/m/2" }
                    ];
                },
                async fetchChapters(w, mid, mtitle) {
                    return [{ id: "/c/1", title: "Chapter 1" }];
                },
                async fetchPages(w, mid, mtitle, cid, ctitle) {
                    return [{ index: 0, url: "https://demo.example/img/1.png" }];
                },
                async fetchImage(w, mid, mtitle, cid, ctitle, idx) {
                    return { mimeType: "image/png", dataBase64: "iVBORw0KGgo=" };
                }
            };
        "#;

        let tmp = tempfile::tempdir().unwrap();
        let cookies = Arc::new(CookieStore::load(tmp.path()).await.unwrap());
        let cdp = Arc::new(CdpController::new(tmp.path().join("profile"), cookies));
        let bundle = EngineBundleSource::Bytes(Arc::new(mock_engine.to_vec()));

        let runtime = Arc::new(HaruNekoRuntime::start(cdp, bundle).await.unwrap());
        let ping = runtime.ping().await.unwrap();
        assert!(ping.ok);
        assert_eq!(ping.website_count, 1);

        let provider = HaruNekoProvider::new(Arc::clone(&runtime));
        let sources = provider
            .load_extension("haruneko", tmp.path())
            .await
            .unwrap();
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0].id, "demo");

        let search = provider.search("demo", "haruneko", 1, &[]).await.unwrap();
        assert_eq!(search.mangas.len(), 1);
        assert_eq!(search.mangas[0].title, "Mock HaruNeko Manga");

        let chapters = provider.chapters("demo", "/m/1").await.unwrap();
        assert_eq!(chapters.len(), 1);
        let pages = provider.pages("demo", &chapters[0]).await.unwrap();
        assert_eq!(pages.len(), 1);
        assert_eq!(
            pages[0].image_url.as_deref(),
            Some("https://demo.example/img/1.png")
        );

        runtime.shutdown().await;
    }

    #[tokio::test]
    #[ignore = "requires local engines/haruneko/dist/haruneko-engine.js and live internet"]
    async fn live_haruneko_bundle_fetches_mangaplus_via_cdp() {
        let bundle_path = std::path::PathBuf::from("engines/haruneko/dist/haruneko-engine.js");
        assert!(
            bundle_path.is_file(),
            "Run `cd engines/haruneko && npm run build` first"
        );

        let tmp = tempfile::tempdir().unwrap();
        let cookies = Arc::new(CookieStore::load(tmp.path()).await.unwrap());
        let cdp = Arc::new(CdpController::new(tmp.path().join("profile"), cookies));
        let runtime = HaruNekoRuntime::start(cdp, EngineBundleSource::File(bundle_path))
            .await
            .unwrap();

        let ping = runtime.ping().await.unwrap();
        println!(
            "HaruNeko live ping: ok={}, websites={}",
            ping.ok, ping.website_count
        );
        assert!(ping.ok);
        assert!(ping.website_count > 500);

        let websites = runtime.list_websites().await.unwrap();
        let site = websites
            .iter()
            .find(|w| w.id.eq_ignore_ascii_case("shueishamangaplus"))
            .expect("shueishamangaplus website should be registered");
        println!(
            "Found website: {} ({}) -> {}",
            site.title, site.id, site.url
        );

        let manga = runtime
            .get_manga_from_url(&site.id, "https://mangaplus.shueisha.co.jp/titles/100269")
            .await
            .unwrap()
            .expect("MANGA Plus manga should resolve from URL");
        println!("Resolved manga: {} (id={})", manga.title, manga.id);

        let chapters = runtime
            .fetch_chapters(&site.id, &manga.id, &manga.title)
            .await
            .unwrap();
        println!("Fetched {} chapters", chapters.len());
        assert!(!chapters.is_empty());

        let first = &chapters[0];
        let pages = runtime
            .fetch_pages(&site.id, &manga.id, &manga.title, &first.id, &first.title)
            .await
            .unwrap();
        println!(
            "Fetched {} pages for '{}' (first: {:?})",
            pages.len(),
            first.title,
            pages.first().map(|p| &p.url)
        );
        assert!(!pages.is_empty());

        let img = runtime
            .fetch_image(
                &site.id,
                &manga.id,
                &manga.title,
                &first.id,
                &first.title,
                0,
            )
            .await
            .unwrap();
        let decoded = crate::providers::haruneko::proxy::base64_decode(&img.data_base64).unwrap();
        println!(
            "Fetched decrypted page 0: mime={}, bytes={}",
            img.mime_type,
            decoded.len()
        );
        assert!(decoded.len() > 10_000);

        runtime.shutdown().await;
    }
}
