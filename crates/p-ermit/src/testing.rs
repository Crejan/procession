//! The hang guard of this crate's tests and of its test helpers ([`crate::pty`]).

use std::time::Duration;

/// The ceiling of a wait for an event. It only turns a wait that would never end into a failure that names what was
/// waited for: no test passes or fails by how long it is.
pub const HANG_GUARD: Duration = Duration::from_secs(120);
