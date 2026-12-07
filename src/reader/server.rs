use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::providers::ExtensionProvider;
use crate::reader::ReaderState;
use crate::reader::download::{ChapterDownloadStatus, enqueue_chapter_download};
use crate::reader::pages::{
    ChapterPagesSource, load_chapter_pages, load_cover_image, load_page_image, prefetch_chapter,
    warm_chapter_pipeline,
};

const READER_HTML: &str = include_str!("assets/index.html");
const READER_CSS: &str = include_str!("assets/style.css");
const READER_JS: &str = include_str!("assets/app.js");
const MAX_HTTP_HEADER_BYTES: usize = 16 * 1024;
const HTTP_READ_TIMEOUT_SECS: u64 = 10;

#[derive(Serialize)]
struct SessionResponse<'a> {
    manga_title: &'a str,
    source_name: &'a str,
    author: Option<&'a str>,
    artist: Option<&'a str>,
    status: String,
    genres: &'a [String],
    description: Option<&'a str>,
    has_cover: bool,
    cover_url: Option<String>,
    start_in_reader: bool,
    initial_chapter_idx: usize,
    downloads_enabled: bool,
    chapters: Vec<ChapterSummary<'a>>,
}

#[derive(Serialize)]
struct ChapterSummary<'a> {
    index: usize,
    name: &'a str,
    chapter_number: f32,
    scanlator: Option<&'a str>,
    date_upload: i64,
    download: ChapterDownloadStatus,
}

#[derive(Serialize)]
struct DownloadsSnapshotResponse {
    downloads: std::collections::HashMap<usize, ChapterDownloadStatus>,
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

struct ParsedRequest {
    method: String,
    path: String,
    token: Option<String>,
}

pub(super) async fn handle_connection<P: ExtensionProvider + 'static>(
    mut stream: TcpStream,
    state: Arc<ReaderState<P>>,
) -> std::io::Result<()> {
    let Some(req) = read_http_request(&mut stream).await? else {
        return Ok(());
    };

    // Static read-only UI assets carry no user data and can be served directly.
    if req.method == "GET" {
        match req.path.as_str() {
            "/assets/style.css" => {
                return write_response(
                    &mut stream,
                    "200 OK",
                    "text/css; charset=utf-8",
                    READER_CSS.as_bytes(),
                    Some("no-store"),
                )
                .await;
            }
            "/assets/app.js" => {
                return write_response(
                    &mut stream,
                    "200 OK",
                    "application/javascript; charset=utf-8",
                    READER_JS.as_bytes(),
                    Some("no-store"),
                )
                .await;
            }
            _ => {}
        }
    }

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
            let downloads_map = state.downloads.read().await.clone();
            let payload = SessionResponse {
                manga_title: &state.manga.title,
                source_name: &state.source_name,
                author: state.manga.author.as_deref(),
                artist: state.manga.artist.as_deref(),
                status: state.manga.status.to_string(),
                genres: &state.manga.genres,
                description: state.manga.description.as_deref(),
                has_cover: state
                    .manga
                    .thumbnail_url
                    .as_deref()
                    .is_some_and(|u| !u.trim().is_empty()),
                cover_url: state
                    .manga
                    .thumbnail_url
                    .as_deref()
                    .map(str::trim)
                    .filter(|u| !u.is_empty())
                    .map(|u| {
                        if u.starts_with("http://") || u.starts_with("https://") {
                            u.to_string()
                        } else if u.starts_with("//") {
                            format!("https:{u}")
                        } else if !state.source_base_url.trim().is_empty() {
                            format!(
                                "{}/{}",
                                state.source_base_url.trim_end_matches('/'),
                                u.trim_start_matches('/')
                            )
                        } else {
                            u.to_string()
                        }
                    }),
                start_in_reader: state.start_in_reader,
                initial_chapter_idx: state.initial_chapter_idx,
                downloads_enabled: state.local_manga_dir.is_some(),
                chapters: state
                    .chapters
                    .iter()
                    .enumerate()
                    .map(|(index, ch)| ChapterSummary {
                        index,
                        name: &ch.name,
                        chapter_number: ch.number,
                        scanlator: ch.scanlator.as_deref(),
                        date_upload: ch.date_upload,
                        download: downloads_map
                            .get(&index)
                            .cloned()
                            .unwrap_or_else(ChapterDownloadStatus::idle),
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
        ("GET", "/api/downloads") => {
            let downloads = state.downloads.read().await.clone();
            let payload = DownloadsSnapshotResponse { downloads };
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
        ("GET", "/api/cover") => match load_cover_image(&state).await {
            Ok(cached) => {
                write_response(
                    &mut stream,
                    "200 OK",
                    cached.content_type,
                    &cached.bytes,
                    Some("private, max-age=3600"),
                )
                .await
            }
            Err(e) => {
                write_json_error(
                    &mut stream,
                    "404 Not Found",
                    &format!("cover unavailable: {e}"),
                )
                .await
            }
        },
        ("GET", path) if path.starts_with("/api/chapter/") => {
            handle_chapter_get(&mut stream, &state, path).await
        }
        ("POST", path) if path.starts_with("/api/chapter/") && path.ends_with("/prefetch") => {
            if let Some(ch_idx) = parse_chapter_action_idx(path, "/prefetch")
                && ch_idx < state.chapters.len()
            {
                let bg_state = Arc::clone(&state);
                tokio::spawn(async move {
                    prefetch_chapter(bg_state, ch_idx, 12).await;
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
        ("POST", path) if path.starts_with("/api/chapter/") && path.ends_with("/download") => {
            let Some(ch_idx) = parse_chapter_action_idx(path, "/download") else {
                return write_json_error(&mut stream, "400 Bad Request", "invalid chapter index")
                    .await;
            };
            match enqueue_chapter_download(Arc::clone(&state), ch_idx).await {
                Ok(status) => {
                    let body = serde_json::to_vec(&status).unwrap_or_else(|_| b"{}".to_vec());
                    write_response(
                        &mut stream,
                        "202 Accepted",
                        "application/json; charset=utf-8",
                        &body,
                        Some("no-store"),
                    )
                    .await
                }
                Err(msg) => write_json_error(&mut stream, "400 Bad Request", msg).await,
            }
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
                let bg_state = Arc::clone(state);
                tokio::spawn(async move {
                    warm_chapter_pipeline(bg_state, ch_idx).await;
                });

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

fn parse_chapter_action_idx(path: &str, suffix: &str) -> Option<usize> {
    let trimmed = path.strip_prefix("/api/chapter/")?.strip_suffix(suffix)?;
    trimmed.parse::<usize>().ok()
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
