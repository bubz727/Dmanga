pub mod protocol;
pub mod provider;

use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::Mutex;

use crate::bridge::protocol::{PingResult, RpcRequest, RpcResponse};
use crate::error::{DmangaError, Result};

const DEFAULT_RPC_TIMEOUT_SECS: u64 = 45;

struct SidecarTransport {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

/// Manages a single Kotlin/JVM extension runner child process over NDJSON stdio.
///
/// Process hygiene invariant:
/// - `kill_on_drop(true)` is enabled on the spawned `Command` and `Drop` explicitly attempts
///   a best-effort `start_kill()` so no zombie `java.exe` processes remain on exit or cancellation.
pub struct JvmSidecar {
    transport: Mutex<SidecarTransport>,
    next_id: AtomicU64,
}

impl JvmSidecar {
    /// Spawns `java -Xms64m -Xmx512m -jar <runner_jar>` and connects its stdio pipes.
    pub fn spawn(runner_jar: &Path) -> Result<Self> {
        let mut cmd = Command::new("java");
        cmd.arg("-Xms64m")
            .arg("-Xmx512m")
            .arg("-XX:+UseG1GC")
            .arg("-jar")
            .arg(runner_jar)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .kill_on_drop(true);

        let mut child = cmd.spawn().map_err(DmangaError::SidecarSpawn)?;
        let stdin = child.stdin.take().ok_or(DmangaError::SidecarClosed)?;
        let stdout = child.stdout.take().ok_or(DmangaError::SidecarClosed)?;

        Ok(Self {
            transport: Mutex::new(SidecarTransport {
                child,
                stdin,
                stdout: BufReader::new(stdout),
            }),
            next_id: AtomicU64::new(1),
        })
    }

    /// Verifies sidecar liveness and reports JVM / extensionLib versions.
    pub async fn ping(&self) -> Result<PingResult> {
        self.call("system.ping", serde_json::json!({})).await
    }

    /// Sends a JSON-RPC 2.0 request and awaits the matching NDJSON response frame.
    pub async fn call<T: DeserializeOwned>(&self, method: &str, params: Value) -> Result<T> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let req = RpcRequest::new(id, method, params);
        let mut payload = serde_json::to_string(&req)?;
        payload.push('\n');

        let mut guard = self.transport.lock().await;
        let timeout_dur = Duration::from_secs(DEFAULT_RPC_TIMEOUT_SECS);

        let line = tokio::time::timeout(timeout_dur, async {
            guard
                .stdin
                .write_all(payload.as_bytes())
                .await
                .map_err(DmangaError::IpcIo)?;
            guard.stdin.flush().await.map_err(DmangaError::IpcIo)?;

            let mut buf = String::new();
            let read = guard
                .stdout
                .read_line(&mut buf)
                .await
                .map_err(DmangaError::IpcIo)?;
            if read == 0 {
                return Err(DmangaError::SidecarClosed);
            }
            Ok(buf)
        })
        .await
        .map_err(|_| DmangaError::IpcTimeout {
            method: method.to_string(),
            timeout_secs: DEFAULT_RPC_TIMEOUT_SECS,
        })??;

        let resp: RpcResponse = serde_json::from_str(&line)?;
        if let Some(err) = resp.error {
            let kind = err
                .data
                .map(|d| format!("{}:{}", d.kind, d.exception))
                .unwrap_or_else(|| "UNKNOWN".to_string());
            return Err(DmangaError::Rpc {
                code: err.code,
                kind,
                message: err.message,
            });
        }

        let result_val = resp.result.ok_or_else(|| DmangaError::MissingRpcResult {
            method: method.to_string(),
        })?;
        Ok(serde_json::from_value(result_val)?)
    }

    /// Requests graceful sidecar shutdown and falls back to forced termination after 2 seconds.
    pub async fn shutdown(&self) {
        let _ = self
            .call::<Value>("system.shutdown", serde_json::json!({}))
            .await;
        let mut guard = self.transport.lock().await;
        if tokio::time::timeout(Duration::from_secs(2), guard.child.wait())
            .await
            .is_err()
        {
            let _ = guard.child.kill().await;
        }
    }
}

impl Drop for JvmSidecar {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.transport.try_lock() {
            let _ = guard.child.start_kill();
        }
    }
}
