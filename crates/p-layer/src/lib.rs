//! p-layer: the read-only daemon of `player`. It serves the host, threads, IRQs and kernel views as
//! JSON over HTTP and a WebSocket on a Unix socket. What is and is not built: `README.md`.

pub mod config;
pub mod server;
pub mod view;
pub mod ws;
