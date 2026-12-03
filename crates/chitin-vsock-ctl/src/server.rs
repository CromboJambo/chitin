//! Unix domain socket server for the chitin control endpoint.
//!
//! Accepts newline-delimited JSON-RPC 2.0 requests and dispatches them to a
//! `ControlHandler`. This transport is used for local development (bridging
//! between unkernel's userspace vsock and the Rust compositor). In production,
//! the same handler can be served over actual `AF_VSOCK` or TCP.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;
use tokio::sync::Mutex;
use tracing::{debug, error, info, warn};

use crate::protocol::{ErrorResponse, Request, Response, RpcError};

/// Default Unix socket path for the control endpoint.
pub const DEFAULT_SOCKET_PATH: &str = "/run/chitin/vsock-ctl.sock";

/// Server that listens on a Unix socket and handles JSON-RPC control requests.
pub struct ControlServer {
    /// Path to the Unix domain socket.
    socket_path: PathBuf,
    /// The handler that processes RPC methods.
    handler: Arc<Mutex<dyn crate::handler::ControlHandler>>,
}

impl ControlServer {
    /// Create a new control server bound to the given socket path.
    pub fn new<P: AsRef<Path>>(socket_path: P, handler: Arc<Mutex<dyn crate::handler::ControlHandler>>) -> Self {
        Self {
            socket_path: socket_path.as_ref().to_path_buf(),
            handler,
        }
    }

    /// Create a server with the default socket path.
    pub fn with_default_path(handler: Arc<Mutex<dyn crate::handler::ControlHandler>>) -> Self {
        Self::new(DEFAULT_SOCKET_PATH, handler)
    }

    /// Start listening and handling connections. Runs until the listener is dropped.
    ///
    /// # Errors
    ///
    /// Returns `ControlServerError` if the socket cannot be bound or created.
    pub async fn serve(&self) -> Result<(), ControlServerError> {
        // Remove stale socket file if present
        if self.socket_path.exists() {
            std::fs::remove_file(&self.socket_path)
                .map_err(|e| ControlServerError::Io { source: e, context: "removing stale socket".into() })?;
        }

        // Ensure parent directory exists
        if let Some(parent) = self.socket_path.parent() {
            if !parent.exists() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| ControlServerError::Io { source: e, context: "creating socket directory".into() })?;
            }
        }

        let listener = UnixListener::bind(&self.socket_path)
            .map_err(|e| ControlServerError::Io { source: e, context: format!("binding to {}", self.socket_path.display()) })?;

        info!(
            path = %self.socket_path.display(),
            "chitin-vsock-ctl: control endpoint listening"
        );

        loop {
            match listener.accept().await {
                Ok((stream, addr)) => {
                    debug!("control: new connection from {addr:?}");
                    let handler = Arc::clone(&self.handler);
                    tokio::spawn(async move {
                        if let Err(e) = handle_connection(stream, handler).await {
                            error!("control: connection error: {e}");
                        }
                    });
                }
                Err(e) => {
                    error!("control: accept failed: {e}");
                    break;
                }
            }
        }

        Ok(())
    }
}

/// Handle a single client connection (read requests, write responses).
async fn handle_connection(
    stream: tokio::net::UnixStream,
    handler: Arc<Mutex<dyn crate::handler::ControlHandler>>,
) -> Result<(), ControlServerError> {
    let (read_half, mut write_half) = stream.into_split();
    let mut reader = BufReader::new(read_half).lines();

    while let Some(line) = reader.next_line().await? {
        if line.trim().is_empty() {
            continue;
        }

        debug!("control: received request: {}", &line[..line.len().min(200)]);

        // Parse the request
        let response_value: Value = match serde_json::from_str::<Request>(&line) {
            Ok(req) => {
                let h = handler.lock().await;
                let result = crate::handler::dispatch_request_dyn(&*h, &req.method, &req.params);
                match result {
                    Ok(value) => Response {
                        jsonrpc: "2.0".to_string(),
                        result: value,
                        id: req.id,
                    }
                    .serialize_to_value(),
                    Err(err) => ErrorResponse {
                        jsonrpc: "2.0".to_string(),
                        error: err,
                        id: req.id,
                    }
                    .serialize_to_value(),
                }
            }
            Err(e) => {
                warn!("control: parse error: {e}");
                ErrorResponse {
                    jsonrpc: "2.0".to_string(),
                    error: RpcError::parse_error(),
                    id: Value::Null,
                }
                .serialize_to_value()
            }
        };

        // Write the response (newline-delimited)
        let response_line = serde_json::to_string(&response_value)
            .map_err(|e| ControlServerError::Serialize(e.to_string()))?;
        write_half
            .write_all(response_line.as_bytes())
            .await
            .map_err(|e| ControlServerError::Io { source: e, context: "socket write".into() })?;
        write_half.write_all(b"
").await.map_err(|e| ControlServerError::Io { source: e, context: "socket write".into() })?;
    }

    Ok(())
}

impl Response {
    fn serialize_to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

impl ErrorResponse {
    fn serialize_to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

/// Errors from the control server.
#[derive(Debug, thiserror::Error)]
pub enum ControlServerError {
    /// I/O error with context.
    #[error("I/O error ({context}): {source}")]
    Io {
        #[source]
        source: std::io::Error,
        context: String,
    },
    /// Serialization error.
    #[error("serialization error: {0}")]
    Serialize(String),
}

impl From<tokio::io::Error> for ControlServerError {
    fn from(e: tokio::io::Error) -> Self {
        Self::Io {
            source: e,
            context: "socket operation".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handler::{ControlHandler, NoopHandler};
    use std::time::Duration;
    use tempfile::TempDir;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::UnixStream;

    #[tokio::test]
    async fn test_server_roundtrip() {
        let tmp = TempDir::new().unwrap();
        let socket_path = tmp.path().join("test.sock");

        let handler: Arc<Mutex<dyn ControlHandler>> = Arc::new(Mutex::new(NoopHandler));
        let server = ControlServer::new(&socket_path, Arc::clone(&handler));

        // Start the server in the background
        let server_handle = tokio::spawn(async move { server.serve().await });

        // Wait for the socket to be ready
        tokio::time::sleep(Duration::from_millis(100)).await;

        // Connect and send a request
        let stream = UnixStream::connect(&socket_path).await.unwrap();
        let (read_half, mut write_half) = stream.into_split();
        let mut reader = BufReader::new(read_half);

        let request = r#"{"jsonrpc":"2.0","method":"list_windows","params":[],"id":1}"#;
        write_half.write_all(format!("{request}\n").as_bytes()).await.unwrap();

        // Read the response
        let mut line = String::new();
        reader.read_line(&mut line).await.unwrap();
        let response: Value = serde_json::from_str(&line).unwrap();

        assert_eq!(response["jsonrpc"], "2.0");
        assert_eq!(response["id"], 1);
        assert!(response["result"].is_array());

        // Cleanup
        server_handle.abort();
    }

    #[tokio::test]
    async fn test_server_unknown_method() {
        let tmp = TempDir::new().unwrap();
        let socket_path = tmp.path().join("test.sock");

        let handler: Arc<Mutex<dyn ControlHandler>> = Arc::new(Mutex::new(NoopHandler));
        let server = ControlServer::new(&socket_path, Arc::clone(&handler));

        let server_handle = tokio::spawn(async move { server.serve().await });
        tokio::time::sleep(Duration::from_millis(100)).await;

        let stream = UnixStream::connect(&socket_path).await.unwrap();
        let (read_half, mut write_half) = stream.into_split();
        let mut reader = BufReader::new(read_half);

        let request = r#"{"jsonrpc":"2.0","method":"nonexistent","params":[],"id":2}"#;
        write_half.write_all(format!("{request}\n").as_bytes()).await.unwrap();

        let mut line = String::new();
        reader.read_line(&mut line).await.unwrap();
        let response: Value = serde_json::from_str(&line).unwrap();

        assert_eq!(response["error"]["code"], -32601);
        assert!(response["error"]["message"].as_str().unwrap().contains("nonexistent"));

        server_handle.abort();
    }
}
