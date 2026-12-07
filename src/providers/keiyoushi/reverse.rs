use std::collections::HashMap;
use std::sync::Arc;

use serde_json::{Value, json};

use crate::cdp::CdpController;
use crate::error::{DmangaError, Result};

/// Dispatches reverse JSON-RPC 2.0 requests initiated by the JVM sidecar (`host.*`)
/// to the Rust [CdpController].
pub(crate) async fn dispatch_reverse_rpc(
    cdp: Option<&Arc<CdpController>>,
    quiet_stderr: bool,
    id: Value,
    method: &str,
    params: &Value,
) -> Value {
    let Some(cdp) = cdp else {
        return json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {
                "code": -32020,
                "message": "CDP controller is not attached to sidecar"
            }
        });
    };

    let result: Result<Value> = match method {
        "host.solveCloudflare" => {
            let url = params
                .get("url")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let ua = params.get("userAgent").and_then(Value::as_str);
            let custom_challenge = params
                .get("customChallenge")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if !quiet_stderr {
                eprintln!("[cdp] Solving WAF/Cloudflare challenge for {url}...");
            }
            match cdp.solve_cloudflare(url, ua, custom_challenge).await {
                Ok(sol) => serde_json::to_value(sol).map_err(DmangaError::from),
                Err(e) => Err(e),
            }
        }
        "host.webviewOpen" => {
            let url = params
                .get("url")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let html_data = params.get("htmlData").and_then(Value::as_str);
            let headers = extract_string_map(params.get("headers"));
            let js_interfaces = extract_string_vec_map(params.get("jsInterfaces"));
            match cdp
                .webview_open(url, &headers, html_data, &js_interfaces)
                .await
            {
                Ok(res) => serde_json::to_value(res).map_err(DmangaError::from),
                Err(e) => Err(e),
            }
        }
        "host.webviewEval" => {
            let session_id = params
                .get("sessionId")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let script = params
                .get("script")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let wait_ms = params
                .get("waitMs")
                .and_then(Value::as_u64)
                .unwrap_or(1_200);
            let js_interfaces = extract_string_vec_map(params.get("jsInterfaces"));
            match cdp
                .webview_eval(session_id, script, wait_ms, &js_interfaces)
                .await
            {
                Ok(res) => serde_json::to_value(res).map_err(DmangaError::from),
                Err(e) => Err(e),
            }
        }
        "host.webviewClose" => {
            let session_id = params
                .get("sessionId")
                .and_then(Value::as_str)
                .unwrap_or_default();
            cdp.webview_close(session_id).await;
            Ok(json!({ "closed": true }))
        }
        _ => Err(DmangaError::Rpc {
            code: -32601,
            kind: "METHOD_NOT_FOUND".to_string(),
            message: format!("unknown reverse-RPC method: {method}"),
        }),
    };

    match result {
        Ok(val) => json!({ "jsonrpc": "2.0", "id": id, "result": val }),
        Err(e) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {
                "code": -32000,
                "message": e.to_string()
            }
        }),
    }
}

fn extract_string_map(val: Option<&Value>) -> HashMap<String, String> {
    val.and_then(Value::as_object)
        .map(|obj| {
            obj.iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                .collect()
        })
        .unwrap_or_default()
}

fn extract_string_vec_map(val: Option<&Value>) -> HashMap<String, Vec<String>> {
    val.and_then(Value::as_object)
        .map(|obj| {
            obj.iter()
                .filter_map(|(k, v)| {
                    v.as_array().map(|arr| {
                        let methods = arr
                            .iter()
                            .filter_map(Value::as_str)
                            .map(ToOwned::to_owned)
                            .collect();
                        (k.clone(), methods)
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}
