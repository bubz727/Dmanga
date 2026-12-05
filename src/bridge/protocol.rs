use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::model::{Chapter, FilterItem, Page, SourceInfo};

/// Outbound JSON-RPC 2.0 request frame sent to the JVM sidecar over NDJSON stdio.
/// Must stay synchronized with `runner/src/main/kotlin/dmanga/runner/rpc/Protocol.kt`.
#[derive(Debug, Serialize)]
pub struct RpcRequest<'a> {
    pub jsonrpc: &'static str,
    pub id: u64,
    pub method: &'a str,
    pub params: Value,
}

impl<'a> RpcRequest<'a> {
    pub fn new(id: u64, method: &'a str, params: Value) -> Self {
        Self {
            jsonrpc: "2.0",
            id,
            method,
            params,
        }
    }
}

/// Inbound JSON-RPC 2.0 response frame received from the JVM sidecar.
#[derive(Debug, Deserialize)]
pub struct RpcResponse {
    pub id: Option<u64>,
    pub result: Option<Value>,
    pub error: Option<RpcError>,
}

#[derive(Debug, Deserialize)]
pub struct RpcError {
    pub code: i32,
    pub message: String,
    pub data: Option<RpcErrorData>,
}

#[derive(Debug, Deserialize)]
pub struct RpcErrorData {
    pub kind: String,
    pub exception: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PingResult {
    pub status: String,
    pub jvm_version: String,
    pub ext_lib: String,
}

#[derive(Debug, Deserialize)]
pub struct LoadExtResult {
    pub sources: Vec<SourceInfo>,
}

#[derive(Debug, Deserialize)]
pub struct FiltersResult {
    pub filters: Vec<FilterItem>,
}

#[derive(Debug, Deserialize)]
pub struct ChaptersResult {
    pub chapters: Vec<Chapter>,
}

#[derive(Debug, Deserialize)]
pub struct PagesResult {
    pub pages: Vec<Page>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FetchImageResult {
    pub saved_path: String,
    pub bytes: u64,
    pub content_type: Option<String>,
}
