use thiserror::Error;

/// Internal domain and IPC error types for Dmanga core.
#[derive(Debug, Error)]
pub enum DmangaError {
    #[error("failed to spawn JVM sidecar: {0}")]
    SidecarSpawn(#[source] std::io::Error),

    #[error("sidecar process closed unexpectedly")]
    SidecarClosed,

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
}

pub type Result<T> = std::result::Result<T, DmangaError>;
