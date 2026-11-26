//! p-layer: the read-only daemon of `player`. It serves the host, threads, IRQs and kernel views as
//! pages and as JSON over HTTP, and live over a WebSocket, on a Unix socket; and the client the CLI and the service
//! read those views through. What is and is not built: `README.md`.

pub mod act;
pub mod authz;
pub mod client;
pub mod config;
pub mod engine;
pub mod person;
pub mod server;
#[cfg(feature = "service")]
pub mod service;
pub mod table;
pub mod ui;
pub mod view;
pub mod ws;
