use thiserror::Error;

/// Internal domain, repository, and IPC error types for Dmanga core.
#[derive(Debug, Error)]
pub enum DmangaError {
    #[error("failed to spawn JVM sidecar: {0}")]
    SidecarSpawn(#[source] std::io::Error),

    #[error("sidecar process closed unexpectedly")]
    SidecarClosed,

    #[error("sidecar exceeded restart limit ({max_restarts} restarts within {window_secs}s)")]
    SidecarRestartLimit {
        max_restarts: usize,
        window_secs: u64,
    },

    #[error("IPC I/O error: {0}")]
    IpcIo(#[source] std::io::Error),

    #[error("IPC serialization error: {0}")]
    IpcJson(#[from] serde_json::Error),

    #[error("IPC request '{method}' timed out after {timeout_secs}s")]
    IpcTimeout { method: String, timeout_secs: u64 },

    #[error("extension RPC error [{kind}] ({code}): {message}")]
    Rpc {
        code: i32,
        kind: String,
        message: String,
    },

    #[error("missing result payload in RPC response for '{method}'")]
    MissingRpcResult { method: String },

    #[error("HTTP request failed: {0}")]
    Http(#[from] reqwest::Error),

    #[error("filesystem I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("invalid URL '{0}': {1}")]
    InvalidUrl(String, String),

    #[error("extension catalog is not synced yet; run 'dmanga ext sync' first")]
    CatalogNotSynced,

    #[error("extension not found: {0}")]
    ExtensionNotFound(String),

    #[error("extension '{0}' does not provide a JAR download URL")]
    MissingJarUrl(String),

    #[error("no extension matches URL host '{0}'")]
    NoExtensionForHost(String),

    #[error("downloaded artifact is empty or corrupted: {0}")]
    CorruptedArtifact(String),

    #[error("reader error: {0}")]
    Reader(String),

    #[error("backend engine '{engine}' is unavailable: {reason}")]
    EngineUnavailable {
        engine: &'static str,
        reason: String,
    },
}

pub type Result<T> = std::result::Result<T, DmangaError>;
