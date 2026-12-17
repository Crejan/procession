//! What reaches the notifiers and the status file: an intervention of the affinity enforcement or
//! an event of the watchdog. Host strings in both were cleaned when the event was made.

use std::fmt;
use std::time::{Duration, SystemTime};

use p_roc::change::Change;
use serde::{Serialize, Serializer};

use crate::model::{Intervention, Policy};

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Event {
    Intervention(Intervention),
    Watchdog(WatchdogEvent),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum WatchdogKind {
    Starvation,
    Recovered,
    IrqFlood,
    Demoted,
    IrqMoved,
    Failed,
}

impl WatchdogKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Starvation => "starvation",
            Self::Recovered => "recovered",
            Self::IrqFlood => "irq-flood",
            Self::Demoted => "demoted",
            Self::IrqMoved => "irq-moved",
            Self::Failed => "failed",
        }
    }
}

impl fmt::Display for WatchdogKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Serialize for WatchdogKind {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

/// A thread that ran on the watched CPU in the last window.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Offender {
    pub tgid: i32,
    pub tid: i32,
    pub comm: String,
    /// `None` when the thread was gone before its owner could be read.
    pub uid: Option<u32>,
    pub user: String,
    /// Primary gid plus supplementary groups, for routing.
    pub gids: Vec<u32>,
    pub policy: Policy,
    pub priority: u8,
    pub cpu_percent: f64,
    pub exempt: bool,
    pub kernel: bool,
}

impl Offender {
    /// What `demote` may act on: an RT thread of a known, non-exempt user.
    pub fn is_user_rt(&self) -> bool {
        self.policy.is_rt() && !self.kernel && !self.exempt && self.uid.is_some()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct WatchdogEvent {
    pub host: String,
    #[serde(serialize_with = "time")]
    pub at: SystemTime,
    pub cpu: u32,
    pub kind: WatchdogKind,
    #[serde(serialize_with = "seconds")]
    pub staleness: Duration,
    /// Most runtime on `cpu` in the window first, RT threads before the others.
    pub offenders: Vec<Offender>,
    /// The action, with the value it replaced.
    pub change: Option<Change>,
    /// False in report mode; `Failed` implies true.
    pub enforced: bool,
}

impl WatchdogEvent {
    /// The thread the change acted on.
    pub fn subject(&self) -> Option<&Offender> {
        let tid = match self.change.as_ref()? {
            Change::SetPolicy { tid, .. } | Change::SetNice { tid, .. } | Change::SetAffinity { tid, .. } => *tid,
            Change::SetIrqAffinity { .. }
            | Change::SetIrqThreadPriority { .. }
            | Change::SetRing { .. }
            | Change::SetCoalesce { .. }
            | Change::SetLinkUp { .. } => {
                return self.offenders.first();
            }
        };
        self.offenders.iter().find(|o| o.tid == tid)
    }
}

/// The log line of a watchdog event.
#[must_use]
pub fn describe_watchdog(ev: &WatchdogEvent) -> String {
    let mut s = format!(
        "watchdog {}{} on CPU {} (canary stale {:.1}s)",
        ev.kind,
        if ev.enforced { "" } else { " (report)" },
        ev.cpu,
        ev.staleness.as_secs_f64()
    );
    if let Some(c) = &ev.change {
        s.push_str(&format!(": {}", describe_change(c)));
    }
    for o in ev.offenders.iter().take(3) {
        s.push_str(&format!(
            "; tid {} \"{}\" user {} {} prio {} {:.0}%{}{}",
            o.tid,
            o.comm,
            o.user,
            o.policy,
            o.priority,
            o.cpu_percent,
            if o.exempt { " exempt" } else { "" },
            if o.kernel { " kernel" } else { "" }
        ));
    }
    s
}

pub fn describe_change(c: &Change) -> String {
    match c {
        Change::SetPolicy { tid, from, to } => format!("tid {tid} {} {} -> {} nice 0", from.0, from.1, to.0),
        Change::SetIrqAffinity { irq, from, to } => format!("IRQ {irq} CPUs {from} -> {to}"),
        other => format!("{other:?}"),
    }
}

pub(crate) fn time<S: Serializer>(t: &SystemTime, s: S) -> Result<S::Ok, S::Error> {
    s.collect_str(&humantime::format_rfc3339_millis(*t))
}

pub(crate) fn seconds<S: Serializer>(d: &Duration, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_f64((d.as_secs_f64() * 1000.0).round() / 1000.0)
}
