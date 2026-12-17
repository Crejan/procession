//! p-layer: the daemon of `player`. It serves the host, threads, IRQs and kernel views as pages and as JSON over
//! HTTP, and live over a WebSocket, on a Unix socket; on its change socket it changes a person's own thread
//! (`POST /act`), and on the same socket the unit acts and the undo of an approved call. Also the client the CLI and the service go through. What is and is not built: `README.md`.

pub mod act;
pub mod authz;
pub mod changes;
pub mod client;
pub mod config;
pub mod engine;
pub mod fdpass;
#[cfg(test)]
mod guard;
pub mod manage;
pub mod pages;
pub mod person;
pub mod server;
#[cfg(feature = "service")]
pub mod service;
pub mod table;
pub mod tui;
pub mod ui;
pub mod unitfile;
pub mod units;
pub mod view;
#[cfg(feature = "web")]
pub mod web;
pub mod workspaces;
pub mod ws;
