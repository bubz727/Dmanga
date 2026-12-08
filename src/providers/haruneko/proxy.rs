use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;

use crate::cdp::CdpController;
use crate::cdp::cookies::CookieStore;
use crate::error::{DmangaError, Result};
use crate::utils::host::normalize_host;

const MAX_HEADER_BYTES: usize = 32 * 1024;
const MAX_BODY_BYTES: usize = 32 * 1024 * 1024;
const IO_TIMEOUT_SECS: u64 = 30;
const DEFAULT_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

/// Source of the bundled `haruneko-engine.js` payload served to the hidden Chromium runtime.
#[derive(Clone)]
pub enum EngineBundleSource {
    File(PathBuf),
    Bytes(Arc<Vec<u8>>),
}

struct ProxyState {
    token: String,
    bundle: EngineBundleSource,
    http: reqwest::Client,
    cookies: Arc<CookieStore>,
    cdp: Option<Arc<CdpController>>,
}

/// Running localhost HTTP bridge serving the HaruNeko engine bundle and authenticated
/// CORS-free `/api/fetch` + `/api/window-script` endpoints.
pub struct HaruNekoProxyHandle {
    addr: SocketAddr,
    token: String,
    shutdown_tx: Option<oneshot::Sender<()>>,
}

impl HaruNekoProxyHandle {
    /// Starts the localhost proxy bound to `127.0.0.1:0` with a fresh random auth token.
    pub async fn start(
        bundle: EngineBundleSource,
        cookies: Arc<CookieStore>,
        cdp: Option<Arc<CdpController>>,
    ) -> Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let token = generate_session_token(addr.port());

        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(20))
            .timeout(Duration::from_secs(45))
            .redirect(reqwest::redirect::Policy::limited(10))
            .build()?;

        let state = Arc::new(ProxyState {
            token: token.clone(),
            bundle,
            http,
            cookies,
            cdp,
        });

        let (shutdown_tx, mut shutdown_rx) = oneshot::channel::<()>();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = &mut shutdown_rx => break,
                    accepted = listener.accept() => {
                        let Ok((stream, _)) = accepted else {
                            break;
                        };
                        let st = Arc::clone(&state);
                        tokio::spawn(async move {
                            let _ = handle_connection(stream, st).await;
                        });
                    }
                }
            }
        });

        Ok(Self {
            addr,
            token,
            shutdown_tx: Some(shutdown_tx),
        })
    }

    pub fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub fn engine_url(&self) -> String {
        format!("http://{}/engine.html", self.addr)
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn shutdown(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
    }
}

impl Drop for HaruNekoProxyHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProxyFetchRequest {
    url: String,
    #[serde(default = "default_get")]
    method: String,
    #[serde(default)]
    headers: HashMap<String, String>,
    #[serde(default)]
    body_base64: Option<String>,
}

fn default_get() -> String {
    "GET".to_string()
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProxyFetchResponse {
    status: u16,
    status_text: String,
    url: String,
    headers: HashMap<String, String>,
    body_base64: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WindowScriptRequest {
    url: String,
    #[serde(default)]
    headers: HashMap<String, String>,
    script: String,
    #[serde(default)]
    delay_ms: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct WindowScriptResponse {
    result: Option<String>,
    error: Option<String>,
}

struct ParsedHttpRequest {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

async fn handle_connection(mut stream: TcpStream, state: Arc<ProxyState>) -> std::io::Result<()> {
    let Some(req) = read_http_request(&mut stream).await? else {
        return Ok(());
    };

    if req.method == "OPTIONS" {
        return write_response(&mut stream, "204 No Content", "text/plain", b"").await;
    }

    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/engine.html") => {
            let html = format!(
                "<!doctype html><html><head><meta charset=\"utf-8\"></head><body>\
                 <script>\
                 window.__DMANGA_TOKEN__ = {};\
                 window.__DMANGA_BOOT_ERROR__ = null;\
                 window.addEventListener('error', (e) => {{ window.__DMANGA_BOOT_ERROR__ = (e.error && e.error.stack) || e.message || String(e); }});\
                 window.addEventListener('unhandledrejection', (e) => {{ window.__DMANGA_BOOT_ERROR__ = (e.reason && e.reason.stack) || String(e.reason); }});\
                 </script>\
                 <script type=\"module\" src=\"/haruneko-engine.js\"></script>\
                 </body></html>",
                serde_json::to_string(&state.token).unwrap_or_else(|_| "\"\"".to_string())
            );
            write_response(
                &mut stream,
                "200 OK",
                "text/html; charset=utf-8",
                html.as_bytes(),
            )
            .await
        }
        ("GET", "/haruneko-engine.js") => match &state.bundle {
            EngineBundleSource::Bytes(bytes) => {
                write_response(
                    &mut stream,
                    "200 OK",
                    "application/javascript; charset=utf-8",
                    bytes,
                )
                .await
            }
            EngineBundleSource::File(path) => match tokio::fs::read(path).await {
                Ok(bytes) => {
                    write_response(
                        &mut stream,
                        "200 OK",
                        "application/javascript; charset=utf-8",
                        &bytes,
                    )
                    .await
                }
                Err(e) => {
                    write_response(
                        &mut stream,
                        "404 Not Found",
                        "text/plain; charset=utf-8",
                        format!("engine bundle not found: {e}").as_bytes(),
                    )
                    .await
                }
            },
        },
        ("POST", "/api/fetch") => {
            if !is_authorized(&req, &state.token) {
                return write_response(
                    &mut stream,
                    "401 Unauthorized",
                    "text/plain",
                    b"unauthorized",
                )
                .await;
            }
            match handle_proxy_fetch(&state, &req.body).await {
                Ok(resp) => {
                    let json = serde_json::to_vec(&resp).unwrap_or_default();
                    write_response(&mut stream, "200 OK", "application/json", &json).await
                }
                Err(e) => {
                    let payload = serde_json::json!({ "error": e.to_string() }).to_string();
                    write_response(
                        &mut stream,
                        "502 Bad Gateway",
                        "application/json",
                        payload.as_bytes(),
                    )
                    .await
                }
            }
        }
        ("POST", "/api/window-script") => {
            if !is_authorized(&req, &state.token) {
                return write_response(
                    &mut stream,
                    "401 Unauthorized",
                    "text/plain",
                    b"unauthorized",
                )
                .await;
            }
            match handle_window_script(&state, &req.body).await {
                Ok(resp) => {
                    let json = serde_json::to_vec(&resp).unwrap_or_default();
                    write_response(&mut stream, "200 OK", "application/json", &json).await
                }
                Err(e) => {
                    let payload = serde_json::json!({ "error": e.to_string() }).to_string();
                    write_response(
                        &mut stream,
                        "502 Bad Gateway",
                        "application/json",
                        payload.as_bytes(),
                    )
                    .await
                }
            }
        }
        _ => write_response(&mut stream, "404 Not Found", "text/plain", b"not found").await,
    }
}

fn is_authorized(req: &ParsedHttpRequest, expected_token: &str) -> bool {
    req.headers
        .get("x-dmanga-token")
        .is_some_and(|t| t == expected_token)
}

async fn handle_proxy_fetch(state: &ProxyState, body: &[u8]) -> Result<ProxyFetchResponse> {
    let payload: ProxyFetchRequest = serde_json::from_slice(body)?;
    let method = reqwest::Method::from_bytes(payload.method.trim().as_bytes())
        .unwrap_or(reqwest::Method::GET);

    let mut header_map = HeaderMap::new();
    let mut has_user_agent = false;
    let mut has_cookie = false;

    for (k, v) in &payload.headers {
        let lower = k.to_ascii_lowercase();
        // Strip HaruNeko's concealed header prefix (`X-FetchAPI-` / `x-sec-fetch-` etc.) if passed.
        let clean_name = lower.strip_prefix("x-fetchapi-").unwrap_or(&lower);
        if clean_name == "host" || clean_name == "content-length" {
            continue;
        }
        if clean_name == "user-agent" {
            has_user_agent = true;
        }
        if clean_name == "cookie" {
            has_cookie = true;
        }
        if let (Ok(name), Ok(val)) = (
            HeaderName::from_bytes(clean_name.as_bytes()),
            HeaderValue::from_str(v),
        ) {
            header_map.insert(name, val);
        }
    }

    if let Ok(host) = normalize_host(&payload.url) {
        if !has_cookie
            && let Some(cookie_hdr) = state.cookies.cookie_header(&host).await
            && let Ok(val) = HeaderValue::from_str(&cookie_hdr)
        {
            header_map.insert(reqwest::header::COOKIE, val);
        }
        if !has_user_agent {
            let ua = state
                .cookies
                .get_session(&host)
                .await
                .and_then(|s| s.user_agent)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| DEFAULT_USER_AGENT.to_string());
            if let Ok(val) = HeaderValue::from_str(&ua) {
                header_map.insert(reqwest::header::USER_AGENT, val);
            }
        }
    } else if !has_user_agent && let Ok(val) = HeaderValue::from_str(DEFAULT_USER_AGENT) {
        header_map.insert(reqwest::header::USER_AGENT, val);
    }

    let mut req_builder = state.http.request(method, &payload.url).headers(header_map);
    if let Some(b64) = payload.body_base64.as_deref()
        && !b64.is_empty()
    {
        let decoded = base64_decode(b64).map_err(|e| DmangaError::Rpc {
            code: -32602,
            kind: "INVALID_BASE64".to_string(),
            message: e,
        })?;
        req_builder = req_builder.body(decoded);
    }

    let resp = req_builder.send().await?;
    let status = resp.status();
    let final_url = resp.url().to_string();
    let mut resp_headers = HashMap::new();
    for (k, v) in resp.headers() {
        if let Ok(val_str) = v.to_str() {
            resp_headers.insert(k.as_str().to_string(), val_str.to_string());
        }
    }
    let bytes = resp.bytes().await?;

    Ok(ProxyFetchResponse {
        status: status.as_u16(),
        status_text: status.canonical_reason().unwrap_or("").to_string(),
        url: final_url,
        headers: resp_headers,
        body_base64: base64_encode(&bytes),
    })
}

async fn handle_window_script(state: &ProxyState, body: &[u8]) -> Result<WindowScriptResponse> {
    let payload: WindowScriptRequest = serde_json::from_slice(body)?;
    let Some(cdp) = state.cdp.as_ref() else {
        return Err(DmangaError::Rpc {
            code: -32020,
            kind: "CDP_UNAVAILABLE".to_string(),
            message: "CDP controller is not attached to HaruNeko proxy".to_string(),
        });
    };

    let empty_ifaces = HashMap::new();
    let opened = cdp
        .webview_open(&payload.url, &payload.headers, None, &empty_ifaces)
        .await?;
    let session_id = opened.session_id.clone();

    let eval_res = cdp
        .webview_eval(
            &session_id,
            &payload.script,
            payload.delay_ms.min(15_000),
            &empty_ifaces,
        )
        .await;
    cdp.webview_close(&session_id).await;

    let res = eval_res?;
    Ok(WindowScriptResponse {
        result: res.script_result,
        error: res.script_error,
    })
}

async fn read_http_request(stream: &mut TcpStream) -> std::io::Result<Option<ParsedHttpRequest>> {
    let mut buf = Vec::with_capacity(4096);
    let mut tmp = [0u8; 4096];

    let header_end = loop {
        let n = tokio::time::timeout(Duration::from_secs(IO_TIMEOUT_SECS), stream.read(&mut tmp))
            .await
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "read timeout"))??;
        if n == 0 {
            if buf.is_empty() {
                return Ok(None);
            }
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "incomplete HTTP headers",
            ));
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = find_header_end(&buf) {
            break pos;
        }
        if buf.len() > MAX_HEADER_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "HTTP headers too large",
            ));
        }
    };

    let header_text = String::from_utf8_lossy(&buf[..header_end]);
    let mut lines = header_text.lines();
    let request_line = lines.next().unwrap_or_default();
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_string();
    let raw_target = parts.next().unwrap_or("/");
    let path = raw_target
        .split('?')
        .next()
        .unwrap_or(raw_target)
        .to_string();

    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    let content_len: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    if content_len > MAX_BODY_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "HTTP body too large",
        ));
    }

    let body_start = header_end + 4;
    let mut body = Vec::with_capacity(content_len);
    if buf.len() > body_start {
        body.extend_from_slice(&buf[body_start..]);
    }
    while body.len() < content_len {
        let n = tokio::time::timeout(Duration::from_secs(IO_TIMEOUT_SECS), stream.read(&mut tmp))
            .await
            .map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::TimedOut, "body read timeout")
            })??;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    body.truncate(content_len);

    Ok(Some(ParsedHttpRequest {
        method,
        path,
        headers,
        body,
    }))
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

async fn write_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
) -> std::io::Result<()> {
    let header = format!(
        "HTTP/1.1 {status}\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {}\r\n\
         Access-Control-Allow-Origin: *\r\n\
         Access-Control-Allow-Headers: Content-Type, X-Dmanga-Token\r\n\
         Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n\
         Connection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes()).await?;
    stream.write_all(body).await?;
    stream.flush().await
}

fn generate_session_token(port: u16) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut hasher = Sha256::new();
    hasher.update(nanos.to_le_bytes());
    hasher.update(std::process::id().to_le_bytes());
    hasher.update(port.to_le_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(32);
    for b in &digest[..16] {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

pub(crate) fn base64_decode(input: &str) -> std::result::Result<Vec<u8>, String> {
    let bytes: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if !bytes.len().is_multiple_of(4) {
        return Err("invalid base64 length".to_string());
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for chunk in bytes.as_chunks::<4>().0 {
        let v0 = decode_b64_char(chunk[0])?;
        let v1 = decode_b64_char(chunk[1])?;
        out.push((v0 << 2) | (v1 >> 4));
        if chunk[2] != b'=' {
            let v2 = decode_b64_char(chunk[2])?;
            out.push((v1 << 4) | (v2 >> 2));
            if chunk[3] != b'=' {
                let v3 = decode_b64_char(chunk[3])?;
                out.push((v2 << 6) | v3);
            }
        }
    }
    Ok(out)
}

fn decode_b64_char(b: u8) -> std::result::Result<u8, String> {
    match b {
        b'A'..=b'Z' => Ok(b - b'A'),
        b'a'..=b'z' => Ok(b - b'a' + 26),
        b'0'..=b'9' => Ok(b - b'0' + 52),
        b'+' => Ok(62),
        b'/' => Ok(63),
        _ => Err(format!("invalid base64 byte: {b}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn proxy_serves_engine_and_forwards_authenticated_fetch() {
        // Spawn a tiny mock upstream server verifying custom Referer forwarding.
        let upstream = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let upstream_addr = upstream.local_addr().unwrap();
        let upstream_task = tokio::spawn(async move {
            let (mut sock, _) = upstream.accept().await.unwrap();
            let mut buf = [0u8; 2048];
            let n = sock.read(&mut buf).await.unwrap();
            let req = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
            assert!(req.contains("referer: https://manga.example/"));
            let body = br#"{"ok":true}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
            sock.write_all(body).await.unwrap();
        });

        let tmp = tempfile::tempdir().unwrap();
        let cookies = Arc::new(CookieStore::load(tmp.path()).await.unwrap());
        let bundle = EngineBundleSource::Bytes(Arc::new(b"console.log('haruneko');".to_vec()));
        let proxy = HaruNekoProxyHandle::start(bundle, cookies, None)
            .await
            .unwrap();

        let client = reqwest::Client::new();

        // 1. Engine HTML & JS are served.
        let html = client
            .get(proxy.engine_url())
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert!(html.contains(proxy.token()));
        assert!(html.contains("/haruneko-engine.js"));

        // 2. Unauthenticated /api/fetch is rejected.
        let unauth = client
            .post(format!("{}/api/fetch", proxy.base_url()))
            .json(&serde_json::json!({ "url": format!("http://{upstream_addr}/test") }))
            .send()
            .await
            .unwrap();
        assert_eq!(unauth.status(), reqwest::StatusCode::UNAUTHORIZED);

        // 3. Authenticated /api/fetch forwards custom Referer and returns base64 body.
        let authed = client
            .post(format!("{}/api/fetch", proxy.base_url()))
            .header("X-Dmanga-Token", proxy.token())
            .json(&serde_json::json!({
                "url": format!("http://{upstream_addr}/test"),
                "method": "GET",
                "headers": {
                    "X-FetchAPI-Referer": "https://manga.example/"
                }
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(authed.status(), reqwest::StatusCode::OK);
        let json: serde_json::Value = authed.json().await.unwrap();
        assert_eq!(json["status"], 200);
        let decoded = base64_decode(json["bodyBase64"].as_str().unwrap()).unwrap();
        assert_eq!(decoded, br#"{"ok":true}"#);

        upstream_task.await.unwrap();
    }
}
