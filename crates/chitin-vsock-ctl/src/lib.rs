//! `chitin-vsock-ctl` — JSON-RPC control endpoint for the chitin compositor.
//!
//! Provides a transport-agnostic JSON-RPC 2.0 server that exposes compositor
//! control operations (window management, screenshots, logs, output config) to
//! external clients. Designed for use with unkernel's AF_VSOCK bridge but also
//! works over Unix sockets for local development.
//!
//! # Architecture
//!
//! ```text
//! Web Console / unkernel guest
//!         │
//!         │  JSON-RPC 2.0 (newline-delimited)
//!         ▼
//!   ┌─────────────────┐
//!   │ ControlServer   │  ← Unix socket (dev) or vsock/TCP (prod)
//!   │ (server.rs)     │
//!   └────────┬────────┘
//!            │ dispatch_request()
//!            ▼
//!   ┌─────────────────┐
//!   │ ControlHandler  │  ← Implemented by chitin-core compositor
//!   │ (trait)         │
//!   └─────────────────┘
//! ```
//!
//! # Usage
//!
//! ```rust,ignore
//! use std::sync::Arc;
//! use tokio::sync::Mutex;
//! use chitin_vsock_ctl::{ControlServer, ControlHandler};
//!
//! struct MyCompositor { /* ... */ }
//!
//! impl ControlHandler for MyCompositor {
//!     fn list_windows(&self) -> Vec<chitin_vsock_ctl::WindowInfo> { vec![] }
//!     fn focus_window(&self, id: u64) -> Result<(), chitin_vsock_ctl::RpcError> { Ok(()) }
//!     fn close_window(&self, id: u64) -> Result<(), chitin_vsock_ctl::RpcError> { Ok(()) }
//!     fn get_logs(&self, lines: usize) -> Vec<chitin_vsock_ctl::LogEntry> { vec![] }
//!     fn screenshot(&self) -> Result<chitin_vsock_ctl::Screenshot, chitin_vsock_ctl::RpcError> {
//!         Err(chitin_vsock_ctl::RpcError::internal("not implemented"))
//!     }
//!     fn set_output_config(&self, c: chitin_vsock_ctl::OutputConfig) -> Result<(), chitin_vsock_ctl::RpcError> { Ok(()) }
//!     fn restart_shell(&self) -> Result<(), chitin_vsock_ctl::RpcError> { Ok(()) }
//!     fn inject_input(&self, e: chitin_vsock_ctl::InputEvent) -> Result<(), chitin_vsock_ctl::RpcError> { Ok(()) }
//! }
//!
//! #[tokio::main]
//! async fn main() {
//!     let compositor = MyCompositor { /* ... */ };
//!     let server = ControlServer::with_default_path(Arc::new(Mutex::new(compositor)));
//!     server.serve().await.unwrap();
//! }
//! ```

pub mod handler;
pub mod protocol;
pub mod server;

// Re-export key types at crate root for convenience.
pub use handler::{ControlHandler, NoopHandler};
pub use protocol::{
    InputEvent, LogEntry, OutputConfig, Request, Response, RpcError, Screenshot, WindowInfo,
};
pub use server::{ControlServer, ControlServerError, DEFAULT_SOCKET_PATH};
