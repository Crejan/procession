//! The hang guard of this crate's tests: the unit tests have it as a module, the tests under `tests/` by its path.

/// The one ceiling on a wait for what must come. It only turns a wait that never ends into a failure that names what
/// was waited for; no verdict depends on its size.
pub const HANG_GUARD: std::time::Duration = std::time::Duration::from_secs(120);
