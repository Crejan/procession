//! The library behind p-reserve.
//!
//! Every rule a front end shows or acts on lives here once: what a run's
//! outcome is called, how old a backup may get before it is overdue or stale,
//! and which source last succeeded to which target. The CLI, the daemon and
//! the GUI read these; none of them derives its own.
//!
//! The repository itself is behind [`engine::Engine`]. The read-only engine
//! is built behind the feature `engine-rustic`; see
//! `crates/p-reserve/SPEC.md`, "Order of work".

pub mod books;
pub mod dump;
pub mod engine;
pub mod freshness;
#[cfg(any(test, feature = "testing"))]
pub mod guard;
pub mod health;
pub mod instance;
pub mod leave_out;
pub mod ledger;
pub mod lock;
pub mod maintenance;
pub mod marker;
pub mod outcome;
pub mod platform;
pub mod register;
pub mod relay;
#[cfg(feature = "engine-rustic")]
pub mod rustic;
pub mod schedule;
#[cfg(feature = "engine-rustic")]
pub mod sftp;
pub mod snapshot;
#[cfg(all(feature = "engine-rustic", any(test, feature = "testing")))]
pub mod testing;
pub mod text;
pub mod textfile;
#[cfg(test)]
mod umask;
pub mod verify;
pub mod zfs;

pub use freshness::{Freshness, Thresholds};
pub use ledger::{Cause, Entry, Ledger, Pair, Run};
pub use outcome::{Level, Outcome};
