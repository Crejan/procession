//! Where interventions and watchdog events go besides stderr.

pub mod email;
pub mod prometheus;

use std::collections::BTreeMap;
use std::time::{Duration, SystemTime};

use crate::cpuset::CpuSet;
use crate::event::Event;

pub trait Notifier: Send {
    fn notify(&mut self, ev: &Event) -> anyhow::Result<()>;

    /// Whether `notify_throttle` applies to interventions and watchdog events.
    /// Notifiers addressed to people (email) are throttled; metrics see every event.
    fn throttled(&self) -> bool {
        true
    }

    /// Called once per scan, also when nothing happened: expiry, gauges.
    fn tick(&mut self, _now: SystemTime, _allowed: &CpuSet) -> anyhow::Result<()> {
        Ok(())
    }

    /// The staleness of each running canary, after every watchdog check; a CPU
    /// that is not in the map has no canary (any more).
    fn staleness(&mut self, _per_cpu: &BTreeMap<u32, Duration>) -> anyhow::Result<()> {
        Ok(())
    }

    /// Called once before the daemon exits.
    fn shutdown(&mut self) {}
}
