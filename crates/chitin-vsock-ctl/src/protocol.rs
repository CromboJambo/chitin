//! JSON-RPC 2.0 protocol types for the chitin control endpoint.
//!
//! Messages are newline-delimited JSON over a byte stream (Unix socket, vsock, or TCP).

use serde::{Deserialize, Serialize};
use std::fmt;

/// A JSON-RPC 2.0 request from the client (web console / unkernel guest).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Request {
    /// Protocol version (always "2.0").
    pub jsonrpc: String,
    /// Method name (e.g., `"list_windows"`, `"screenshot"`).
    pub method: String,
    /// Positional parameters for the method.
    #[serde(default)]
    pub params: Vec<serde_json::Value>,
    /// Request identifier (echoed in the response).
    pub id: serde_json::Value,
}

/// A JSON-RPC 2.0 success response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Response {
    /// Protocol version (always "2.0").
    pub jsonrpc: String,
    /// The result value (method-specific).
    pub result: serde_json::Value,
    /// Echo of the request id.
    pub id: serde_json::Value,
}

/// A JSON-RPC 2.0 error response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ErrorResponse {
    /// Protocol version (always "2.0").
    pub jsonrpc: String,
    /// The error object.
    pub error: RpcError,
    /// Echo of the request id.
    pub id: serde_json::Value,
}

/// JSON-RPC 2.0 error object with standard error codes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcError {
    /// Standard JSON-RPC error code.
    pub code: i64,
    /// Human-readable error message.
    pub message: String,
    /// Optional additional error data.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
}

impl RpcError {
    /// Parse error (-32700): Invalid JSON was received by the server.
    #[must_use]
    pub fn parse_error() -> Self {
        Self {
            code: -32700,
            message: "Parse error".to_string(),
            data: None,
        }
    }

    /// Invalid Request (-32600): The JSON sent is not a valid Request object.
    #[must_use]
    pub fn invalid_request() -> Self {
        Self {
            code: -32600,
            message: "Invalid Request".to_string(),
            data: None,
        }
    }

    /// Method not found (-32601).
    #[must_use]
    pub fn method_not_found(method: &str) -> Self {
        Self {
            code: -32601,
            message: format!("Method not found: {method}"),
            data: None,
        }
    }

    /// Invalid params (-32602).
    pub fn invalid_params(msg: impl Into<String>) -> Self {
        Self {
            code: -32602,
            message: msg.into(),
            data: None,
        }
    }

    /// Internal error (-32603).
    pub fn internal(msg: impl Into<String>) -> Self {
        Self {
            code: -32603,
            message: msg.into(),
            data: None,
        }
    }
}

impl fmt::Display for RpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "RPC error {}: {}", self.code, self.message)
    }
}

/// Window information returned by `list_windows`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowInfo {
    /// Unique window identifier.
    pub id: u64,
    /// Window title.
    pub title: String,
    /// Application ID (if set).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub app_id: String,
    /// X position on the output.
    pub x: i32,
    /// Y position on the output.
    pub y: i32,
    /// Window width in pixels.
    pub width: u32,
    /// Window height in pixels.
    pub height: u32,
    /// Whether the window is maximized.
    pub maximized: bool,
    /// Whether the window is fullscreen.
    pub fullscreen: bool,
    /// Whether this window currently has focus.
    pub focused: bool,
}

/// Screenshot result (base64-encoded PNG).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Screenshot {
    /// Base64-encoded PNG image data.
    pub data_base64: String,
    /// Image width in pixels.
    pub width: u32,
    /// Image height in pixels.
    pub height: u32,
    /// Unix timestamp (milliseconds) when the screenshot was taken.
    pub timestamp_ms: u128,
}

/// Log entry for `get_logs`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogEntry {
    /// Unix timestamp (milliseconds).
    pub timestamp_ms: u128,
    /// Log level (trace, debug, info, warn, error).
    pub level: String,
    /// Log message.
    pub message: String,
}

/// Output configuration for `set_output_config`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutputConfig {
    /// Output width in pixels.
    pub width: u32,
    /// Output height in pixels.
    pub height: u32,
    /// Refresh rate in Hz (optional).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh_hz: Option<u32>,
}

/// Input event for compositor control.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum InputEvent {
    /// Key press/release.
    Key {
        /// Linux input key code (e.g., 30 = 'a').
        code: u16,
        /// true = press, false = release.
        down: bool,
    },
    /// Mouse motion.
    Motion {
        /// Delta X in pixels.
        dx: i32,
        /// Delta Y in pixels.
        dy: i32,
    },
    /// Mouse button press/release.
    Button {
        /// Button code (1 = left, 2 = middle, 3 = right).
        button: u8,
        /// true = press, false = release.
        down: bool,
    },
}
