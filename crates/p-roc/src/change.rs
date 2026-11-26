//! `Change`: what a tool does to a thread or an IRQ, carrying the value it
//! replaces so it can be checked before it is applied and reverted after.
//! The on-disk record of applied changes is [`crate::ledger`].

use std::io;

use serde::{Deserialize, Serialize};

use crate::cpuset::CpuSet;
use crate::sys::{self, Knobs};
use crate::task::Policy;

/// One change, with the value it replaces.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Change {
    /// `sched_setaffinity` of a thread.
    SetAffinity {
        /// The thread.
        tid: i32,
        /// The live value.
        from: CpuSet,
        /// The wanted value.
        to: CpuSet,
    },
    /// Scheduler policy and RT priority of a thread.
    SetPolicy {
        /// The thread.
        tid: i32,
        /// The live value.
        from: (Policy, u8),
        /// The wanted value.
        to: (Policy, u8),
    },
    /// Nice value of a thread.
    SetNice {
        /// The thread.
        tid: i32,
        /// The live value.
        from: i8,
        /// The wanted value.
        to: i8,
    },
    /// `smp_affinity_list` of an IRQ.
    SetIrqAffinity {
        /// The IRQ.
        irq: u32,
        /// The live value.
        from: CpuSet,
        /// The wanted value.
        to: CpuSet,
    },
    /// RT priority of an IRQ thread.
    SetIrqThreadPriority {
        /// The IRQ.
        irq: u32,
        /// The IRQ thread.
        tid: i32,
        /// The live value.
        from: u8,
        /// The wanted value.
        to: u8,
    },
}

impl Change {
    /// The change that undoes this one: `from` and `to` swapped.
    #[must_use]
    pub fn revert(&self) -> Change {
        match self.clone() {
            Self::SetAffinity { tid, from, to } => Self::SetAffinity { tid, from: to, to: from },
            Self::SetPolicy { tid, from, to } => Self::SetPolicy { tid, from: to, to: from },
            Self::SetNice { tid, from, to } => Self::SetNice { tid, from: to, to: from },
            Self::SetIrqAffinity { irq, from, to } => Self::SetIrqAffinity { irq, from: to, to: from },
            Self::SetIrqThreadPriority { irq, tid, from, to } => {
                Self::SetIrqThreadPriority { irq, tid, from: to, to: from }
            }
        }
    }

    /// The thread this change names, if it names one.
    #[must_use]
    pub fn tid(&self) -> Option<i32> {
        match self {
            Self::SetAffinity { tid, .. }
            | Self::SetPolicy { tid, .. }
            | Self::SetNice { tid, .. }
            | Self::SetIrqThreadPriority { tid, .. } => Some(*tid),
            Self::SetIrqAffinity { .. } => None,
        }
    }

    /// `from` in the text form of [`Change::live`].
    #[must_use]
    pub fn from_text(&self) -> String {
        match self {
            Self::SetAffinity { from, .. } | Self::SetIrqAffinity { from, .. } => from.to_string(),
            Self::SetPolicy { from, .. } => policy_text(*from),
            Self::SetNice { from, .. } => from.to_string(),
            Self::SetIrqThreadPriority { from, .. } => from.to_string(),
        }
    }

    /// The live value as text: a CPU list, `fifo 50`, a nice value, a priority.
    ///
    /// # Errors
    /// What the read returned; [`sys::is_gone`] holds when the thread or IRQ does not exist.
    pub fn live(&self, k: &mut dyn Knobs) -> io::Result<String> {
        Ok(match self {
            Self::SetAffinity { tid, .. } => k.affinity(*tid)?.to_string(),
            Self::SetPolicy { tid, .. } => policy_text(k.policy(*tid)?),
            Self::SetNice { tid, .. } => k.nice(*tid)?.to_string(),
            Self::SetIrqAffinity { irq, .. } => k.irq_affinity(*irq)?.to_string(),
            Self::SetIrqThreadPriority { tid, .. } => k.policy(*tid)?.1.to_string(),
        })
    }

    fn write(&self, k: &mut dyn Knobs) -> io::Result<()> {
        match self {
            Self::SetAffinity { tid, to, .. } => k.set_affinity(*tid, to),
            Self::SetPolicy { tid, to, .. } => k.set_policy(*tid, to.0, to.1),
            Self::SetNice { tid, to, .. } => k.set_nice(*tid, *to),
            Self::SetIrqAffinity { irq, to, .. } => k.set_irq_affinity(*irq, to),
            // The kernel runs an IRQ thread under SCHED_FIFO.
            Self::SetIrqThreadPriority { tid, to, .. } => k.set_policy(*tid, Policy::Fifo, *to),
        }
    }

    /// Applies the change while the live value is `from`; otherwise nothing is written.
    pub fn apply(&self, k: &mut dyn Knobs) -> Applied {
        match self.live(k) {
            Ok(live) if live == self.from_text() => self.apply_unchecked(k),
            Ok(live) => Applied::Skipped { live },
            Err(e) => Applied::failed(&e),
        }
    }

    /// Writes `to` whatever the live value is, and reads it back. For a caller that has compared
    /// the live value itself, against the read-back of an earlier apply.
    pub fn apply_unchecked(&self, k: &mut dyn Knobs) -> Applied {
        if let Err(e) = self.write(k) {
            return Applied::refused(&e);
        }
        match self.live(k) {
            Ok(read_back) => Applied::Done { read_back },
            Err(e) => Applied::failed(&e),
        }
    }

    /// For two changes of the same knob of the same subject: `from` of this one, `to` of `next`.
    #[must_use]
    pub fn then(&self, next: &Change) -> Option<Change> {
        match (self.clone(), next.clone()) {
            (Self::SetAffinity { tid, from, .. }, Self::SetAffinity { tid: t, to, .. }) if tid == t => {
                Some(Self::SetAffinity { tid, from, to })
            }
            (Self::SetPolicy { tid, from, .. }, Self::SetPolicy { tid: t, to, .. }) if tid == t => {
                Some(Self::SetPolicy { tid, from, to })
            }
            (Self::SetNice { tid, from, .. }, Self::SetNice { tid: t, to, .. }) if tid == t => {
                Some(Self::SetNice { tid, from, to })
            }
            (Self::SetIrqAffinity { irq, from, .. }, Self::SetIrqAffinity { irq: i, to, .. }) if irq == i => {
                Some(Self::SetIrqAffinity { irq, from, to })
            }
            (
                Self::SetIrqThreadPriority { irq, tid, from, .. },
                Self::SetIrqThreadPriority { irq: i, tid: t, to, .. },
            ) if irq == i && tid == t => Some(Self::SetIrqThreadPriority { irq, tid, from, to }),
            _ => None,
        }
    }

    /// What writing this knob does beyond the value, which writing the old value back does not undo.
    #[must_use]
    pub fn side_effect(&self) -> Option<&'static str> {
        match self {
            Self::SetIrqAffinity { .. } => {
                Some("the kernel picks the effective CPU inside the mask; it may differ from the one before")
            }
            _ => None,
        }
    }
}

fn policy_text((policy, priority): (Policy, u8)) -> String {
    format!("{} {priority}", policy.short())
}

/// What [`Change::apply`] did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum Applied {
    /// Written. `read_back` is the value read after the write, in the text form of
    /// [`Change::live`]; where the system cut the value down it differs from `to`, and a later
    /// check compares against it.
    Done {
        /// The value read after the write.
        read_back: String,
    },
    /// Not written: the live value was not `from`.
    Skipped {
        /// The live value.
        live: String,
    },
    /// Not written: the thread or IRQ does not exist.
    Gone,
    /// Not written: the write itself failed, the value is as it was.
    Refused {
        /// The OS error, as in [`Applied::Failed`].
        errno: i32,
    },
    /// A read failed: the one before the write, so nothing was written, or the read-back after
    /// it, so the value may have changed.
    Failed {
        /// The OS error; without one, the nearest (`ENOSYS` for unsupported, else `EIO`).
        errno: i32,
    },
}

impl Applied {
    pub(crate) fn failed(e: &io::Error) -> Self {
        if sys::is_gone(e) { Self::Gone } else { Self::Failed { errno: errno(e) } }
    }

    fn refused(e: &io::Error) -> Self {
        if sys::is_gone(e) { Self::Gone } else { Self::Refused { errno: errno(e) } }
    }
}

fn errno(e: &io::Error) -> i32 {
    let nearest = if e.kind() == io::ErrorKind::Unsupported { libc::ENOSYS } else { libc::EIO };
    e.raw_os_error().unwrap_or(nearest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sys::{FakeIrq, FakeKnobs, FakeTask};

    fn set(s: &str) -> CpuSet {
        s.parse().unwrap()
    }

    #[test]
    fn a_change_is_written_only_while_the_live_value_is_its_from() {
        let mut k = FakeKnobs::default();
        k.tasks.insert(7, FakeTask::new(100, set("0-3")));
        k.irqs.insert(30, FakeIrq { affinity: set("0-3"), managed: true });
        let c = Change::SetAffinity { tid: 7, from: set("0-3"), to: set("2-3") };

        assert_eq!(c.apply(&mut k), Applied::Done { read_back: "2-3".into() });
        // The same change again: the value has moved, nothing is written.
        let writes = k.log.len();
        assert_eq!(c.apply(&mut k), Applied::Skipped { live: "2-3".into() });
        assert_eq!(k.log.len(), writes);
        assert_eq!(c.revert().apply(&mut k), Applied::Done { read_back: "0-3".into() });

        let managed = Change::SetIrqAffinity { irq: 30, from: set("0-3"), to: set("2") };
        assert_eq!(managed.apply(&mut k), Applied::Refused { errno: libc::EIO });
        k.tasks.clear();
        assert_eq!(c.apply(&mut k), Applied::Gone);
    }

    #[test]
    fn a_refused_write_leaves_the_value_and_a_failed_read_back_is_not_a_refusal() {
        let mut k = FakeKnobs::default();
        k.tasks.insert(7, FakeTask { cgroup: Some(set("0-1")), ..FakeTask::new(100, set("0-1")) });
        let refused = Change::SetAffinity { tid: 7, from: set("0-1"), to: set("2-3") };
        assert_eq!(refused.apply(&mut k), Applied::Refused { errno: libc::EINVAL });
        assert_eq!(k.tasks[&7].affinity, set("0-1"));

        let taken = Change::SetAffinity { tid: 7, from: set("0-1"), to: set("1") };
        k.reads_fail = Some(libc::EIO);
        assert_eq!(taken.apply_unchecked(&mut k), Applied::Failed { errno: libc::EIO });
        assert_eq!(k.tasks[&7].affinity, set("1"));
    }

    #[test]
    fn the_read_back_is_what_the_system_took_not_what_was_asked() {
        let mut k = FakeKnobs::default();
        k.tasks.insert(7, FakeTask { cgroup: Some(set("0-3")), ..FakeTask::new(100, set("0-1")) });
        let c = Change::SetAffinity { tid: 7, from: set("0-1"), to: set("2-5") };
        assert_eq!(c.apply(&mut k), Applied::Done { read_back: "2-3".into() });
    }

    #[test]
    fn a_change_survives_its_json_form() {
        for c in [
            Change::SetPolicy { tid: 1, from: (Policy::Other, 0), to: (Policy::Fifo, 50) },
            Change::SetIrqAffinity { irq: 30, from: set("0-3"), to: set("") },
            Change::SetNice { tid: 1, from: -5, to: 0 },
        ] {
            assert_eq!(serde_json::from_str::<Change>(&serde_json::to_string(&c).unwrap()).unwrap(), c);
        }
    }

    #[test]
    fn revert_swaps_and_round_trips() {
        let c = Change::SetAffinity { tid: 7, from: "0-3".parse().unwrap(), to: "2-3".parse().unwrap() };
        let r = c.revert();
        assert_eq!(r, Change::SetAffinity { tid: 7, from: "2-3".parse().unwrap(), to: "0-3".parse().unwrap() });
        assert_eq!(r.revert(), c);
    }

    #[test]
    fn serializes_tagged() {
        let c = Change::SetPolicy { tid: 1, from: (Policy::Other, 0), to: (Policy::Fifo, 50) };
        assert_eq!(
            serde_json::to_string(&c).unwrap(),
            r#"{"kind":"set_policy","tid":1,"from":["other",0],"to":["fifo",50]}"#
        );
    }
}
