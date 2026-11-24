//! The watchdog's system edges: canary threads, the reads of owners and IRQ affinities, and the
//! writers of a demotion and an IRQ move.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use p_roc::Root;
use p_roc::change::Change;
use p_roc::task::Sample;

use super::{Actuator, Canaries, Lookup, Owner};
use crate::cpuset::CpuSet;
use crate::engine::SetError;
use crate::model::Policy;
use crate::sys;

struct Canary {
    /// Nanoseconds after `CanaryPool::base` of the last wake-up.
    stamp: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
}

/// One thread per CPU, pinned there, `SCHED_OTHER` at nice 0, stamping a monotonic time every
/// `interval`.
pub struct CanaryPool {
    interval: Duration,
    base: Instant,
    canaries: BTreeMap<u32, Canary>,
}

impl CanaryPool {
    pub fn new(interval: Duration) -> Self {
        Self { interval, base: Instant::now(), canaries: BTreeMap::new() }
    }

    fn since_base(base: Instant) -> u64 {
        u64::try_from(base.elapsed().as_nanos()).unwrap_or(u64::MAX)
    }
}

impl Canaries for CanaryPool {
    fn start(&mut self, cpu: u32) -> Result<()> {
        let stamp = Arc::new(AtomicU64::new(Self::since_base(self.base)));
        let stop = Arc::new(AtomicBool::new(false));
        let (ready, setup) = mpsc::sync_channel::<std::io::Result<()>>(1);
        let (base, interval) = (self.base, self.interval);
        let (s, halt) = (Arc::clone(&stamp), Arc::clone(&stop));
        thread::Builder::new().name(format!("p-usher-canary/{cpu}")).spawn(move || {
            // The class of the kernel threads it stands in for, not the daemon's SCHED_FIFO.
            let set = sys::set_normal(0)
                .and_then(|()| sys::set_nice(0, 0))
                .and_then(|()| sys::set_affinity(0, &[cpu].into_iter().collect()));
            let ok = set.is_ok();
            let _ = ready.send(set);
            if !ok {
                return;
            }
            while !halt.load(Ordering::Relaxed) {
                thread::sleep(interval);
                s.store(Self::since_base(base), Ordering::Relaxed);
            }
        })?;
        setup
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| anyhow!("the canary thread did not start"))?
            .with_context(|| format!("setting up the canary for CPU {cpu}"))?;
        self.canaries.insert(cpu, Canary { stamp, stop });
        Ok(())
    }

    fn stop(&mut self, cpu: u32) {
        if let Some(c) = self.canaries.remove(&cpu) {
            c.stop.store(true, Ordering::Relaxed);
        }
    }

    fn running(&self) -> CpuSet {
        self.canaries.keys().copied().collect()
    }

    fn stamps(&self) -> BTreeMap<u32, Instant> {
        self.canaries
            .iter()
            .map(|(cpu, c)| (*cpu, self.base + Duration::from_nanos(c.stamp.load(Ordering::Relaxed))))
            .collect()
    }
}

impl Drop for CanaryPool {
    fn drop(&mut self) {
        for c in self.canaries.values() {
            c.stop.store(true, Ordering::Relaxed);
        }
    }
}

/// Owners from `/proc/<tgid>/task/<tid>/status`, IRQ affinities from `/proc/irq/<n>/smp_affinity_list`.
pub struct SystemLookup {
    pub root: Root,
}

impl Lookup for SystemLookup {
    fn owner(&self, tgid: i32, tid: i32) -> Option<Owner> {
        let s = p_roc::task::read_status(&self.root, tgid, tid).ok()?;
        Some(Owner { uid: s.uid, gid: s.gid, groups: s.groups })
    }

    fn irq_affinity(&self, irq: u32) -> Option<CpuSet> {
        let path = self.root.proc.join("irq").join(irq.to_string()).join("smp_affinity_list");
        CpuSet::parse_list(&p_roc::text::read_to_string(path).ok()?).ok()
    }
}

/// `sched_setscheduler` plus `setpriority` for a demotion, `smp_affinity_list` for an IRQ move.
pub struct SystemActuator {
    pub root: Root,
}

impl Actuator for SystemActuator {
    fn apply(&mut self, change: &Change) -> Result<(), SetError> {
        match change {
            Change::SetPolicy { tid, to: (Policy::Other, _), .. } => {
                sys::set_normal(*tid)?;
                Ok(sys::set_nice(*tid, 0)?)
            }
            Change::SetIrqAffinity { irq, to, .. } => Ok(sys::set_irq_affinity(&self.root, *irq, to)?),
            other => Err(SetError::Failed(std::io::Error::other(format!("not a watchdog action: {other:?}")))),
        }
    }
}

/// `stat` of every thread; what cannot be read is left out.
pub fn sample(root: &Root) -> Vec<Sample> {
    p_roc::task::samples(root).map(|s| s.items).unwrap_or_default()
}
