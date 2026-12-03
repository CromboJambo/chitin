//! chitin-core: Minimal Wayland compositor core.
//!
//! Protocol server, surface management, event loop.
//! Implementation follows specs/subspecs/01-compositor-core.md.

mod compositor;
mod control;
mod control_endpoint;
mod display;
mod gpu;
mod window;
mod xdg_shell;

pub use compositor::{ChitinState, CompositorSetup, run, setup};
pub use control_endpoint::ControlEndpoint;
pub use control::{close_window, focus_window, get_logs, inject_input, list_windows, restart_shell, screenshot, set_output_config};
pub use display::{DisplayBackend, DisplayError};
pub use gpu::{GpuContext, Renderer, SurfaceFrame, GpuError};
pub use window::{Point, Size, WindowId, WindowManager};

pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_is_semver() {
        let v = version();
        assert!(v.contains('.'), "version should be semver: {v}");
    }
}
