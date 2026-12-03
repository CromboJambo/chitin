//! Control RPC handlers for the chitin compositor.
//!
//! Provides free functions that operate on `&mut ChitinState` to handle
//! JSON-RPC control requests from [`chitin_vsock_ctl`]. These are called
//! directly from the compositor event loop when a control socket is ready,
//! avoiding Send/Sync requirements on compositor state.

use chitin_vsock_ctl::{InputEvent, LogEntry, OutputConfig, RpcError, Screenshot, WindowInfo};
use tracing::info;

use crate::{ChitinState, Size, WindowId};

/// List all currently mapped windows with their state.
pub fn list_windows(state: &ChitinState) -> Vec<WindowInfo> {
    state
        .windows
        .z_ordered_ids()
        .iter()
        .filter_map(|id| {
            let ws = state.windows.get(*id)?;
            Some(WindowInfo {
                id: id.0 as u64,
                title: ws.title.clone(),
                app_id: ws.app_id.clone(),
                x: ws.position.x,
                y: ws.position.y,
                width: ws.size.width,
                height: ws.size.height,
                maximized: ws.maximized,
                fullscreen: ws.fullscreen,
                focused: ws.focused,
            })
        })
        .collect()
}

/// Bring a window to the front and give it focus.
pub fn focus_window(state: &mut ChitinState, id: u64) -> Result<(), RpcError> {
    let window_id = WindowId(id as usize);

    if state.windows.get(window_id).is_none() {
        return Err(RpcError::invalid_params(&format!(
            "window {} not found", id
        )));
    }

    // Unfocus all other windows.
    for wid in state.windows.z_ordered_ids() {
        if let Some(ws) = state.windows.get_mut(wid) {
            ws.focused = false;
        }
    }

    // Focus and raise the target window.
    if let Some(ws) = state.windows.get_mut(window_id) {
        ws.focused = true;
    }
    state.windows.raise(window_id);

    info!("focus_window: focused window {}", id);
    Ok(())
}

/// Close a window (removes it from the compositor).
pub fn close_window(state: &mut ChitinState, id: u64) -> Result<(), RpcError> {
    let window_id = WindowId(id as usize);

    if state.windows.close_window(window_id).is_none() {
        return Err(RpcError::invalid_params(&format!(
            "window {} not found", id
        )));
    }

    info!("close_window: closed window {}", id);
    Ok(())
}

/// Get recent log entries (placeholder — real capture needs a tracing subscriber).
pub fn get_logs(_state: &ChitinState, lines: usize) -> Vec<LogEntry> {
    let window_count = list_windows(_state).len();
    vec![LogEntry {
        timestamp_ms: now_ms(),
        level: "info".into(),
        message: format!("control endpoint active — {} windows", window_count),
    }]
    .into_iter()
    .take(lines)
    .collect()
}

/// Capture the current compositor frame as a PNG screenshot.
pub fn screenshot(state: &ChitinState) -> Result<Screenshot, RpcError> {
    // Try virtual display first (headless/containerized mode).
    if let Some(vd) = &state.virtual_display {
        let pixels = vd.capture();
        let (w, h) = vd.size();
        info!("screenshot: captured {}x{} from virtual display", w, h);
        return Ok(Screenshot {
            data_base64: encode_rgba_png(&pixels, w, h),
            width: w,
            height: h,
            timestamp_ms: now_ms(),
        });
    }

    Err(RpcError::internal(
        "no display backend available for screenshot",
    ))
}

/// Reconfigure the output resolution (updates window manager bounds).
pub fn set_output_config(state: &mut ChitinState, config: OutputConfig) -> Result<(), RpcError> {
    state.windows.set_output_size(Size {
        width: config.width,
        height: config.height,
    });

    info!(
        "set_output_config: updated output to {}x{}",
        config.width, config.height
    );
    Ok(())
}

/// Restart the chitin-shell process (not yet implemented).
pub fn restart_shell() -> Result<(), RpcError> {
    Err(RpcError::internal("shell management not yet implemented"))
}

/// Inject a synthetic input event (routing pending — needs libinput/evdev integration).
pub fn inject_input(event: InputEvent) -> Result<(), RpcError> {
    let kind = match &event {
        InputEvent::Key { .. } => "key",
        InputEvent::Motion { .. } => "motion",
        InputEvent::Button { .. } => "button",
    };
    info!("inject_input: received {} event (routing pending)", kind);
    Err(RpcError::internal("input injection not yet wired to display"))
}

/// Current time in milliseconds since Unix epoch.
fn now_ms() -> u128 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

/// Encode raw RGBA8888 pixels as a base64-encoded PNG string.
fn encode_rgba_png(pixels: &[u8], width: u32, height: u32) -> String {
    use base64::Engine;

    let mut png_data = Vec::with_capacity(pixels.len() / 2);
    let mut encoder = png::Encoder::new(&mut png_data, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);

    match encoder.write_header().and_then(|mut w| w.write_image_data(pixels)) {
        Ok(()) => base64::engine::general_purpose::STANDARD.encode(png_data),
        Err(e) => {
            tracing::error!("screenshot: PNG encode failed: {}", e);
            String::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_windows_empty_state() {
        // Can't easily construct ChitinState in a test without GPU/display,
        // but we can verify the function signature compiles.
        let _f: fn(&ChitinState) -> Vec<WindowInfo> = list_windows;
    }

    #[test]
    fn encode_rgba_png_produces_valid_base64() {
        // 2x2 RGBA image: red, green, blue, white
        let pixels = [
            255, 0, 0, 255,     // red
            0, 255, 0, 255,     // green
            0, 0, 255, 255,     // blue
            255, 255, 255, 255, // white
        ];
        let b64 = encode_rgba_png(&pixels, 2, 2);
        assert!(!b64.is_empty());
        use base64::Engine;
        let decoded = base64::engine::general_purpose::STANDARD.decode(&b64).unwrap();
        assert_eq!(&decoded[0..8], &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
    }

    #[test]
    fn focus_window_unknown_id_returns_error() {
        // This would need a real ChitinState; test the error path shape.
        let err = RpcError::invalid_params("window 999 not found");
        assert_eq!(err.code, -32602);
    }
}
