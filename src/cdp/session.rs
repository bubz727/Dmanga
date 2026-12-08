use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::process::{Child, Command};
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;

use crate::cdp::JsBridgeCall;
use crate::cdp::browser::discover_chromium_browser;
use crate::cdp::cookies::CookieRecord;
use crate::cdp::shim::base64_encode;
use crate::error::{DmangaError, Result};

/// Active Chromium DevTools Protocol browser process and WebSocket connection.
///
/// Process hygiene invariant:
/// - Each session uses an isolated `session-<pid>-<port>` user-data-dir deleted on `close()`/`Drop`
///   so lingering Chromium `SingletonLock` files after `Ctrl+C` never block subsequent launches.
pub(crate) struct CdpBrowserSession {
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
    pub(crate) async fn launch(profile_dir: &Path, headless: bool) -> Result<Self> {
        let browser = discover_chromium_browser().ok_or_else(|| DmangaError::Rpc {
            code: -32011,
            kind: "NO_BROWSER".to_string(),
            message: "no Chromium-based browser (Brave, Chrome, Edge) found for CDP".to_string(),
        })?;

        let port = pick_free_local_port().await?;
        let session_dir = profile_dir.join(format!("session-{}-{port}", std::process::id()));
        tokio::fs::create_dir_all(&session_dir).await?;
        write_doh_local_state(&session_dir).await;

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

    pub(crate) fn set_pending_html_override(&mut self, url: String, html: String) {
        self.pending_html_override = Some((url, html));
    }

    pub(crate) async fn inject_cookies(&mut self, url: &str, cookies: &[CookieRecord]) {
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

    pub(crate) async fn send_cdp(&mut self, method: &str, params: Value) -> Result<Value> {
        self.send_cdp_with_timeout(method, params, 15).await
    }

    pub(crate) async fn send_cdp_with_timeout(
        &mut self,
        method: &str,
        params: Value,
        timeout_secs: u64,
    ) -> Result<Value> {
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

        let deadline = Duration::from_secs(timeout_secs);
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
            timeout_secs,
        })?
    }

    pub(crate) async fn fetch_cookies(&mut self, url: &str) -> Result<Vec<CookieRecord>> {
        let resp = self
            .send_cdp("Network.getCookies", json!({ "urls": [url] }))
            .await?;
        Ok(parse_cookie_array(&resp))
    }

    pub(crate) async fn fetch_all_cookies(&mut self) -> Result<Vec<CookieRecord>> {
        let resp = self.send_cdp("Network.getAllCookies", json!({})).await?;
        Ok(parse_cookie_array(&resp))
    }

    pub(crate) async fn wait_for_js_calls(&mut self, max_wait: Duration) {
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

    pub(crate) fn drain_observed_urls(&mut self) -> Vec<String> {
        std::mem::take(&mut self.observed_urls)
    }

    pub(crate) fn drain_js_calls(&mut self) -> Vec<JsBridgeCall> {
        std::mem::take(&mut self.js_calls)
    }

    pub(crate) async fn close(mut self) {
        let _ = self.ws.close(None).await;
        let _ = self.child.kill().await;
        let _ = tokio::fs::remove_dir_all(&self.session_dir).await;
    }

    async fn handle_event(&mut self, val: &Value) {
        match val.get("method").and_then(Value::as_str) {
            Some("Network.requestWillBeSent") => {
                if let Some(req_url) = val.pointer("/params/request/url").and_then(Value::as_str) {
                    self.observed_urls.push(req_url.to_string());
                }
            }
            Some("Runtime.bindingCalled") => {
                if val.pointer("/params/name").and_then(Value::as_str) == Some("__dmanga_js_bridge")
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

fn parse_cookie_array(resp: &Value) -> Vec<CookieRecord> {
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
    out
}

/// Pre-populates Chromium's `Local State` with DNS-over-HTTPS so isolated CDP profiles
/// bypass transparent UDP-53 DNS hijacking by ISPs. Set `DMANGA_DOH_URL=off` to disable.
async fn write_doh_local_state(session_dir: &Path) {
    let template = match std::env::var("DMANGA_DOH_URL") {
        Ok(val) if val.trim().eq_ignore_ascii_case("off") => return,
        Ok(val) if !val.trim().is_empty() => val.trim().to_string(),
        _ => "https://cloudflare-dns.com/dns-query".to_string(),
    };
    let local_state = json!({
        "dns_over_https": {
            "mode": "secure",
            "templates": template
        }
    });
    if let Ok(bytes) = serde_json::to_vec(&local_state) {
        let _ = tokio::fs::write(session_dir.join("Local State"), bytes).await;
    }
}
