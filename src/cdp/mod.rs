pub mod browser;
pub mod cookies;
mod session;
mod shim;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Mutex;

use crate::cdp::cookies::{CookieRecord, CookieStore, DomainSession};
use crate::cdp::session::CdpBrowserSession;
use crate::cdp::shim::build_js_interface_shim;
use crate::error::{DmangaError, Result};
use crate::utils::host::normalize_host;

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
    #[serde(default)]
    pub script_error: Option<String>,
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
    active_webviews: Mutex<HashMap<String, Arc<Mutex<CdpBrowserSession>>>>,
    next_webview_id: AtomicU64,
}

impl CdpController {
    pub fn new(profile_dir: PathBuf, cookie_store: Arc<CookieStore>) -> Self {
        Self {
            profile_dir,
            cookie_store,
            domain_locks: Mutex::new(HashMap::new()),
            failure_cooldowns: Mutex::new(HashMap::new()),
            active_webviews: Mutex::new(HashMap::new()),
            next_webview_id: AtomicU64::new(1),
        }
    }

    pub fn cookie_store(&self) -> &Arc<CookieStore> {
        &self.cookie_store
    }

    /// Launches a deduplicated visible CDP browser session to solve a Cloudflare or custom WAF
    /// challenge (such as `/@waf/challenge` Turnstile gateways) for `url`.
    pub async fn solve_cloudflare(
        &self,
        url: &str,
        fallback_user_agent: Option<&str>,
        custom_challenge: bool,
    ) -> Result<CloudflareSolution> {
        let host = normalize_host(url)?;
        let domain_lock = self.domain_lock(&host).await;
        let _guard = domain_lock.lock().await;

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

        if !custom_challenge
            && let Some(session) = self.cookie_store.get_session(&host).await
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

        let res = self
            .run_cf_session(url, &host, fallback_user_agent, custom_challenge)
            .await;
        if res.is_err() {
            let mut cooldowns = self.failure_cooldowns.lock().await;
            cooldowns.insert(
                host,
                Instant::now() + Duration::from_secs(CF_FAILURE_COOLDOWN_SECS),
            );
        }
        res
    }

    /// Launches a visible CDP browser on `url` and waits until the user completes interactive
    /// site login or verification (signaled by pressing Enter), then persists all captured
    /// session cookies and the browser User-Agent to `CookieStore`.
    pub async fn interactive_login(&self, url: &str) -> Result<CloudflareSolution> {
        let host = normalize_host(url)?;
        let domain_lock = self.domain_lock(&host).await;
        let _guard = domain_lock.lock().await;

        let mut session = CdpBrowserSession::launch(&self.profile_dir, false).await?;
        session.send_cdp("Network.enable", json!({})).await?;
        session.send_cdp("Page.enable", json!({})).await?;

        if let Some(existing) = self.cookie_store.get_session(&host).await {
            session.inject_cookies(url, &existing.cookies).await;
        }

        session
            .send_cdp("Page.navigate", json!({ "url": url }))
            .await?;

        // Wait for user to finish logging in and press Enter (or Ctrl+C to cancel).
        let mut enter_task = tokio::task::spawn_blocking(|| {
            let mut line = String::new();
            let _ = std::io::stdin().read_line(&mut line);
        });
        let cancelled = tokio::select! {
            _ = &mut enter_task => false,
            _ = tokio::signal::ctrl_c() => true,
        };

        if cancelled {
            session.close().await;
            return Err(DmangaError::Rpc {
                code: -32016,
                kind: "AUTH_CANCELLED".to_string(),
                message: "interactive login cancelled by user".to_string(),
            });
        }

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
            .unwrap_or_else(default_user_agent);

        let all_cookies = match session.fetch_all_cookies().await {
            Ok(list) if !list.is_empty() => list,
            _ => session.fetch_cookies(url).await.unwrap_or_default(),
        };

        session.close().await;

        // Group cookies by normalized domain so both the main host and API/CDN subdomains
        // receive their authenticated session cookies.
        let mut by_domain: HashMap<String, Vec<CookieRecord>> = HashMap::new();
        for cookie in &all_cookies {
            let dom = cookie
                .domain
                .trim()
                .trim_start_matches('.')
                .to_ascii_lowercase();
            let key = if dom.is_empty() { host.clone() } else { dom };
            by_domain.entry(key).or_default().push(cookie.clone());
        }
        // Also ensure the target host entry always exists with all matching cookies.
        let host_cookies: Vec<CookieRecord> = all_cookies
            .iter()
            .filter(|c| {
                let dom = c.domain.trim().trim_start_matches('.').to_ascii_lowercase();
                dom.is_empty() || host == dom || host.ends_with(&format!(".{dom}"))
            })
            .cloned()
            .collect();
        if !host_cookies.is_empty() {
            by_domain.insert(host.clone(), host_cookies);
        }

        for (domain_key, cookies) in by_domain {
            self.cookie_store
                .save_session(
                    &domain_key,
                    DomainSession {
                        user_agent: Some(user_agent.clone()),
                        cookies,
                    },
                )
                .await?;
        }

        Ok(CloudflareSolution {
            cookies: all_cookies,
            user_agent,
        })
    }

    /// Opens a persistent headless CDP session for an `android.webkit.WebView` instance.
    pub async fn webview_open(
        &self,
        url: &str,
        headers: &HashMap<String, String>,
        html_data: Option<&str>,
        js_interfaces: &HashMap<String, Vec<String>>,
    ) -> Result<WebViewLoadResult> {
        let host = normalize_host(url).ok();
        let mut session = CdpBrowserSession::launch(&self.profile_dir, true).await?;

        session.send_cdp("Page.enable", json!({})).await?;
        session.send_cdp("Network.enable", json!({})).await?;
        session.send_cdp("Runtime.enable", json!({})).await?;

        if let Some(ref h) = host
            && let Some(saved) = self.cookie_store.get_session(h).await
        {
            session.inject_cookies(url, &saved.cookies).await;
        }
        if !headers.is_empty() {
            let _ = session
                .send_cdp("Network.setExtraHTTPHeaders", json!({ "headers": headers }))
                .await;
        }
        let _ = session
            .send_cdp(
                "Runtime.addBinding",
                json!({ "name": "__dmanga_js_bridge" }),
            )
            .await;
        if !js_interfaces.is_empty() {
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

        session
            .send_cdp("Page.navigate", json!({ "url": url }))
            .await?;
        session
            .wait_for_js_calls(Duration::from_millis(2_500))
            .await;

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

        let cookies = if host.is_some() {
            session.fetch_cookies(url).await.unwrap_or_default()
        } else {
            Vec::new()
        };
        if let Some(ref h) = host
            && !cookies.is_empty()
        {
            let existing_ua = self
                .cookie_store
                .get_session(h)
                .await
                .and_then(|s| s.user_agent);
            let _ = self
                .cookie_store
                .save_session(
                    h,
                    DomainSession {
                        user_agent: existing_ua,
                        cookies: cookies.clone(),
                    },
                )
                .await;
        }

        let intercepted = session.drain_observed_urls();
        let js_calls = session.drain_js_calls();
        let session_id = format!(
            "wv-{}",
            self.next_webview_id.fetch_add(1, Ordering::Relaxed)
        );
        self.active_webviews
            .lock()
            .await
            .insert(session_id.clone(), Arc::new(Mutex::new(session)));

        Ok(WebViewLoadResult {
            session_id,
            html,
            script_result: None,
            script_error: None,
            intercepted_urls: intercepted,
            cookies,
            js_calls,
        })
    }

    /// Evaluates JavaScript inside an already-open WebView CDP session, injecting any
    /// `@JavascriptInterface` shims registered after `loadUrl` / `loadDataWithBaseURL`.
    pub async fn webview_eval(
        &self,
        session_id: &str,
        script: &str,
        wait_ms: u64,
        js_interfaces: &HashMap<String, Vec<String>>,
    ) -> Result<WebViewLoadResult> {
        self.webview_eval_with_timeout(session_id, script, wait_ms, js_interfaces, 15)
            .await
    }

    pub async fn webview_eval_with_timeout(
        &self,
        session_id: &str,
        script: &str,
        wait_ms: u64,
        js_interfaces: &HashMap<String, Vec<String>>,
        timeout_secs: u64,
    ) -> Result<WebViewLoadResult> {
        let session_arc = {
            let map = self.active_webviews.lock().await;
            map.get(session_id)
                .cloned()
                .ok_or_else(|| DmangaError::Rpc {
                    code: -32015,
                    kind: "WEBVIEW_CLOSED".to_string(),
                    message: format!("WebView session not found: {session_id}"),
                })?
        };
        let mut session = session_arc.lock().await;

        if !js_interfaces.is_empty() {
            let shim_js = build_js_interface_shim(js_interfaces);
            let _ = session
                .send_cdp(
                    "Runtime.evaluate",
                    json!({ "expression": shim_js, "returnByValue": true }),
                )
                .await;
        }

        let res = session
            .send_cdp_with_timeout(
                "Runtime.evaluate",
                json!({
                    "expression": script,
                    "awaitPromise": true,
                    "returnByValue": true
                }),
                timeout_secs,
            )
            .await?;
        let script_result = res.pointer("/result/result/value").map(|val| match val {
            Value::String(s) => serde_json::to_string(s).unwrap_or_else(|_| s.clone()),
            other => other.to_string(),
        });
        let script_error = res.pointer("/result/exceptionDetails").map(|details| {
            details
                .pointer("/exception/description")
                .and_then(Value::as_str)
                .or_else(|| details.get("text").and_then(Value::as_str))
                .unwrap_or("JavaScript exception")
                .to_string()
        });

        let wait = Duration::from_millis(wait_ms.clamp(200, 5_000));
        session.wait_for_js_calls(wait).await;

        Ok(WebViewLoadResult {
            session_id: session_id.to_string(),
            html: String::new(),
            script_result,
            script_error,
            intercepted_urls: session.drain_observed_urls(),
            cookies: Vec::new(),
            js_calls: session.drain_js_calls(),
        })
    }

    /// Closes and terminates a persistent WebView CDP browser session.
    pub async fn webview_close(&self, session_id: &str) {
        let removed = self.active_webviews.lock().await.remove(session_id);
        if let Some(session_arc) = removed
            && let Ok(session) = Arc::try_unwrap(session_arc)
        {
            session.into_inner().close().await;
        }
    }

    async fn run_cf_session(
        &self,
        url: &str,
        host: &str,
        fallback_user_agent: Option<&str>,
        custom_challenge: bool,
    ) -> Result<CloudflareSolution> {
        let mut session = CdpBrowserSession::launch(&self.profile_dir, false).await?;
        session.send_cdp("Network.enable", json!({})).await?;
        session.send_cdp("Page.enable", json!({})).await?;

        if let Some(existing) = self.cookie_store.get_session(host).await {
            session.inject_cookies(url, &existing.cookies).await;
        }

        session
            .send_cdp("Page.navigate", json!({ "url": url }))
            .await?;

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

        let challenge_path = url::Url::parse(url)
            .ok()
            .map(|u| u.path().trim_end_matches('/').to_string())
            .unwrap_or_default();

        let deadline = Instant::now() + Duration::from_secs(CF_SOLVE_TIMEOUT_SECS);
        let mut solved_cookies = Vec::new();
        while Instant::now() < deadline {
            if !custom_challenge
                && let Ok(cookies) = session.fetch_cookies(url).await
                && cookies
                    .iter()
                    .any(|c| c.name == "cf_clearance" && c.value.len() > 5)
            {
                solved_cookies = cookies;
                break;
            }

            if custom_challenge
                && let Ok(loc_resp) = session
                    .send_cdp(
                        "Runtime.evaluate",
                        json!({ "expression": "window.location.href", "returnByValue": true }),
                    )
                    .await
                && let Some(current_href) = loc_resp
                    .pointer("/result/result/value")
                    .and_then(Value::as_str)
                && is_redirected_from_challenge(current_href, host, &challenge_path)
            {
                tokio::time::sleep(Duration::from_millis(500)).await;
                let host_cookies = collect_host_cookies(&mut session, url, host).await;
                if !host_cookies.is_empty() {
                    solved_cookies = host_cookies;
                    break;
                }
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

fn default_user_agent() -> String {
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
        .to_string()
}

/// Returns true once the browser has navigated from a custom WAF challenge path
/// (e.g. `/@waf/challenge`) to another page on the same host (or subdomain).
fn is_redirected_from_challenge(
    current_href: &str,
    target_host: &str,
    challenge_path: &str,
) -> bool {
    let Ok(parsed) = url::Url::parse(current_href) else {
        return false;
    };
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return false;
    }
    let Some(cur_host) = parsed.host_str() else {
        return false;
    };
    let cur_host = cur_host.trim_start_matches("www.").to_ascii_lowercase();
    let same_site = cur_host == target_host
        || cur_host.ends_with(&format!(".{target_host}"))
        || target_host.ends_with(&format!(".{cur_host}"));
    if !same_site {
        return false;
    }
    let cur_path = parsed.path().trim_end_matches('/');
    !challenge_path.is_empty()
        && cur_path != challenge_path
        && !cur_path.starts_with(challenge_path)
}

async fn collect_host_cookies(
    session: &mut CdpBrowserSession,
    url: &str,
    host: &str,
) -> Vec<CookieRecord> {
    let all = match session.fetch_all_cookies().await {
        Ok(list) if !list.is_empty() => list,
        _ => session.fetch_cookies(url).await.unwrap_or_default(),
    };
    all.into_iter()
        .filter(|c| {
            let dom = c.domain.trim().trim_start_matches('.').to_ascii_lowercase();
            dom.is_empty() || host == dom || host.ends_with(&format!(".{dom}"))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_redirect_away_from_waf_challenge() {
        assert!(!is_redirected_from_challenge(
            "about:blank",
            "comix.to",
            "/@waf/challenge"
        ));
        assert!(!is_redirected_from_challenge(
            "https://comix.to/@waf/challenge",
            "comix.to",
            "/@waf/challenge"
        ));
        assert!(!is_redirected_from_challenge(
            "https://comix.to/@waf/challenge?return=/home",
            "comix.to",
            "/@waf/challenge"
        ));
        assert!(is_redirected_from_challenge(
            "https://comix.to/",
            "comix.to",
            "/@waf/challenge"
        ));
        assert!(is_redirected_from_challenge(
            "https://comix.to/home",
            "comix.to",
            "/@waf/challenge"
        ));
        assert!(!is_redirected_from_challenge(
            "https://challenges.cloudflare.com/turnstile",
            "comix.to",
            "/@waf/challenge"
        ));
    }
}
