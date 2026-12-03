#![forbid(unsafe_code)]
//! p-lace: resources and who holds them. This crate so far is the core of SPEC section 3: the records, the operations
//! and who may do them, the events, behind a [`store::Store`]; the import; the configuration; the decisions of the
//! entrances (identity headers, local socket, tokens) as functions; and the pure side of a host (notice, gate, busy).
//! No transport, no persistence yet. What an adapter does with the register is `acts`; its processes are `adapters`.

pub mod acts;
pub mod adapters;
pub mod api;
pub mod cli;
pub mod client;
pub mod config;
pub mod error;
pub mod host;
pub mod hostcmd;
pub mod identity;
pub mod import;
pub mod links;
pub mod model;
pub mod ops;
pub mod server;
pub mod sqlite;
pub mod status;
pub mod store;
pub mod token;
pub mod tokenops;
pub mod ui;
pub mod validate;
pub mod views;

pub use error::{Code, Error, Refusal, Result};
pub use ops::{Core, Policy};
pub use sqlite::SqliteStore;
pub use store::{MemStore, Store, Tx};
