mod download;
pub mod launch;
mod pages;
mod server;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};
use tokio::net::TcpListener;
use tokio::sync::{Mutex, RwLock, Semaphore, watch};

use crate::downloader::Downloader;
use crate::error::{DmangaError, Result};
use crate::model::{Chapter, Manga};
use crate::providers::ExtensionProvider;
use crate::reader::download::{ChapterDownloadStatus, detect_initial_downloads};
use crate::reader::pages::{ChapterPagesSource, ImageCache};
use crate::reader::server::handle_connection;
use crate::utils::filter::effective_chapter_number;

static TOKEN_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Handle to a running local chapter reader HTTP server.
///
/// Dropping this handle signals the background accept loop to stop cleanly.
pub struct ReaderHandle {
    url: String,
    shutdown_tx: watch::Sender<bool>,
}

impl ReaderHandle {
    /// Returns the authenticated localhost URL to open in a viewer window.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// Explicitly shuts down the local reader server.
    pub fn shutdown(&self) {
        let _ = self.shutdown_tx.send(true);
    }
}

impl Drop for ReaderHandle {
    fn drop(&mut self) {
        let _ = self.shutdown_tx.send(true);
    }
}

/// Input parameters for starting a chapter reader session.
pub struct ReaderSessionConfig {
    pub source_id: String,
    pub source_name: String,
    /// Base URL of the manga source (used as `Referer` and for resolving relative cover URLs).
    pub source_base_url: String,
    pub manga: Manga,
    /// Chapters in the order returned by the extension (typically newest-first).
    pub chapters: Vec<Chapter>,
    /// Index into `chapters` for the initially opened chapter.
    pub initial_chapter_idx: usize,
    /// When true, opens directly on the chapter reader; when false, opens the series detail page.
    pub start_in_reader: bool,
    /// Optional manga download folder to serve already-downloaded chapters directly from disk.
    pub local_manga_dir: Option<PathBuf>,
}

struct ReaderState<P: ExtensionProvider> {
    token: String,
    source_id: String,
    source_name: String,
    source_base_url: String,
    manga: Manga,
    /// Chapters normalized to reading order (oldest -> newest) so `idx + 1` is always Next Chapter.
    chapters: Vec<Chapter>,
    initial_chapter_idx: usize,
    start_in_reader: bool,
    local_manga_dir: Option<PathBuf>,
    provider: Arc<P>,
    downloader: Arc<Downloader>,
    pages_cache: RwLock<HashMap<usize, ChapterPagesSource>>,
    image_cache: Mutex<ImageCache>,
    cover_cache: RwLock<Option<pages::CachedImage>>,
    downloads: RwLock<HashMap<usize, ChapterDownloadStatus>>,
    download_semaphore: Arc<Semaphore>,
    prefetch_inflight: Mutex<HashSet<usize>>,
}

/// Starts a lightweight localhost HTTP server for the built-in chapter reader.
pub async fn start_reader_server<P>(
    config: ReaderSessionConfig,
    provider: Arc<P>,
    downloader: Arc<Downloader>,
) -> Result<ReaderHandle>
where
    P: ExtensionProvider + 'static,
{
    if config.chapters.is_empty() {
        return Err(DmangaError::Reader(
            "cannot open reader: manga has no chapters".to_string(),
        ));
    }

    let (chapters, initial_chapter_idx) =
        normalize_reading_order(config.chapters, config.initial_chapter_idx);
    let token = generate_session_token();

    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let addr = listener.local_addr()?;
    let url = format!("http://127.0.0.1:{}/?token={token}", addr.port());

    let initial_downloads =
        detect_initial_downloads(config.local_manga_dir.as_deref(), &chapters).await;

    let state = Arc::new(ReaderState {
        token,
        source_id: config.source_id,
        source_name: config.source_name,
        source_base_url: config.source_base_url,
        manga: config.manga,
        chapters,
        initial_chapter_idx,
        start_in_reader: config.start_in_reader,
        local_manga_dir: config.local_manga_dir,
        provider,
        downloader,
        pages_cache: RwLock::new(HashMap::new()),
        image_cache: Mutex::new(ImageCache::new()),
        cover_cache: RwLock::new(None),
        downloads: RwLock::new(initial_downloads),
        download_semaphore: Arc::new(Semaphore::new(2)),
        prefetch_inflight: Mutex::new(HashSet::new()),
    });

    let (shutdown_tx, mut shutdown_rx) = watch::channel(false);

    tokio::spawn(async move {
        loop {
            tokio::select! {
                changed = shutdown_rx.changed() => {
                    if changed.is_err() || *shutdown_rx.borrow() {
                        break;
                    }
                }
                accepted = listener.accept() => {
                    match accepted {
                        Ok((stream, _)) => {
                            let state = Arc::clone(&state);
                            tokio::spawn(async move {
                                let _ = handle_connection(stream, state).await;
                            });
                        }
                        Err(_) => break,
                    }
                }
            }
        }
    });

    Ok(ReaderHandle { url, shutdown_tx })
}

/// Normalizes chapter order to oldest-first (reading order) and remaps the selected index.
///
/// Most Keiyoushi extensions return chapters newest-first (`Ch. 100` at index 0, `Ch. 1` at the end).
/// When the first chapter has a smaller chapter number than the last, the list is already in
/// reading order and is preserved as-is.
fn normalize_reading_order(
    mut chapters: Vec<Chapter>,
    selected_idx: usize,
) -> (Vec<Chapter>, usize) {
    let clamped = selected_idx.min(chapters.len().saturating_sub(1));
    let already_ascending = if chapters.len() >= 2 {
        match (
            effective_chapter_number(&chapters[0]),
            effective_chapter_number(&chapters[chapters.len() - 1]),
        ) {
            (Some(first), Some(last)) => first < last,
            _ => false,
        }
    } else {
        true
    };

    if already_ascending {
        (chapters, clamped)
    } else {
        let len = chapters.len();
        chapters.reverse();
        (chapters, len - 1 - clamped)
    }
}

fn generate_session_token() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = TOKEN_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut hasher = Sha256::new();
    hasher.update(std::process::id().to_le_bytes());
    hasher.update(nanos.to_le_bytes());
    hasher.update(seq.to_le_bytes());
    let digest = hasher.finalize();
    let mut out = String::with_capacity(32);
    for byte in &digest[..16] {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::cdp::cookies::CookieStore;
    use crate::model::{FilterItem, MangaStatus, MangasPage, Page, SourceInfo};

    fn dummy_manga(title: &str) -> Manga {
        Manga {
            url: "/manga/demo".into(),
            title: title.into(),
            thumbnail_url: None,
            author: None,
            artist: None,
            description: None,
            genres: vec![],
            status: MangaStatus::Unknown,
            memo: serde_json::json!({}),
        }
    }

    fn dummy_chapter(url: &str, name: &str, number: f32) -> Chapter {
        Chapter {
            url: url.into(),
            name: name.into(),
            number,
            date_upload: 0,
            scanlator: None,
            memo: serde_json::json!({}),
        }
    }

    struct StubProvider {
        png_bytes: Vec<u8>,
    }

    impl ExtensionProvider for StubProvider {
        async fn load_extension(&self, _: &str, _: &Path) -> Result<Vec<SourceInfo>> {
            Ok(vec![])
        }
        async fn popular(&self, _: &str, _: u32) -> Result<MangasPage> {
            Ok(MangasPage {
                mangas: vec![],
                has_next_page: false,
            })
        }
        async fn latest(&self, _: &str, _: u32) -> Result<MangasPage> {
            Ok(MangasPage {
                mangas: vec![],
                has_next_page: false,
            })
        }
        async fn filters(&self, _: &str) -> Result<Vec<FilterItem>> {
            Ok(vec![])
        }
        async fn search(&self, _: &str, _: &str, _: u32, _: &[FilterItem]) -> Result<MangasPage> {
            Ok(MangasPage {
                mangas: vec![],
                has_next_page: false,
            })
        }
        async fn manga_details(&self, _: &str, _: &str) -> Result<Manga> {
            Ok(dummy_manga("Stub"))
        }
        async fn chapters(&self, _: &str, _: &str) -> Result<Vec<Chapter>> {
            Ok(vec![])
        }
        async fn pages(&self, _: &str, chapter: &Chapter) -> Result<Vec<Page>> {
            Ok(vec![Page {
                index: 0,
                url: format!("relative://{}", chapter.url),
                image_url: None,
                headers: HashMap::new(),
                requires_provider_fetch: true,
            }])
        }
        async fn fetch_image(&self, _: &str, _: &Page, dest_path: &Path) -> Result<u64> {
            tokio::fs::write(dest_path, &self.png_bytes).await?;
            Ok(self.png_bytes.len() as u64)
        }
    }

    #[test]
    fn normalizes_newest_first_chapters_to_reading_order() {
        let chapters = vec![
            dummy_chapter("/c3", "Ch. 3", 3.0),
            dummy_chapter("/c2", "Ch. 2", 2.0),
            dummy_chapter("/c1", "Ch. 1", 1.0),
        ];

        let (ordered, mapped_idx) = normalize_reading_order(chapters, 2);
        assert_eq!(mapped_idx, 0);
        assert_eq!(ordered[0].name, "Ch. 1");
        assert_eq!(ordered[1].name, "Ch. 2");
        assert_eq!(ordered[2].name, "Ch. 3");
    }

    #[tokio::test]
    async fn reader_server_serves_session_pages_and_images_with_token_auth() {
        let mut png = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
        png.resize(32, 0x42);

        let provider = Arc::new(StubProvider {
            png_bytes: png.clone(),
        });
        let tmp = tempfile::tempdir().expect("tempdir");
        let cookies = Arc::new(CookieStore::load(tmp.path()).await.expect("cookie store"));
        let downloader = Arc::new(Downloader::new(cookies).expect("downloader"));

        let handle = start_reader_server(
            ReaderSessionConfig {
                source_id: "src-1".into(),
                source_name: "DemoSource".into(),
                source_base_url: "https://example.com".into(),
                manga: dummy_manga("Test Manhwa"),
                chapters: vec![
                    dummy_chapter("/ch2", "Chapter 2", 2.0),
                    dummy_chapter("/ch1", "Chapter 1", 1.0),
                ],
                initial_chapter_idx: 1,
                start_in_reader: true,
                local_manga_dir: None,
            },
            provider,
            downloader,
        )
        .await
        .expect("start reader server");

        let client = reqwest::Client::new();
        let (base, query) = handle.url().split_once('?').expect("token query");

        let unauth = client
            .get(format!("{base}api/session"))
            .send()
            .await
            .expect("unauth request");
        assert_eq!(unauth.status(), reqwest::StatusCode::FORBIDDEN);

        let session: serde_json::Value = client
            .get(format!("{base}api/session?{query}"))
            .send()
            .await
            .expect("session request")
            .json()
            .await
            .expect("session json");
        assert_eq!(session["manga_title"], "Test Manhwa");
        assert_eq!(session["initial_chapter_idx"], 0);
        assert_eq!(session["chapters"][0]["name"], "Chapter 1");
        assert_eq!(session["chapters"][1]["name"], "Chapter 2");

        let pages: serde_json::Value = client
            .get(format!("{base}api/chapter/0/pages?{query}"))
            .send()
            .await
            .expect("pages request")
            .json()
            .await
            .expect("pages json");
        assert_eq!(pages["total_pages"], 1);
        let img_url = pages["pages"][0]["url"].as_str().expect("page url");
        let img_resp = client
            .get(format!("{}{}", base.trim_end_matches('/'), img_url))
            .send()
            .await
            .expect("image request");
        assert_eq!(img_resp.status(), reqwest::StatusCode::OK);
        assert_eq!(
            img_resp
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok()),
            Some("image/png")
        );
        let body = img_resp.bytes().await.expect("image bytes");
        assert_eq!(body.as_ref(), png.as_slice());

        handle.shutdown();
    }

    #[tokio::test]
    async fn reader_server_downloads_chapter_and_reports_status() {
        let mut png = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
        png.resize(32, 0x42);

        let provider = Arc::new(StubProvider {
            png_bytes: png.clone(),
        });
        let tmp = tempfile::tempdir().expect("tempdir");
        let manga_dir = tmp.path().join("Test Manhwa");
        let cookies = Arc::new(CookieStore::load(tmp.path()).await.expect("cookie store"));
        let downloader = Arc::new(Downloader::new(cookies).expect("downloader"));

        let ch1 = dummy_chapter("/ch1", "Chapter 1", 1.0);
        let expected_folder = crate::utils::naming::format_chapter_folder(&ch1);
        let handle = start_reader_server(
            ReaderSessionConfig {
                source_id: "src-1".into(),
                source_name: "DemoSource".into(),
                source_base_url: "https://example.com".into(),
                manga: dummy_manga("Test Manhwa"),
                chapters: vec![ch1],
                initial_chapter_idx: 0,
                start_in_reader: false,
                local_manga_dir: Some(manga_dir.clone()),
            },
            provider,
            downloader,
        )
        .await
        .expect("start reader server");

        let client = reqwest::Client::new();
        let (base, query) = handle.url().split_once('?').expect("token query");

        let session: serde_json::Value = client
            .get(format!("{base}api/session?{query}"))
            .send()
            .await
            .expect("session")
            .json()
            .await
            .expect("session json");
        assert_eq!(session["downloads_enabled"], true);
        assert_eq!(session["chapters"][0]["download"]["state"], "idle");

        let trigger = client
            .post(format!("{base}api/chapter/0/download?{query}"))
            .send()
            .await
            .expect("trigger download");
        assert_eq!(trigger.status(), reqwest::StatusCode::ACCEPTED);

        let mut final_state = String::new();
        for _ in 0..40 {
            let snap: serde_json::Value = client
                .get(format!("{base}api/downloads?{query}"))
                .send()
                .await
                .expect("downloads poll")
                .json()
                .await
                .expect("downloads json");
            if let Some(st) = snap["downloads"]["0"]["state"].as_str() {
                final_state = st.to_string();
                if st == "downloaded" || st == "failed" {
                    break;
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        assert_eq!(final_state, "downloaded");
        assert!(manga_dir.join(expected_folder).join("001.png").is_file());

        handle.shutdown();
    }
}
