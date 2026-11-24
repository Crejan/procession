//! p-layer: the read-only daemon of `player`. It serves the host, threads, IRQs and kernel views as
//! pages and as JSON over HTTP, and live over a WebSocket, on a Unix socket. What is and is not built:
//! `README.md`.

pub mod client;
pub mod config;
pub mod server;
#[cfg(feature = "service")]
pub mod service;
pub mod ui;
pub mod view;
pub mod ws;
