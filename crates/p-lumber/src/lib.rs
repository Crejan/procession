//! p-lumber: a plumber for zero-copy IPC. The middleware sits behind [`transport::Transport`]; this build has no
//! implementation of it, so the subcommands that need one refuse. What stands without it: payload patterns
//! ([`pattern`]), arrival statistics ([`stat`]), the settings files ([`config`]) and the checks on the realtime
//! options ([`rt`]).

pub mod config;
pub mod error;
pub mod pattern;
pub mod rt;
pub mod stat;
pub mod transport;

pub use config::Config;
pub use error::Error;
pub use pattern::Pattern;
