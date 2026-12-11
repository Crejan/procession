//! What may be trusted on a Unix system, checked the same way by every program that asks: a settings file by its
//! owner and mode ([`settings`]), a socket's peer by its credentials ([`peer`]), and the characters that may be shown or
//! logged ([`text`], on any system). Also what a started program is given: its standard streams only ([`spawn`]).
//!
//! libc only by default (on macOS also `block2`, for [`xpc`]). The feature `toml` adds a reader for TOML settings files (`toml` 0.9 and `serde`).
//! Unix only: on another system the crate is empty.

/// A JSON reader that refuses a repeated key at every depth.
#[cfg(feature = "json")]
pub mod json;
#[cfg(unix)]
pub mod peer;
/// Probe strings and `assert_clean` for the tests of programs that show text from elsewhere.
#[cfg(feature = "test-support")]
pub mod probe;
/// A pseudo-terminal for tests: spawn a program on a pty, type into it, wait for what it shows.
#[cfg(all(feature = "test-support", unix))]
pub mod pty;
#[cfg(unix)]
pub mod settings;
/// A bound Unix socket given to a group, checked on a last look.
#[cfg(unix)]
pub mod socket;
/// A program started with its standard streams and no other descriptor of this process.
#[cfg(unix)]
pub mod spawn;
/// The hang guard of this crate's tests and of its test helpers.
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
pub mod text;
/// libxpc for macOS: a client of a Mach service, a listener, and the events and peers both talk about.
#[cfg(unix)]
pub mod xpc;
