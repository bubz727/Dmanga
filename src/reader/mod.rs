pub mod launch;

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, RwLock, watch};

use crate::downloader::Downloader;
use crate::error::{DmangaError, Result};
use crate::model::{Chapter, Manga, Page};
use crate::provider::ExtensionProvider;
use crate::utils::filter::effective_chapter_number;
use crate::utils::image::detect_image_extension;
use crate::utils::naming::format_chapter_folder;

const READER_HTML: &str = include_str!("assets/reader.html");
const MAX_HTTP_HEADER_BYTES: usize = 16 * 1024;
const HTTP_READ_TIMEOUT_SECS: u64 = 10;
const MAX_CACHED_IMAGES: usize = 120;
const PREFETCH_IMAGE_COUNT: usize = 4;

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
    pub manga: Manga,
    /// Chapters in the order returned by the extension (typically newest-first).
    pub chapters: Vec<Chapter>,
    /// Index into `chapters` for the initially opened chapter.
    pub initial_chapter_idx: usize,
    /// Optional manga download folder to serve already-downloaded chapters directly from disk.
    pub local_manga_dir: Option<PathBuf>,
}

#[derive(Debug, Clone)]
enum ChapterPagesSource {
    Remote(Vec<Page>),
    LocalFiles(Vec<PathBuf>),
}

impl ChapterPagesSource {
    fn len(&self) -> usize {
        match self {
            Self::Remote(pages) => pages.len(),
            Self::LocalFiles(files) => files.len(),
        }
    }
}

#[derive(Debug, Clone)]
struct CachedImage {
    bytes: Arc<Vec<u8>>,
    content_type: &'static str,
}

struct ImageCache {
    entries: HashMap<(usize, usize), CachedImage>,
    order: VecDeque<(usize, usize)>,
}

impl ImageCache {
    fn new() -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    fn get(&self, key: &(usize, usize)) -> Option<CachedImage> {
        self.entries.get(key).cloned()
    }

    fn insert(&mut self, key: (usize, usize), value: CachedImage) {
        if let std::collections::hash_map::Entry::Occupied(mut e) = self.entries.entry(key) {
            e.insert(value);
            return;
        }
        while self.entries.len() >= MAX_CACHED_IMAGES {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
            } else {
                break;
            }
        }
        self.order.push_back(key);
        self.entries.insert(key, value);
    }
}

struct ReaderState<P: ExtensionProvider> {
    token: String,
    source_id: String,
    source_name: String,
    manga: Manga,
    /// Chapters normalized to reading order (oldest -> newest) so `idx + 1` is always Next Chapter.
    chapters: Vec<Chapter>,
    initial_chapter_idx: usize,
    local_manga_dir: Option<PathBuf>,
    provider: Arc<P>,
    downloader: Arc<Downloader>,
    pages_cache: RwLock<HashMap<usize, ChapterPagesSource>>,
    image_cache: Mutex<ImageCache>,
}

#[derive(Serialize)]
struct SessionResponse<'a> {
    manga_title: &'a str,
    source_name: &'a str,
    initial_chapter_idx: usize,
    chapters: Vec<ChapterSummary<'a>>,
}

#[derive(Serialize)]
struct ChapterSummary<'a> {
    index: usize,
    name: &'a str,
    chapter_number: f32,
    scanlator: Option<&'a str>,
}

#[derive(Serialize)]
struct PagesResponse {
    chapter_index: usize,
    chapter_name: String,
    total_pages: usize,
    from_local_disk: bool,
    pages: Vec<PageDescriptor>,
}

#[derive(Serialize)]
struct PageDescriptor {
    index: usize,
    url: String,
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

    let state = Arc::new(ReaderState {
        token,
        source_id: config.source_id,
        source_name: config.source_name,
        manga: config.manga,
        chapters,
        initial_chapter_idx,
        local_manga_dir: config.local_manga_dir,
        provider,
        downloader,
        pages_cache: RwLock::new(HashMap::new()),
        image_cache: Mutex::new(ImageCache::new()),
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

struct ParsedRequest {
    method: String,
    path: String,
    token: Option<String>,
}

async fn handle_connection<P: ExtensionProvider + 'static>(
    mut stream: TcpStream,
    state: Arc<ReaderState<P>>,
) -> std::io::Result<()> {
    let Some(req) = read_http_request(&mut stream).await? else {
        return Ok(());
    };

    if req.token.as_deref() != Some(state.token.as_str()) {
        return write_response(
            &mut stream,
            "403 Forbidden",
            "text/plain; charset=utf-8",
            b"Forbidden: invalid reader token",
            None,
        )
        .await;
    }

    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/") => {
            write_response(
                &mut stream,
                "200 OK",
                "text/html; charset=utf-8",
                READER_HTML.as_bytes(),
                Some("no-store"),
            )
            .await
        }
        ("GET", "/api/session") => {
            let payload = SessionResponse {
                manga_title: &state.manga.title,
                source_name: &state.source_name,
                initial_chapter_idx: state.initial_chapter_idx,
                chapters: state
                    .chapters
                    .iter()
                    .enumerate()
                    .map(|(index, ch)| ChapterSummary {
                        index,
                        name: &ch.name,
                        chapter_number: ch.number,
                        scanlator: ch.scanlator.as_deref(),
                    })
                    .collect(),
            };
            let body = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{}".to_vec());
            write_response(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                &body,
                Some("no-store"),
            )
            .await
        }
        ("GET", path) if path.starts_with("/api/chapter/") => {
            handle_chapter_get(&mut stream, &state, path).await
        }
        ("POST", path) if path.starts_with("/api/chapter/") && path.ends_with("/prefetch") => {
            if let Some(ch_idx) = parse_chapter_prefetch_idx(path)
                && ch_idx < state.chapters.len()
            {
                let bg_state = Arc::clone(&state);
                tokio::spawn(async move {
                    prefetch_chapter(bg_state, ch_idx).await;
                });
            }
            write_response(
                &mut stream,
                "202 Accepted",
                "application/json; charset=utf-8",
                b"{\"ok\":true}",
                Some("no-store"),
            )
            .await
        }
        _ => {
            write_response(
                &mut stream,
                "404 Not Found",
                "text/plain; charset=utf-8",
                b"Not Found",
                None,
            )
            .await
        }
    }
}

async fn handle_chapter_get<P: ExtensionProvider + 'static>(
    stream: &mut TcpStream,
    state: &Arc<ReaderState<P>>,
    path: &str,
) -> std::io::Result<()> {
    let trimmed = path.trim_start_matches("/api/chapter/");
    let segments: Vec<&str> = trimmed.split('/').collect();

    // GET /api/chapter/{idx}/pages
    if segments.len() == 2 && segments[1] == "pages" {
        let Ok(ch_idx) = segments[0].parse::<usize>() else {
            return write_json_error(stream, "400 Bad Request", "invalid chapter index").await;
        };
        let Some(chapter) = state.chapters.get(ch_idx) else {
            return write_json_error(stream, "404 Not Found", "chapter out of range").await;
        };

        match load_chapter_pages(state, ch_idx).await {
            Ok(source) => {
                let total_pages = source.len();
                let from_local_disk = matches!(source, ChapterPagesSource::LocalFiles(_));
                let pages = (0..total_pages)
                    .map(|idx| PageDescriptor {
                        index: idx,
                        url: format!(
                            "/api/chapter/{ch_idx}/page/{idx}?token={}",
                            state.token
                        ),
                    })
                    .collect();
                let resp = PagesResponse {
                    chapter_index: ch_idx,
                    chapter_name: chapter.name.clone(),
                    total_pages,
                    from_local_disk,
                    pages,
                };
                let body = serde_json::to_vec(&resp).unwrap_or_else(|_| b"{}".to_vec());
                return write_response(
                    stream,
                    "200 OK",
                    "application/json; charset=utf-8",
                    &body,
                    Some("no-store"),
                )
                .await;
            }
            Err(e) => {
                return write_json_error(
                    stream,
                    "502 Bad Gateway",
                    &format!("failed to load chapter pages: {e}"),
                )
                .await;
            }
        }
    }

    // GET /api/chapter/{idx}/page/{page_idx}
    if segments.len() == 3 && segments[1] == "page" {
        let (Ok(ch_idx), Ok(page_idx)) = (segments[0].parse::<usize>(), segments[2].parse::<usize>())
        else {
            return write_json_error(stream, "400 Bad Request", "invalid chapter or page index")
                .await;
        };

        match load_page_image(state, ch_idx, page_idx).await {
            Ok(cached) => {
                return write_response(
                    stream,
                    "200 OK",
                    cached.content_type,
                    &cached.bytes,
                    Some("private, max-age=3600"),
                )
                .await;
            }
            Err(e) => {
                return write_json_error(
                    stream,
                    "502 Bad Gateway",
                    &format!("failed to fetch page {page_idx}: {e}"),
                )
                .await;
            }
        }
    }

    write_response(
        stream,
        "404 Not Found",
        "text/plain; charset=utf-8",
        b"Not Found",
        None,
    )
    .await
}

fn parse_chapter_prefetch_idx(path: &str) -> Option<usize> {
    let trimmed = path
        .strip_prefix("/api/chapter/")?
        .strip_suffix("/prefetch")?;
    trimmed.parse::<usize>().ok()
}

async fn load_chapter_pages<P: ExtensionProvider>(
    state: &ReaderState<P>,
    ch_idx: usize,
) -> Result<ChapterPagesSource> {
    if let Some(existing) = state.pages_cache.read().await.get(&ch_idx).cloned() {
        return Ok(existing);
    }

    let chapter = state
        .chapters
        .get(ch_idx)
        .ok_or_else(|| DmangaError::Reader("chapter index out of range".to_string()))?;

    // Prefer already-downloaded local chapter folder when present on disk.
    if let Some(local_root) = state.local_manga_dir.as_ref() {
        let chapter_dir = local_root.join(format_chapter_folder(chapter));
        if let Some(files) = scan_local_chapter_images(&chapter_dir).await {
            let src = ChapterPagesSource::LocalFiles(files);
            state.pages_cache.write().await.insert(ch_idx, src.clone());
            return Ok(src);
        }
    }

    let pages = state.provider.pages(&state.source_id, chapter).await?;
    let src = ChapterPagesSource::Remote(pages);
    state.pages_cache.write().await.insert(ch_idx, src.clone());
    Ok(src)
}

async fn load_page_image<P: ExtensionProvider>(
    state: &ReaderState<P>,
    ch_idx: usize,
    page_idx: usize,
) -> Result<CachedImage> {
    if let Some(hit) = state.image_cache.lock().await.get(&(ch_idx, page_idx)) {
        return Ok(hit);
    }

    let source = load_chapter_pages(state, ch_idx).await?;
    let cached = match source {
        ChapterPagesSource::LocalFiles(files) => {
            let file_path = files.get(page_idx).ok_or_else(|| {
                DmangaError::Reader(format!("page {page_idx} out of range"))
            })?;
            let bytes = tokio::fs::read(file_path).await?;
            let ext = detect_image_extension(&bytes).unwrap_or("jpg");
            CachedImage {
                bytes: Arc::new(bytes),
                content_type: ext_to_mime(ext),
            }
        }
        ChapterPagesSource::Remote(pages) => {
            let page = pages.get(page_idx).ok_or_else(|| {
                DmangaError::Reader(format!("page {page_idx} out of range"))
            })?;
            let (bytes, ext) = state
                .downloader
                .fetch_page_bytes(state.provider.as_ref(), &state.source_id, page)
                .await?;
            CachedImage {
                bytes: Arc::new(bytes),
                content_type: ext_to_mime(ext),
            }
        }
    };

    state
        .image_cache
        .lock()
        .await
        .insert((ch_idx, page_idx), cached.clone());
    Ok(cached)
}

async fn prefetch_chapter<P: ExtensionProvider>(state: Arc<ReaderState<P>>, ch_idx: usize) {
    let Ok(source) = load_chapter_pages(&state, ch_idx).await else {
        return;
    };
    let count = source.len().min(PREFETCH_IMAGE_COUNT);
    for page_idx in 0..count {
        let _ = load_page_image(&state, ch_idx, page_idx).await;
    }
}

async fn scan_local_chapter_images(chapter_dir: &Path) -> Option<Vec<PathBuf>> {
    let mut rd = tokio::fs::read_dir(chapter_dir).await.ok()?;
    let mut files = Vec::new();
    while let Ok(Some(entry)) = rd.next_entry().await {
        let path = entry.path();
        if path.is_file()
            && let Some(ext) = path.extension().and_then(|e| e.to_str())
        {
            let lower = ext.to_ascii_lowercase();
            if matches!(lower.as_str(), "jpg" | "jpeg" | "png" | "webp" | "gif" | "avif") {
                files.push(path);
            }
        }
    }
    if files.is_empty() {
        return None;
    }
    files.sort();
    Some(files)
}

fn ext_to_mime(ext: &str) -> &'static str {
    match ext {
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "avif" => "image/avif",
        _ => "image/jpeg",
    }
}

async fn read_http_request(stream: &mut TcpStream) -> std::io::Result<Option<ParsedRequest>> {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];

    let read_res = tokio::time::timeout(Duration::from_secs(HTTP_READ_TIMEOUT_SECS), async {
        loop {
            let n = stream.read(&mut chunk).await?;
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
            if buf.windows(4).any(|w| w == b"\r\n\r\n") || buf.len() >= MAX_HTTP_HEADER_BYTES {
                break;
            }
        }
        Ok::<(), std::io::Error>(())
    })
    .await;

    if read_res.is_err() || buf.is_empty() {
        return Ok(None);
    }

    let raw = String::from_utf8_lossy(&buf);
    let mut lines = raw.lines();
    let Some(request_line) = lines.next() else {
        return Ok(None);
    };
    let mut parts = request_line.split_whitespace();
    let (Some(method), Some(target)) = (parts.next(), parts.next()) else {
        return Ok(None);
    };

    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), Some(q)),
        None => (target.to_string(), None),
    };

    let mut token = query.and_then(|q| {
        q.split('&').find_map(|pair| {
            let (k, v) = pair.split_once('=')?;
            if k == "token" {
                Some(v.to_string())
            } else {
                None
            }
        })
    });

    if token.is_none() {
        for line in lines {
            if line.is_empty() {
                break;
            }
            if let Some((k, v)) = line.split_once(':')
                && k.eq_ignore_ascii_case("x-dmanga-token")
            {
                token = Some(v.trim().to_string());
                break;
            }
        }
    }

    Ok(Some(ParsedRequest {
        method: method.to_string(),
        path,
        token,
    }))
}

async fn write_json_error(stream: &mut TcpStream, status: &str, msg: &str) -> std::io::Result<()> {
    let body = serde_json::json!({ "error": msg }).to_string();
    write_response(
        stream,
        status,
        "application/json; charset=utf-8",
        body.as_bytes(),
        Some("no-store"),
    )
    .await
}

async fn write_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
    cache_control: Option<&str>,
) -> std::io::Result<()> {
    let mut header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    if let Some(cc) = cache_control {
        header.push_str(&format!("Cache-Control: {cc}\r\n"));
    }
    header.push_str("\r\n");

    stream.write_all(header.as_bytes()).await?;
    stream.write_all(body).await?;
    stream.flush().await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cdp::cookies::CookieStore;
    use crate::model::{FilterItem, MangaStatus, MangasPage, SourceInfo};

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

        // Selecting index 2 ("Ch. 1") should map to reading index 0.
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
                manga: dummy_manga("Test Manhwa"),
                chapters: vec![
                    dummy_chapter("/ch2", "Chapter 2", 2.0),
                    dummy_chapter("/ch1", "Chapter 1", 1.0),
                ],
                initial_chapter_idx: 1,
                local_manga_dir: None,
            },
            provider,
            downloader,
        )
        .await
        .expect("start reader server");

        let client = reqwest::Client::new();
        let (base, query) = handle.url().split_once('?').expect("token query");

        // Missing token must be rejected.
        let unauth = client
            .get(format!("{base}api/session"))
            .send()
            .await
            .expect("unauth request");
        assert_eq!(unauth.status(), reqwest::StatusCode::FORBIDDEN);

        // Authenticated session returns reading order (Chapter 1 at index 0).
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

        // Fetch chapter 0 pages and image 0.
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
}
