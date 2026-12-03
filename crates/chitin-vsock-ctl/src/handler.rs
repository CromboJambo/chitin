//! Control handler trait and JSON-RPC method dispatch for the chitin compositor.

use std::sync::Arc;

use serde_json::Value;
use tokio::sync::Mutex;
use tracing::{debug, warn};

use crate::protocol::{InputEvent, LogEntry, OutputConfig, RpcError, Screenshot, WindowInfo};

/// Trait implemented by the compositor to provide control operations.
///
/// The `chitin-vsock-ctl` server calls these methods in response to JSON-RPC
/// requests from the web console (or unkernel guest via vsock bridge).
pub trait ControlHandler: Send + Sync + 'static {
    /// List all currently mapped windows with their state.
    fn list_windows(&self) -> Vec<WindowInfo>;

    /// Bring a window to the front and give it focus.
    /// Returns an error if the window ID is not found.
    fn focus_window(&self, id: u64) -> Result<(), RpcError>;

    /// Close a window (sends `xdg_toplevel.close`).
    /// Returns an error if the window ID is not not found.
    fn close_window(&self, id: u64) -> Result<(), RpcError>;

    /// Get the last `lines` compositor log entries.
    fn get_logs(&self, lines: usize) -> Vec<LogEntry>;

    /// Capture the current compositor frame as a PNG screenshot.
    fn screenshot(&self) -> Result<Screenshot, RpcError>;

    /// Reconfigure the virtual output resolution and refresh rate.
    fn set_output_config(&self, config: OutputConfig) -> Result<(), RpcError>;

    /// Restart the chitin-shell process.
    fn restart_shell(&self) -> Result<(), RpcError>;

    /// Inject a synthetic input event into the compositor.
    fn inject_input(&self, event: InputEvent) -> Result<(), RpcError>;
}

/// Dispatches a JSON-RPC request to the appropriate `ControlHandler` method.
///
/// # Errors
///
/// Returns [`RpcError`] if the method is unknown, parameters are invalid, or the handler fails.
pub async fn dispatch_request(
    handler: &Arc<Mutex<dyn ControlHandler>>,
    method: &str,
    params: &[Value],
) -> Result<Value, RpcError> {
    let h = handler.lock().await;

    match method {
        "list_windows" => {
            debug!("RPC: list_windows");
            Ok(serde_json::to_value(h.list_windows()).unwrap_or(Value::Array(vec![])))
        }

        "focus_window" => {
            let id = parse_u64_param(params, 0)?;
            debug!("RPC: focus_window({id})");
            h.focus_window(id)?;
            Ok(Value::Null)
        }

        "close_window" => {
            let id = parse_u64_param(params, 0)?;
            debug!("RPC: close_window({id})");
            h.close_window(id)?;
            Ok(Value::Null)
        }

        "get_logs" => {
            let lines = params
                .first()
                .and_then(serde_json::Value::as_u64)
                .map_or(50, |n| (n.min(10_000)) as usize);
            debug!("RPC: get_logs({lines})");
            Ok(serde_json::to_value(h.get_logs(lines)).unwrap_or(Value::Array(vec![])))
        }

        "screenshot" => {
            debug!("RPC: screenshot");
            let shot = h.screenshot()?;
            Ok(serde_json::to_value(shot).map_err(|e| RpcError::internal(e.to_string()))?)
        }

        "set_output_config" => {
            let config = parse_param::<OutputConfig>(params, 0)?;
            debug!("RPC: set_output_config({config:?})");
            h.set_output_config(config)?;
            Ok(Value::Null)
        }

        "restart_shell" => {
            debug!("RPC: restart_shell");
            h.restart_shell()?;
            Ok(Value::Null)
        }

        "inject_input" => {
            let event = parse_param::<InputEvent>(params, 0)?;
            debug!("RPC: inject_input({event:?})");
            h.inject_input(event)?;
            Ok(Value::Null)
        }

        _ => Err(RpcError::method_not_found(method)),
    }
}


/// Dispatch a JSON-RPC request using a trait object (for use with `Mutex<dyn ControlHandler>`).
///
/// # Errors
///
/// Returns [`RpcError::method_not_found`] if the method is unknown, or an error from the handler.
pub fn dispatch_request_dyn(
    handler: &dyn ControlHandler,
    method: &str,
    params: &[Value],
) -> Result<Value, RpcError> {
    match method {
        "list_windows" => {
            debug!("RPC: list_windows");
            Ok(serde_json::to_value(handler.list_windows()).unwrap_or(Value::Array(vec![])))
        }

        "focus_window" => {
            let id = parse_u64_param(params, 0)?;
            debug!("RPC: focus_window({id})");
            handler.focus_window(id)?;
            Ok(Value::Null)
        }

        "close_window" => {
            let id = parse_u64_param(params, 0)?;
            debug!("RPC: close_window({id})");
            handler.close_window(id)?;
            Ok(Value::Null)
        }

        "get_logs" => {
            let lines = params
                .first()
                .and_then(serde_json::Value::as_u64)
                .map_or(50, |n| (n.min(10_000)) as usize);
            debug!("RPC: get_logs({lines})");
            Ok(serde_json::to_value(handler.get_logs(lines)).unwrap_or(Value::Array(vec![])))
        }

        "screenshot" => {
            debug!("RPC: screenshot");
            let shot = handler.screenshot()?;
            Ok(serde_json::to_value(shot).map_err(|e| RpcError::internal(e.to_string()))?)
        }

        "set_output_config" => {
            let config = parse_param::<OutputConfig>(params, 0)?;
            debug!("RPC: set_output_config({config:?})");
            handler.set_output_config(config)?;
            Ok(Value::Null)
        }

        "restart_shell" => {
            debug!("RPC: restart_shell");
            handler.restart_shell()?;
            Ok(Value::Null)
        }

        "inject_input" => {
            let event = parse_param::<InputEvent>(params, 0)?;
            debug!("RPC: inject_input({event:?})");
            handler.inject_input(event)?;
            Ok(Value::Null)
        }

        _ => Err(RpcError::method_not_found(method)),
    }
}

/// Parse a u64 parameter at the given index.
fn parse_u64_param(params: &[Value], index: usize) -> Result<u64, RpcError> {
    params
        .get(index)
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| RpcError::invalid_params(format!("param[{index}] must be a u64")))
}

/// Parse a typed parameter at the given index.
fn parse_param<T: serde::de::DeserializeOwned>(params: &[Value], index: usize) -> Result<T, RpcError> {
    params
        .get(index)
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .ok_or_else(|| RpcError::invalid_params(format!("param[{index}] has invalid type")))
}

/// Default no-op handler for testing (returns empty results).
#[derive(Debug, Default)]
pub struct NoopHandler;

impl ControlHandler for NoopHandler {
    fn list_windows(&self) -> Vec<WindowInfo> {
        Vec::new()
    }

    fn focus_window(&self, _id: u64) -> Result<(), RpcError> {
        warn!("NoopHandler: focus_window called with no compositor attached");
        Ok(())
    }

    fn close_window(&self, _id: u64) -> Result<(), RpcError> {
        warn!("NoopHandler: close_window called with no compositor attached");
        Ok(())
    }

    fn get_logs(&self, _lines: usize) -> Vec<LogEntry> {
        Vec::new()
    }

    fn screenshot(&self) -> Result<Screenshot, RpcError> {
        Err(RpcError::internal("screenshot not available"))
    }

    fn set_output_config(&self, _config: OutputConfig) -> Result<(), RpcError> {
        warn!("NoopHandler: set_output_config called with no compositor attached");
        Ok(())
    }

    fn restart_shell(&self) -> Result<(), RpcError> {
        warn!("NoopHandler: restart_shell called with no compositor attached");
        Ok(())
    }

    fn inject_input(&self, _event: InputEvent) -> Result<(), RpcError> {
        warn!("NoopHandler: inject_input called with no compositor attached");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{Request, Response};

    #[tokio::test]
    async fn test_dispatch_list_windows() {
        let handler: Arc<Mutex<dyn ControlHandler>> = Arc::new(Mutex::new(NoopHandler));
        let result = dispatch_request(&handler, "list_windows", &[]).await;
        assert!(result.is_ok());
        let value = result.unwrap();
        assert!(value.is_array());
    }

    #[tokio::test]
    async fn test_dispatch_unknown_method() {
        let handler: Arc<Mutex<dyn ControlHandler>> = Arc::new(Mutex::new(NoopHandler));
        let result = dispatch_request(&handler, "nonexistent_method", &[]).await;
        assert!(result.is_err());
        let err = result.unwrap_err();
        assert_eq!(err.code, -32601);
    }

    #[tokio::test]
    async fn test_dispatch_focus_window_missing_param() {
        let handler: Arc<Mutex<dyn ControlHandler>> = Arc::new(Mutex::new(NoopHandler));
        let result = dispatch_request(&handler, "focus_window", &[]).await;
        assert!(result.is_err());
        let err = result.unwrap_err();
        assert_eq!(err.code, -32602);
    }

    #[test]
    fn test_request_serialization() {
        let req = Request {
            jsonrpc: "2.0".to_string(),
            method: "list_windows".to_string(),
            params: vec![],
            id: Value::Number(1.into()),
        };
        let json = serde_json::to_string(&req).unwrap();
        assert!(json.contains(r#""method":"list_windows""#));
        assert!(json.contains(r#""id":1"#));
    }

    #[test]
    fn test_response_serialization() {
        let resp = Response {
            jsonrpc: "2.0".to_string(),
            result: Value::Array(vec![]),
            id: Value::Number(1.into()),
        };
        let json = serde_json::to_string(&resp).unwrap();
        assert!(json.contains(r#""result":[]"#));
    }

    #[test]
    fn test_window_info_serialization() {
        let win = WindowInfo {
            id: 42,
            title: "Test Window".to_string(),
            app_id: "test-app".to_string(),
            x: 100,
            y: 200,
            width: 800,
            height: 600,
            maximized: false,
            fullscreen: false,
            focused: true,
        };
        let json = serde_json::to_string(&win).unwrap();
        assert!(json.contains(r#""id":42"#));
        assert!(json.contains(r#""title":"Test Window""#));
        assert!(json.contains(r#""focused":true"#));
    }
}
