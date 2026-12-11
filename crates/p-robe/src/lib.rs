//! `probe`'s library: a host's diagnostics as a fixed table of rated verbs, the
//! dispatcher that runs them, and the service that offers them to agents. The
//! binary (`main.rs`) is thin: it reads the command line and calls these.
//! What both parts do is in `SPEC.md`.
//!
//! The HTTP transport that carries [`mcp::Mcp`] is `p_act::service::http`'s,
//! re-exported in [`http`].

pub use p_act::service::answer;
pub mod audit;
pub use p_act::service::certificate;
pub use p_act::service::clock;
pub mod config;
pub mod dispatch;
pub mod http;
pub use p_act::service::record as json;
pub mod kit;
pub mod lock;
pub mod mcp;
pub mod outcome;
pub use p_act::service::pledge;
pub mod prover;
pub mod rate;
pub mod rules;
pub mod runner;
pub mod serve;
pub mod service;
#[cfg(test)]
mod service_tests;
pub mod setup;
pub use p_act::service::store;
pub mod table;
#[cfg(test)]
mod testdir;
#[cfg(test)]
mod testguard;
#[cfg(feature = "test-verbs")]
pub mod testverbs;
pub use p_act::service::text_rule;
