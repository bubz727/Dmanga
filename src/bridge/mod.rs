pub mod protocol;
pub mod provider;

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::Mutex;

use crate::bridge::protocol::{PingResult, RpcRequest, RpcResponse};
use crate::error::{DmangaError, Result};

const DEFAULT_RPC_TIMEOUT_SECS: u64 = 45;
const MAX_RESTARTS_IN_WINDOW: usize = 3;
const RESTART_WINDOW_SECS: u64 = 60;

/// Discovers `dmanga-runner.jar` from env override, executable directory, or dev build output.
pub fn discover_runner_jar() -> Option<PathBuf> {
    if let Ok(env_path) = std::env::var("DMANGA_RUNNER_JAR") {
        let p = PathBuf::from(env_path);
        if p.is_file() {
            return Some(p);
        }
    }

    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let sibling = dir.join("dmanga-runner.jar");
        if sibling.is_file() {
            return Some(sibling);
        }
    }

    let dev_path = PathBuf::from("runner/build/libs/dmanga-runner.jar");
    if dev_path.is_file() {
        return Some(dev_path);
    }

    None
}

struct SidecarTransport {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

struct SidecarState {
    transport: Option<SidecarTransport>,
    restart_timestamps: VecDeque<Instant>,
    /// Tracks currently loaded `(pkg -> jarPath)` so extensions are reloaded cleanly after a respawn.
    loaded_extensions: HashMap<String, PathBuf>,
}

/// Manages a Kotlin/JVM extension runner child process over NDJSON stdio with bounded auto-restart.
///
/// Process hygiene invariant:
/// - `kill_on_drop(true)` is set on the spawned child and `Drop` issues a best-effort `start_kill()`
///   so no orphan `java.exe` processes remain on exit, cancellation, or crash.
pub struct JvmSidecar {
    runner_jar: PathBuf,
    prefs_dir: Option<PathBuf>,
    state: Mutex<SidecarState>,
    next_id: AtomicU64,
}

impl JvmSidecar {
    /// Spawns `java -Xms64m -Xmx512m -jar <runner_jar>` and connects its stdio pipes.
    pub fn spawn(runner_jar: &Path, prefs_dir: Option<&Path>) -> Result<Self> {
        let transport = spawn_transport(runner_jar, prefs_dir)?;
        Ok(Self {
            runner_jar: runner_jar.to_path_buf(),
            prefs_dir: prefs_dir.map(Path::to_path_buf),
            state: Mutex::new(SidecarState {
                transport: Some(transport),
                restart_timestamps: VecDeque::new(),
                loaded_extensions: HashMap::new(),
            }),
            next_id: AtomicU64::new(1),
        })
    }

    /// Verifies sidecar liveness and reports JVM / extensionLib versions.
    pub async fn ping(&self) -> Result<PingResult> {
        self.call("system.ping", json!({})).await
    }

    /// Records a loaded extension package so it can be restored automatically if the sidecar respawns.
    pub async fn track_loaded_extension(&self, pkg: &str, jar_path: &Path) {
        let mut guard = self.state.lock().await;
        guard
            .loaded_extensions
            .insert(pkg.to_string(), jar_path.to_path_buf());
    }

    /// Sends a JSON-RPC 2.0 request and awaits the matching NDJSON response frame.
    /// Automatically respawns the sidecar (up to 3 times per 60s) if the child exited unexpectedly.
    pub async fn call<T: DeserializeOwned>(&self, method: &str, params: Value) -> Result<T> {
        let mut guard = self.state.lock().await;

        let first_attempt = self.call_locked(&mut guard, method, &params).await;
        match first_attempt {
            Ok(val) => Ok(val),
            Err(DmangaError::SidecarClosed) if method != "system.shutdown" => {
                self.respawn_locked(&mut guard).await?;
                self.call_locked(&mut guard, method, &params).await
            }
            Err(e) => Err(e),
        }
    }

    async fn call_locked<T: DeserializeOwned>(
        &self,
        state: &mut SidecarState,
        method: &str,
        params: &Value,
    ) -> Result<T> {
        let transport = state.transport.as_mut().ok_or(DmangaError::SidecarClosed)?;
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let req = RpcRequest::new(id, method, params.clone());
        let mut payload = serde_json::to_string(&req)?;
        payload.push('\n');

        let timeout_dur = Duration::from_secs(DEFAULT_RPC_TIMEOUT_SECS);
        let line_res = tokio::time::timeout(timeout_dur, async {
            transport
                .stdin
                .write_all(payload.as_bytes())
                .await
                .map_err(|_| DmangaError::SidecarClosed)?;
            transport
                .stdin
                .flush()
                .await
                .map_err(|_| DmangaError::SidecarClosed)?;

            let mut buf = String::new();
            let read = transport
                .stdout
                .read_line(&mut buf)
                .await
                .map_err(DmangaError::IpcIo)?;
            if read == 0 {
                return Err(DmangaError::SidecarClosed);
            }
            Ok(buf)
        })
        .await;

        let line = match line_res {
            Ok(Ok(line)) => line,
            Ok(Err(DmangaError::SidecarClosed)) => {
                state.transport = None;
                return Err(DmangaError::SidecarClosed);
            }
            Ok(Err(e)) => return Err(e),
            Err(_) => {
                return Err(DmangaError::IpcTimeout {
                    method: method.to_string(),
                    timeout_secs: DEFAULT_RPC_TIMEOUT_SECS,
                });
            }
        };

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

    async fn respawn_locked(&self, state: &mut SidecarState) -> Result<()> {
        let now = Instant::now();
        let window = Duration::from_secs(RESTART_WINDOW_SECS);
        while let Some(&front) = state.restart_timestamps.front() {
            if now.duration_since(front) > window {
                state.restart_timestamps.pop_front();
            } else {
                break;
            }
        }
        if state.restart_timestamps.len() >= MAX_RESTARTS_IN_WINDOW {
            return Err(DmangaError::SidecarRestartLimit {
                max_restarts: MAX_RESTARTS_IN_WINDOW,
                window_secs: RESTART_WINDOW_SECS,
            });
        }
        state.restart_timestamps.push_back(now);

        if let Some(mut old) = state.transport.take() {
            let _ = old.child.kill().await;
        }
        state.transport = Some(spawn_transport(
            &self.runner_jar,
            self.prefs_dir.as_deref(),
        )?);

        // Reload previously active extensions into the fresh JVM instance.
        let to_reload: Vec<(String, PathBuf)> = state
            .loaded_extensions
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        for (pkg, jar_path) in to_reload {
            let params = json!({
                "pkg": pkg,
                "jarPath": jar_path.to_string_lossy(),
            });
            let _ = self.call_locked::<Value>(state, "ext.load", &params).await;
        }
        Ok(())
    }

    /// Requests graceful sidecar shutdown and falls back to forced termination after 2 seconds.
    pub async fn shutdown(&self) {
        let _ = self.call::<Value>("system.shutdown", json!({})).await;
        let mut guard = self.state.lock().await;
        if let Some(mut transport) = guard.transport.take()
            && tokio::time::timeout(Duration::from_secs(2), transport.child.wait())
                .await
                .is_err()
        {
            let _ = transport.child.kill().await;
        }
    }
}

impl Drop for JvmSidecar {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.state.try_lock()
            && let Some(mut transport) = guard.transport.take()
        {
            let _ = transport.child.start_kill();
        }
    }
}

fn spawn_transport(runner_jar: &Path, prefs_dir: Option<&Path>) -> Result<SidecarTransport> {
    let mut cmd = Command::new("java");
    cmd.arg("-Xms64m").arg("-Xmx512m").arg("-XX:+UseG1GC");
    if let Some(dir) = prefs_dir {
        cmd.arg(format!("-Ddmanga.prefs.dir={}", dir.to_string_lossy()));
    }
    cmd.arg("-jar")
        .arg(runner_jar)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .kill_on_drop(true);

    let mut child = cmd.spawn().map_err(DmangaError::SidecarSpawn)?;
    let stdin = child.stdin.take().ok_or(DmangaError::SidecarClosed)?;
    let stdout = child.stdout.take().ok_or(DmangaError::SidecarClosed)?;

    Ok(SidecarTransport {
        child,
        stdin,
        stdout: BufReader::new(stdout),
    })
}
