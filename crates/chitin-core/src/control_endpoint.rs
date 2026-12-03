//! Unix socket control endpoint for the chitin compositor.
//!
//! Provides a poll-compatible control listener that accepts JSON-RPC 2.0
//! requests over a Unix domain socket and dispatches them to the control
//! handler functions in [`crate::control`].

use std::os::unix::io::{AsRawFd, FromRawFd, OwnedFd};
use std::path::{Path, PathBuf};

use chitin_vsock_ctl::{Request, Response, RpcError};
use serde_json::Value;
use tracing::{info, warn};

use crate::ChitinState;

/// Default Unix socket path for the control endpoint.
pub const DEFAULT_CONTROL_SOCKET: &str = "/run/chitin/control.sock";

/// Control endpoint listener bound to a Unix domain socket.
pub struct ControlEndpoint {
    /// The listening socket (owned).
    listener: OwnedFd,
    /// Socket path (for logging and cleanup).
    socket_path: PathBuf,
}

impl ControlEndpoint {
    /// Create a new control endpoint at the given path.
    ///
    /// Removes any stale socket file before binding.
    pub fn bind(socket_path: &str) -> std::io::Result<Self> {
        let path = PathBuf::from(socket_path);

        // Remove stale socket if present.
        if path.exists() {
            std::fs::remove_file(&path)?;
        }

        // Create parent directory if needed.
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }

        // Create Unix stream socket using libc.
        let fd = unsafe {
            libc::socket(libc::AF_UNIX, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0)
        };
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }

        // Bind to the path.
        let addr = UnixSocketAddr::from_path(&path)?;
        let bind_result = unsafe {
            libc::bind(
                fd,
                &addr as *const _ as *const libc::sockaddr,
                addr.len() as libc::socklen_t,
            )
        };
        if bind_result < 0 {
            unsafe { libc::close(fd) };
            return Err(std::io::Error::last_os_error());
        }

        // Listen for connections.
        if unsafe { libc::listen(fd, 5) } < 0 {
            unsafe { libc::close(fd) };
            return Err(std::io::Error::last_os_error());
        }

        info!("control endpoint listening on {}", socket_path);

        Ok(Self {
            listener: unsafe { OwnedFd::from_raw_fd(fd) },
            socket_path: path,
        })
    }

    /// Create at the default path.
    pub fn bind_default() -> std::io::Result<Self> {
        Self::bind(DEFAULT_CONTROL_SOCKET)
    }

    /// Get the raw fd for poll integration.
    pub fn as_raw_fd(&self) -> i32 {
        self.listener.as_raw_fd()
    }

    /// Accept a connection and handle one JSON-RPC request.
    ///
    /// This is a one-shot handler: accepts a connection, reads one line
    /// (one JSON-RPC request), dispatches it, writes the response, and
    /// closes the connection. Suitable for the web console which reconnects
    /// per request.
    pub fn handle_one_request(&self, state: &mut ChitinState) {
        let conn_fd = unsafe {
            libc::accept(self.listener.as_raw_fd(), std::ptr::null_mut(), std::ptr::null_mut())
        };
        if conn_fd < 0 {
            warn!("control endpoint accept failed: {}", std::io::Error::last_os_error());
            return;
        }

        info!("control endpoint: connection accepted");

        // Read one line (newline-delimited JSON-RPC).
        let mut buf = [0u8; 4096];
        let mut read_buf = Vec::new();
        loop {
            let n = unsafe { libc::read(conn_fd, buf.as_mut_ptr() as *mut _, buf.len()) };
            if n <= 0 {
                break;
            }
            read_buf.extend_from_slice(&buf[..n as usize]);
            if read_buf.contains(&b'\n') {
                break;
            }
        }

        // Parse and dispatch.
        let response = if read_buf.is_empty() {
            None
        } else {
            let line = String::from_utf8_lossy(&read_buf).trim().to_string();
            match serde_json::from_str::<Request>(&line) {
                Ok(req) => Some(self.dispatch_request(state, req)),
                Err(e) => {
                    warn!("control endpoint parse error: {}", e);
                    Some(Response {
                        jsonrpc: "2.0".to_string(),
                        result: serde_json::json!({
                            "error": {
                                "code": -32700,
                                "message": format!("parse error: {}", e)
                            }
                        }),
                        id: Value::Null,
                    })
                }
            }
        };

        // Write the response.
        if let Some(resp) = response {
            if let Ok(mut bytes) = serde_json::to_vec(&resp) {
                bytes.push(b'\n');
                let mut written = 0;
                while written < bytes.len() {
                    let n = unsafe {
                        libc::write(
                            conn_fd,
                            bytes[written..].as_ptr() as *const _,
                            bytes.len() - written,
                        )
                    };
                    if n <= 0 {
                        break;
                    }
                    written += n as usize;
                }
            }
        }

        // Close the connection.
        unsafe { libc::close(conn_fd) };
    }

    /// Dispatch a parsed JSON-RPC request to the appropriate handler.
    fn dispatch_request(&self, state: &mut ChitinState, req: Request) -> Response {
        let id = req.id;
        let method = &req.method;
        let params = &req.params;

        info!("control RPC: {}", method);

        let result_value = match method.as_str() {
            "list_windows" => serde_json::to_value(crate::control::list_windows(state))
                .unwrap_or(Value::Array(vec![])),
            "focus_window" => match params.first().and_then(|v| v.as_u64()) {
                Some(id) => crate::control::focus_window(state, id).map(|_| Value::Null),
                None => Err(RpcError::invalid_params("missing window id")),
            }
            .unwrap_or_else(error_value),
            "close_window" => match params.first().and_then(|v| v.as_u64()) {
                Some(id) => crate::control::close_window(state, id).map(|_| Value::Null),
                None => Err(RpcError::invalid_params("missing window id")),
            }
            .unwrap_or_else(error_value),
            "get_logs" => {
                let lines = params.first().and_then(|v| v.as_u64()).unwrap_or(50) as usize;
                serde_json::to_value(crate::control::get_logs(state, lines))
                    .unwrap_or(Value::Array(vec![]))
            }
            "screenshot" => match crate::control::screenshot(state) {
                Ok(s) => serde_json::to_value(s).unwrap_or_else(|e| error_value(RpcError {
                    code: -32603,
                    message: format!("serialize failed: {}", e),
                    data: None,
                })),
                Err(e) => error_value(e),
            },
            "set_output_config" => match params.first() {
                Some(v) => match serde_json::from_value::<chitin_vsock_ctl::OutputConfig>(v.clone()) {
                    Ok(config) => crate::control::set_output_config(state, config).map(|_| Value::Null),
                    Err(_) => Err(RpcError::invalid_params("missing or invalid config")),
                },
                None => Err(RpcError::invalid_params("missing config")),
            }
            .unwrap_or_else(error_value),
            "restart_shell" => crate::control::restart_shell().map(|_| Value::Null).unwrap_or_else(error_value),
            "inject_input" => match params.first() {
                Some(v) => match serde_json::from_value::<chitin_vsock_ctl::InputEvent>(v.clone()) {
                    Ok(event) => crate::control::inject_input(event).map(|_| Value::Null),
                    Err(_) => Err(RpcError::invalid_params("missing or invalid event")),
                },
                None => Err(RpcError::invalid_params("missing event")),
            }
            .unwrap_or_else(error_value),
            _ => error_value(RpcError::method_not_found(method)),
        };

        Response {
            jsonrpc: "2.0".to_string(),
            result: result_value,
            id,
        }
    }
}

/// Build an error JSON value from an RpcError.
fn error_value(e: RpcError) -> Value {
    serde_json::json!({
        "error": {
            "code": e.code,
            "message": e.message
        }
    })
}

impl Drop for ControlEndpoint {
    fn drop(&mut self) {
        // Clean up the socket file.
        if self.socket_path.exists() {
            let _ = std::fs::remove_file(&self.socket_path);
        }
    }
}

/// Unix domain socket address in sockaddr_un layout.
struct UnixSocketAddr {
    sun_family: u16,
    sun_path: [u8; 108],
}

impl UnixSocketAddr {
    fn from_path(path: &Path) -> std::io::Result<Self> {
        let mut addr = UnixSocketAddr {
            sun_family: 0,
            sun_path: [0u8; 108],
        };
        let bytes = path.as_os_str().as_encoded_bytes();
        if bytes.len() >= addr.sun_path.len() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "socket path too long",
            ));
        }
        addr.sun_family = libc::AF_UNIX as u16;
        addr.sun_path[..bytes.len()].copy_from_slice(bytes);
        Ok(addr)
    }

    fn len(&self) -> usize {
        std::mem::size_of::<u16>() + self.sun_path.iter().position(|&b| b == 0).unwrap_or(108) + 1
    }
}

unsafe impl Send for UnixSocketAddr {}
