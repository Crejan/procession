//! p-usher: keeps unprivileged realtime threads off the housekeeping CPUs,
//! and watches those CPUs for starvation.
//!
//! The daemon loop lives in `main.rs`; everything it is built from is here so
//! it can be tested against fixture trees and fake clocks.

#[macro_use]
pub mod log;

pub mod accounts;
pub mod check;
pub mod config;
pub mod control;
pub mod cpuset;
pub mod decide;
pub mod engine;
pub mod event;
pub mod model;
pub mod notify;
pub mod procfs;
pub mod secret;
pub mod status;
pub mod sys;
pub mod text;
pub mod throttle;
pub mod watchdog;

pub use cpuset::CpuSet;
pub use event::{Event, Offender, WatchdogEvent, WatchdogKind};
pub use model::{Action, Intervention, Mode, Policy, ThreadInfo};
pub use notify::Notifier;
