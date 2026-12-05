pub mod browser;
pub mod cookies;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::process::{Child, Command};
use tokio::sync::Mutex;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;

use crate::cdp::browser::discover_chromium_browser;
use crate::cdp::cookies::{CookieRecord, CookieStore, DomainSession};
use crate::error::{DmangaError, Result};
use crate::repo::catalog::normalize_host;

const CF_SOLVE_TIMEOUT_SECS: u64 = 90;
const CF_FAILURE_COOLDOWN_SECS: u64 = 15;

/// Result returned to the JVM sidecar for `host.solveCloudflare`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudflareSolution {
    pub cookies: Vec<CookieRecord>,
    pub user_agent: String,
}

/// A JavaScript -> Kotlin `@JavascriptInterface` invocation captured via CDP `Runtime.bindingCalled`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JsBridgeCall {
    pub iface: String,
    pub method: String,
    #[serde(default)]
    pub args: Vec<String>,
}

/// Result returned to the JVM sidecar for `host.webviewOpen` and `host.webviewEval`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebViewLoadResult {
    #[serde(default)]
    pub session_id: String,
    pub html: String,
    pub script_result: Option<String>,
    pub intercepted_urls: Vec<String>,
    pub cookies: Vec<CookieRecord>,
    #[serde(default)]
    pub js_calls: Vec<JsBridgeCall>,
}

/// Coordinates Chromium CDP sessions for Cloudflare challenges and persistent WebView shims.
///
/// Concurrency invariant:
/// - `domain_locks` enforces a per-domain mutex so concurrent download workers never spawn
///   duplicate browser windows for the same host.
pub struct CdpController {
    profile_dir: PathBuf,
    cookie_store: Arc<CookieStore>,
    domain_locks: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    failure_cooldowns: Mutex<HashMap<String, Instant>>,
    active_webviews: Mutex<HashMap<String, CdpBrowserSession>>,
    next_webview_id: std::sync::atomic::AtomicU64,
}

impl CdpController {
    pub fn new(profile_dir: PathBuf, cookie_store: Arc<CookieStore>) -> Self {
        Self {
            profile_dir,
            cookie_store,
            domain_locks: Mutex::new(HashMap::new()),
            failure_cooldowns: Mutex::new(HashMap::new()),
            active_webviews: Mutex::new(HashMap::new()),
            next_webview_id: std::sync::atomic::AtomicU64::new(1),
        }
    }

    pub fn cookie_store(&self) -> &Arc<CookieStore> {
        &self.cookie_store
    }

    /// Launches a deduplicated CDP browser session to solve a Cloudflare challenge for `url`.
    pub async fn solve_cloudflare(
        &self,
        url: &str,
        fallback_user_agent: Option<&str>,
    ) -> Result<CloudflareSolution> {
        let host = normalize_host(url)?;
        let domain_lock = self.domain_lock(&host).await;
        let _guard = domain_lock.lock().await;

        // Check cooldown so repeated failures do not open browser windows in a tight loop.
        {
            let cooldowns = self.failure_cooldowns.lock().await;
            if let Some(until) = cooldowns.get(&host)
                && Instant::now() < *until
            {
                return Err(DmangaError::Rpc {
                    code: -32010,
                    kind: "CF_COOLDOWN".to_string(),
                    message: format!("Cloudflare solver for '{host}' is in cooldown"),
                });
            }
        }

        // Reuse existing fresh cf_clearance if another worker just solved it before we acquired the lock.
        if let Some(session) = self.cookie_store.get_session(&host).await
            && session
                .cookies
                .iter()
                .any(|c| c.name == "cf_clearance" && c.value.len() > 5)
        {
            return Ok(CloudflareSolution {
                cookies: session.cookies,
                user_agent: session
                    .user_agent
                    .or_else(|| fallback_user_agent.map(ToOwned::to_owned))
                    .unwrap_or_else(default_user_agent),
            });
        }

        let res = self.run_cf_session(url, &host, fallback_user_agent).await;
        if res.is_err() {
            let mut cooldowns = self.failure_cooldowns.lock().await;
            cooldowns.insert(
                host,
                Instant::now() + Duration::from_secs(CF_FAILURE_COOLDOWN_SECS),
            );
        }
        res
    }

    /// Opens a persistent headless CDP session for an `android.webkit.WebView` instance.
    /// Subsequent `webview_eval` calls execute on this live DOM/JS context until `webview_close`.
    pub async fn webview_open(
        &self,
        url: &str,
        headers: &HashMap<String, String>,
        html_data: Option<&str>,
        js_interfaces: &HashMap<String, Vec<String>>,
    ) -> Result<WebViewLoadResult> {
        let host = normalize_host(url)?;
        let mut session = CdpBrowserSession::launch(&self.profile_dir, true).await?;

        session.send_cdp("Page.enable", json!({})).await?;
        session.send_cdp("Network.enable", json!({})).await?;
        session.send_cdp("Runtime.enable", json!({})).await?;

        // Restore persisted cookies (e.g. from `dmanga auth`) into this isolated browser session.
        if let Some(saved) = self.cookie_store.get_session(&host).await {
            session.inject_cookies(url, &saved.cookies).await;
        }

        if !headers.is_empty() {
            let _ = session
                .send_cdp("Network.setExtraHTTPHeaders", json!({ "headers": headers }))
                .await;
        }

        if !js_interfaces.is_empty() {
            let _ = session
                .send_cdp("Runtime.addBinding", json!({ "name": "__dmanga_js_bridge" }))
                .await;
            let bootstrap_js = build_js_interface_shim(js_interfaces);
            let _ = session
                .send_cdp(
                    "Page.addScriptToEvaluateOnNewDocument",
                    json!({ "source": bootstrap_js }),
                )
                .await;
        }

        if let Some(html_doc) = html_data {
            session.set_pending_html_override(url.to_string(), html_doc.to_string());
            let _ = session
                .send_cdp(
                    "Fetch.enable",
                    json!({
                        "patterns": [{ "urlPattern": "*", "resourceType": "Document" }]
                    }),
                )
                .await;
        }

        session.send_cdp("Page.navigate", json!({ "url": url })).await?;
        // Pump CDP events briefly so Fetch.fulfillRequest and initial document scripts run.
        session.wait_for_js_calls(Duration::from_millis(2_500)).await;

        let eval = session
            .send_cdp(
                "Runtime.evaluate",
                json!({
                    "expression": "document.documentElement ? document.documentElement.outerHTML : ''",
                    "returnByValue": true
                }),
            )
            .await?;
        let html = eval
            .pointer("/result/result/value")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();

        let cookies = session.fetch_cookies(url).await.unwrap_or_default();
        if !cookies.is_empty() {
            let _ = self
                .cookie_store
                .save_session(
                    &host,
                    DomainSession {
                        user_agent: None,
                        cookies: cookies.clone(),
                    },
                )
                .await;
        }

        let intercepted = session.drain_observed_urls();
        let js_calls = session.drain_js_calls();

        let session_id = format!(
            "wv-{}",
            self.next_webview_id
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        self.active_webviews
            .lock()
            .await
            .insert(session_id.clone(), session);

        Ok(WebViewLoadResult {
            session_id,
            html,
            script_result: None,
            intercepted_urls: intercepted,
            cookies,
            js_calls,
        })
    }

    /// Evaluates JavaScript inside an already-open WebView CDP session and returns any
    /// `@JavascriptInterface` calls triggered by the script.
    pub async fn webview_eval(
        &self,
        session_id: &str,
        script: &str,
        wait_ms: u64,
    ) -> Result<WebViewLoadResult> {
        let mut map = self.active_webviews.lock().await;
        let session = map.get_mut(session_id).ok_or_else(|| DmangaError::Rpc {
            code: -32015,
            kind: "WEBVIEW_CLOSED".to_string(),
            message: format!("WebView session not found: {session_id}"),
        })?;

        let res = session
            .send_cdp(
                "Runtime.evaluate",
                json!({
                    "expression": script,
                    "awaitPromise": true,
                    "returnByValue": true
                }),
            )
            .await?;
        let script_result = res.pointer("/result/result/value").map(|val| match val {
            Value::String(s) => serde_json::to_string(s).unwrap_or_else(|_| s.clone()),
            other => other.to_string(),
        });

        let wait = Duration::from_millis(wait_ms.clamp(200, 5_000));
        session.wait_for_js_calls(wait).await;

        Ok(WebViewLoadResult {
            session_id: session_id.to_string(),
            html: String::new(),
            script_result,
            intercepted_urls: session.drain_observed_urls(),
            cookies: Vec::new(),
            js_calls: session.drain_js_calls(),
        })
    }

    /// Closes and terminates a persistent WebView CDP browser session.
    pub async fn webview_close(&self, session_id: &str) {
        let removed = self.active_webviews.lock().await.remove(session_id);
        if let Some(session) = removed {
            session.close().await;
        }
    }

    async fn run_cf_session(
        &self,
        url: &str,
        host: &str,
        fallback_user_agent: Option<&str>,
    ) -> Result<CloudflareSolution> {
        // Visible browser window so users can complete interactive Turnstile checkboxes when required.
        let mut session = CdpBrowserSession::launch(&self.profile_dir, false).await?;
        session.send_cdp("Network.enable", json!({})).await?;
        session.send_cdp("Page.enable", json!({})).await?;
        session.send_cdp("Page.navigate", json!({ "url": url })).await?;

        let ua_resp = session
            .send_cdp(
                "Runtime.evaluate",
                json!({ "expression": "navigator.userAgent", "returnByValue": true }),
            )
            .await
            .ok();
        let user_agent = ua_resp
            .as_ref()
            .and_then(|v| v.pointer("/result/result/value"))
            .and_then(Value::as_str)
            .map(ToOwned::to_owned)
            .or_else(|| fallback_user_agent.map(ToOwned::to_owned))
            .unwrap_or_else(default_user_agent);

        let deadline = Instant::now() + Duration::from_secs(CF_SOLVE_TIMEOUT_SECS);
        let mut solved_cookies = Vec::new();
        while Instant::now() < deadline {
            if let Ok(cookies) = session.fetch_cookies(url).await
                && cookies
                    .iter()
                    .any(|c| c.name == "cf_clearance" && c.value.len() > 5)
            {
                solved_cookies = cookies;
                break;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }

        session.close().await;

        if solved_cookies.is_empty() {
            return Err(DmangaError::IpcTimeout {
                method: format!("host.solveCloudflare({host})"),
                timeout_secs: CF_SOLVE_TIMEOUT_SECS,
            });
        }

        self.cookie_store
            .save_session(
                host,
                DomainSession {
                    user_agent: Some(user_agent.clone()),
                    cookies: solved_cookies.clone(),
                },
            )
            .await?;

        Ok(CloudflareSolution {
            cookies: solved_cookies,
            user_agent,
        })
    }

    async fn domain_lock(&self, host: &str) -> Arc<Mutex<()>> {
        let mut map = self.domain_locks.lock().await;
        Arc::clone(
            map.entry(host.to_string())
                .or_insert_with(|| Arc::new(Mutex::new(()))),
        )
    }
}

struct CdpBrowserSession {
    child: Child,
    session_dir: PathBuf,
    ws: tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    next_id: u64,
    observed_urls: Vec<String>,
    js_calls: Vec<JsBridgeCall>,
    pending_html_override: Option<(String, String)>,
}

impl CdpBrowserSession {
    async fn launch(profile_dir: &Path, headless: bool) -> Result<Self> {
        let browser = discover_chromium_browser().ok_or_else(|| DmangaError::Rpc {
            code: -32011,
            kind: "NO_BROWSER".to_string(),
            message: "no Chromium-based browser (Brave, Chrome, Edge) found for CDP".to_string(),
        })?;

        let port = pick_free_local_port().await?;
        // Use a per-session user-data-dir so lingering SingletonLock files after Ctrl+C never block launch.
        let session_dir = profile_dir.join(format!("session-{}-{port}", std::process::id()));
        tokio::fs::create_dir_all(&session_dir).await?;

        let mut cmd = Command::new(browser);
        cmd.arg(format!("--remote-debugging-port={port}"))
            .arg(format!("--user-data-dir={}", session_dir.to_string_lossy()))
            .arg("--no-first-run")
            .arg("--no-default-browser-check")
            .arg("--disable-extensions")
            .arg("--disable-background-networking")
            .arg("--disable-blink-features=AutomationControlled")
            .arg("about:blank")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        if headless {
            cmd.arg("--headless=new");
        }

        let mut child = cmd.spawn().map_err(DmangaError::Io)?;
        let ws_url = match wait_for_page_ws_url(port).await {
            Ok(url) => url,
            Err(e) => {
                let _ = child.kill().await;
                let _ = tokio::fs::remove_dir_all(&session_dir).await;
                return Err(e);
            }
        };

        let (ws, _) = connect_async(&ws_url).await.map_err(|e| {
            let _ = child.start_kill();
            let _ = std::fs::remove_dir_all(&session_dir);
            DmangaError::Rpc {
                code: -32012,
                kind: "CDP_CONNECT_ERROR".to_string(),
                message: e.to_string(),
            }
        })?;

        Ok(Self {
            child,
            session_dir,
            ws,
            next_id: 1,
            observed_urls: Vec::new(),
            js_calls: Vec::new(),
            pending_html_override: None,
        })
    }

    async fn inject_cookies(&mut self, url: &str, cookies: &[CookieRecord]) {
        for c in cookies {
            let _ = self
                .send_cdp(
                    "Network.setCookie",
                    json!({
                        "url": url,
                        "name": c.name,
                        "value": c.value,
                        "domain": c.domain,
                        "path": c.path,
                        "httpOnly": c.http_only,
                        "secure": c.secure,
                    }),
                )
                .await;
        }
    }

    fn set_pending_html_override(&mut self, url: String, html: String) {
        self.pending_html_override = Some((url, html));
    }

    async fn send_cdp(&mut self, method: &str, params: Value) -> Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        let payload = json!({ "id": id, "method": method, "params": params });
        self.ws
            .send(Message::Text(payload.to_string().into()))
            .await
            .map_err(|e| DmangaError::Rpc {
                code: -32013,
                kind: "CDP_SEND_ERROR".to_string(),
                message: e.to_string(),
            })?;

        let deadline = Duration::from_secs(15);
        tokio::time::timeout(deadline, async {
            while let Some(msg) = self.ws.next().await {
                let msg = msg.map_err(|e| DmangaError::Rpc {
                    code: -32014,
                    kind: "CDP_RECV_ERROR".to_string(),
                    message: e.to_string(),
                })?;
                if let Message::Text(text) = msg
                    && let Ok(val) = serde_json::from_str::<Value>(&text)
                {
                    self.handle_event(&val).await;
                    if val.get("id").and_then(Value::as_u64) == Some(id) {
                        return Ok(val);
                    }
                }
            }
            Err(DmangaError::SidecarClosed)
        })
        .await
        .map_err(|_| DmangaError::IpcTimeout {
            method: method.to_string(),
            timeout_secs: 15,
        })?
    }

    async fn fetch_cookies(&mut self, url: &str) -> Result<Vec<CookieRecord>> {
        let resp = self
            .send_cdp("Network.getCookies", json!({ "urls": [url] }))
            .await?;
        let arr = resp
            .pointer("/result/cookies")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut out = Vec::with_capacity(arr.len());
        for item in arr {
            if let Ok(rec) = serde_json::from_value::<CookieRecord>(item) {
                out.push(rec);
            }
        }
        Ok(out)
    }

    async fn handle_event(&mut self, val: &Value) {
        match val.get("method").and_then(Value::as_str) {
            Some("Network.requestWillBeSent") => {
                if let Some(req_url) = val.pointer("/params/request/url").and_then(Value::as_str) {
                    self.observed_urls.push(req_url.to_string());
                }
            }
            Some("Runtime.exceptionThrown") => {
                if let Some(desc) = val
                    .pointer("/params/exceptionDetails/exception/description")
                    .and_then(Value::as_str)
                    .or_else(|| val.pointer("/params/exceptionDetails/text").and_then(Value::as_str))
                {
                    eprintln!("[cdp.js.err] {desc}");
                }
            }
            Some("Runtime.bindingCalled") => {
                if val.pointer("/params/name").and_then(Value::as_str)
                    == Some("__dmanga_js_bridge")
                    && let Some(payload) = val.pointer("/params/payload").and_then(Value::as_str)
                    && let Ok(call) = serde_json::from_str::<JsBridgeCall>(payload)
                {
                    self.js_calls.push(call);
                }
            }
            Some("Fetch.requestPaused") => {
                if let Some(req_id) = val.pointer("/params/requestId").and_then(Value::as_str) {
                    let req_url = val
                        .pointer("/params/request/url")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    let fulfill_html = self
                        .pending_html_override
                        .as_ref()
                        .filter(|(target_url, _)| {
                            req_url == target_url.as_str()
                                || req_url.trim_end_matches('/') == target_url.trim_end_matches('/')
                        })
                        .map(|(_, html)| html.clone());

                    let reply = if let Some(html) = fulfill_html {
                        self.pending_html_override = None;
                        let id = self.next_id;
                        self.next_id += 1;
                        json!({
                            "id": id,
                            "method": "Fetch.fulfillRequest",
                            "params": {
                                "requestId": req_id,
                                "responseCode": 200,
                                "responseHeaders": [
                                    { "name": "Content-Type", "value": "text/html; charset=utf-8" }
                                ],
                                "body": base64_encode(html.as_bytes()),
                            }
                        })
                    } else {
                        let id = self.next_id;
                        self.next_id += 1;
                        json!({
                            "id": id,
                            "method": "Fetch.continueRequest",
                            "params": { "requestId": req_id }
                        })
                    };
                    let _ = self.ws.send(Message::Text(reply.to_string().into())).await;
                }
            }
            _ => {}
        }
    }

    async fn wait_for_js_calls(&mut self, max_wait: Duration) {
        let deadline = Instant::now() + max_wait;
        let mut settle_deadline: Option<Instant> = None;

        while Instant::now() < deadline {
            let step_timeout = match settle_deadline {
                Some(sd) => sd.saturating_duration_since(Instant::now()),
                None => Duration::from_millis(250),
            };
            if step_timeout.is_zero() {
                break;
            }
            match tokio::time::timeout(step_timeout, self.ws.next()).await {
                Ok(Some(Ok(Message::Text(text)))) => {
                    if let Ok(val) = serde_json::from_str::<Value>(&text) {
                        let prev_len = self.js_calls.len();
                        self.handle_event(&val).await;
                        if self.js_calls.len() > prev_len {
                            settle_deadline = Some(Instant::now() + Duration::from_millis(800));
                        }
                    }
                }
                Ok(Some(Ok(_))) => {}
                Ok(None) | Ok(Some(Err(_))) => break,
                Err(_) => {
                    if !self.js_calls.is_empty() {
                        break;
                    }
                }
            }
        }
    }

    fn drain_observed_urls(&mut self) -> Vec<String> {
        std::mem::take(&mut self.observed_urls)
    }

    fn drain_js_calls(&mut self) -> Vec<JsBridgeCall> {
        std::mem::take(&mut self.js_calls)
    }

    async fn close(mut self) {
        let _ = self.ws.close(None).await;
        let _ = self.child.kill().await;
        let _ = tokio::fs::remove_dir_all(&self.session_dir).await;
    }
}

impl Drop for CdpBrowserSession {
    fn drop(&mut self) {
        let _ = self.child.start_kill();
        let _ = std::fs::remove_dir_all(&self.session_dir);
    }
}

async fn pick_free_local_port() -> Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    Ok(listener.local_addr()?.port())
}

async fn wait_for_page_ws_url(port: u16) -> Result<String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(2))
        .build()?;
    let endpoint = format!("http://127.0.0.1:{port}/json/list");

    for _ in 0..60 {
        if let Ok(resp) = client.get(&endpoint).send().await
            && let Ok(targets) = resp.json::<Vec<Value>>().await
            && let Some(ws) = targets.iter().find_map(|t| {
                if t.get("type").and_then(Value::as_str) == Some("page") {
                    t.get("webSocketDebuggerUrl").and_then(Value::as_str)
                } else {
                    None
                }
            })
        {
            return Ok(ws.to_string());
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }

    Err(DmangaError::IpcTimeout {
        method: "cdp.launch".to_string(),
        timeout_secs: 15,
    })
}

fn build_js_interface_shim(js_interfaces: &HashMap<String, Vec<String>>) -> String {
    let mut script = String::from("(function(){\n");
    for (iface, methods) in js_interfaces {
        let iface_json = serde_json::to_string(iface).unwrap_or_else(|_| "\"\"".to_string());
        script.push_str(&format!("window[{iface_json}] = window[{iface_json}] || {{}};\n"));
        for method in methods {
            let method_json = serde_json::to_string(method).unwrap_or_else(|_| "\"\"".to_string());
            script.push_str(&format!(
                "window[{iface_json}][{method_json}] = function() {{\n\
                 var args = Array.prototype.slice.call(arguments).map(function(a) {{ return a === undefined || a === null ? '' : String(a); }});\n\
                 if (typeof window.__dmanga_js_bridge === 'function') {{\n\
                   window.__dmanga_js_bridge(JSON.stringify({{ iface: {iface_json}, method: {method_json}, args: args }}));\n\
                 }}\n\
                 }};\n"
            ));
        }
    }
    script.push_str("})();");
    script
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

fn default_user_agent() -> String {
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
        .to_string()
}
