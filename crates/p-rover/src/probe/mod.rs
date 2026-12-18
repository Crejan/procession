//! The probes (`p-rover probe <name> --arm`): the guards every probe
//! evaluates before it touches anything, and the refusal that follows from
//! them, from a limit or from a missing `--arm`; the ledger a probe that runs
//! writes ([`session`]), and the verbs that read and restore it ([`store`]).

pub mod jitter;
pub mod nic_sweep;
pub mod session;
pub mod signals;
pub mod store;
// The load needs Linux's packet sockets; elsewhere the same names refuse (the way p-roc's `imp` modules do).
#[cfg(target_os = "linux")]
pub mod sweep_load;
#[cfg(not(target_os = "linux"))]
#[path = "sweep_load_other.rs"]
pub mod sweep_load;

use std::path::Path;
use std::time::Duration;

use globset::{Glob, GlobSet, GlobSetBuilder};
use p_roc::fieldbus::{self, Evidence};
use p_roc::{CpuSet, Policy, Unreadable};
use serde::Serialize;

use crate::env::Env;
use crate::error::Error;
use crate::observe::{self, cmdline};
use crate::report::Report;

/// The longest `max_duration` a probe's configuration may name: a value above it is refused with the
/// reason, so a run's deadline (`max_duration` plus the cap grace) is a time that exists.
pub const LONGEST_MAX_DURATION: Duration = Duration::from_secs(24 * 3600);

/// What one guard checked and what it found. A guard refuses when it matched
/// something or could not read a source it needs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Guard {
    /// Its name.
    pub guard: &'static str,
    /// What it looked at.
    pub checked: Vec<String>,
    /// What it found.
    pub matched: Vec<String>,
    /// What it could not read.
    pub unreadable: Vec<String>,
}

impl Guard {
    fn new(guard: &'static str) -> Self {
        Self { guard, checked: Vec::new(), matched: Vec::new(), unreadable: Vec::new() }
    }

    fn unread(&mut self, u: impl IntoIterator<Item = Unreadable>) {
        self.unreadable.extend(u.into_iter().map(|u| format!("{}: {}", u.source, u.reason)));
    }

    /// Whether this guard stops the probe.
    #[must_use]
    pub fn refuses(&self) -> bool {
        !self.matched.is_empty() || !self.unreadable.is_empty()
    }
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Record<'a> {
    Guard {
        #[serde(flatten)]
        guard: &'a Guard,
        refuses: bool,
    },
    Refusal {
        reasons: &'a [String],
    },
}

/// The live isolated set against the declared one; none declared refuses.
fn isolation(env: &Env, live: &CpuSet) -> Guard {
    let mut g = Guard::new("isolation");
    g.checked.push(format!("live isolated set: {live}"));
    let declared = cmdline::declared(env);
    match declared.cmdline.as_ref().map(cmdline::declared_isolation) {
        None => g.matched.push("no declared command line".into()),
        Some(Err(e)) => g.unreadable.push(format!("declared isolated set: {e}")),
        Some(Ok(d)) => {
            let source = serde_json::to_value(declared.source).unwrap_or_default();
            g.checked.push(format!("declared isolated set ({}): {d}", source.as_str().unwrap_or("?")));
            if d.is_empty() {
                g.matched.push("the declared command line isolates no CPU".into());
            } else if d != *live {
                g.matched.push(format!("live {live} differs from declared {d}"));
            }
        }
    }
    g
}

/// A userspace FIFO, RR or DEADLINE thread allowed onto a target CPU.
/// DEADLINE threads have no RT priority and count whatever it is.
fn rt_threads(env: &Env, targets: &CpuSet) -> Guard {
    let mut g = Guard::new("rt-threads");
    g.checked.push(format!("userspace FIFO/RR threads with priority > 0 and DEADLINE threads allowed onto {targets}"));
    match p_roc::task::rt_threads(&env.root) {
        Ok(scan) => {
            g.unread(scan.unreadable);
            for t in scan.items.iter().filter(|t| !t.kthread) {
                let counts = t.policy == Policy::Deadline || t.rt_priority > 0;
                let on = t.cpus.intersection(targets);
                if counts && !on.is_empty() {
                    g.matched.push(format!(
                        "tid {} ({}) {} {} allowed on {}",
                        t.tid,
                        t.comm,
                        t.policy.short(),
                        t.rt_priority,
                        t.cpus
                    ));
                }
            }
        }
        Err(e) => g.unread([Unreadable::new(env.root.proc.display().to_string(), &e)]),
    }
    g
}

fn fieldbus_globs(env: &Env) -> Result<GlobSet, Error> {
    let mut b = GlobSetBuilder::new();
    for p in &env.config.fieldbus_interfaces {
        let glob = Glob::new(p)
            .map_err(|e| Error::Config { path: "fieldbus_interfaces".into(), detail: format!("{p:?}: {e}") })?;
        b.add(glob);
    }
    b.build().map_err(|e| Error::Config { path: "fieldbus_interfaces".into(), detail: e.to_string() })
}

/// Evidence that a fieldbus master runs.
fn fieldbus_master(env: &Env) -> Result<Guard, Error> {
    let mut g = Guard::new("fieldbus-master");
    let globs = fieldbus_globs(env)?;
    let configured = &env.config.fieldbus_interfaces;
    g.checked.push(format!(
        "packet sockets with ethertype {} or on an interface matching {configured:?}",
        fieldbus::ETHERTYPES.map(|t| format!("0x{t:04x}")).join(", ")
    ));
    g.checked.push(format!("network devices bound to {}", p_roc::pci::BYPASS_DRIVERS.join(", ")));
    g.checked.push(format!("modules {}", fieldbus::MASTER_MODULES.join(", ")));
    let scan = fieldbus::evidence(&env.root, |n| globs.is_match(n), !configured.is_empty())?;
    g.unread(scan.unreadable);
    g.matched.extend(scan.items.iter().map(|e| match e {
        Evidence::EthertypeSocket { inode, ethertype } => {
            format!("packet socket {inode} on ethertype 0x{ethertype:04x}")
        }
        Evidence::InterfaceSocket { inode, iface: Some(n), .. } => format!("packet socket {inode} on {n}"),
        Evidence::InterfaceSocket { inode, .. } => format!("packet socket {inode} on every interface"),
        Evidence::BypassNic { address, driver } => format!("{address} bound to {driver}"),
        Evidence::Module { name } => format!("module {name}"),
    }));
    Ok(g)
}

/// The comm of every process.
fn comms(proc: &Path) -> Result<Vec<(i32, String)>, std::io::Error> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(proc)?.filter_map(Result::ok) {
        let Ok(pid) = p_roc::text::entry_name(&e).parse::<i32>() else { continue };
        // A process that is gone is skipped.
        if let Ok(c) = p_roc::text::read_to_string(e.path().join("comm")) {
            out.push((pid, c.trim_end_matches('\n').to_string()));
        }
    }
    out.sort();
    Ok(out)
}

/// The site hooks: `guard_processes` and `guard_paths`.
fn site(env: &Env) -> Result<Guard, Error> {
    let mut g = Guard::new("site");
    let res = env.config.guard_processes().map_err(|d| Error::Config { path: "[probe]".into(), detail: d })?;
    if !res.is_empty() {
        g.checked.push(format!("process comms against {:?}", env.config.probe.guard_processes));
        match comms(&env.root.proc) {
            Ok(list) => {
                for (pid, comm) in list {
                    if let Some(re) = res.iter().find(|re| re.is_match(&comm)) {
                        g.matched.push(format!("pid {pid} ({comm}) matches {:?}", re.as_str()));
                    }
                }
            }
            Err(e) => g.unread([Unreadable::new(env.root.proc.display().to_string(), &e)]),
        }
    }
    for p in &env.config.probe.guard_paths {
        g.checked.push(format!("path {}", p.display()));
        match p.try_exists() {
            Ok(true) => g.matched.push(format!("{} exists", p.display())),
            Ok(false) => {}
            Err(e) => g.unread([Unreadable::new(p.display().to_string(), &e)]),
        }
    }
    if g.checked.is_empty() {
        g.checked.push("no guard_processes and no guard_paths configured".into());
    }
    Ok(g)
}

fn is_root() -> bool {
    // SAFETY: geteuid has no preconditions.
    unsafe { libc::geteuid() == 0 }
}

/// Another probe holds the lock. Read only: a shared lock is tried and let go at once, and
/// nothing is created, so a probe that is not armed leaves the ledger directory as it was.
fn lock(env: &Env) -> Guard {
    let path = env.config.probe.ledger_dir.join("lock");
    let mut g = Guard::new("lock");
    g.checked.push("no other probe holds the flock on the lock file of the ledger directory".into());
    match std::fs::File::open(&path) {
        Ok(f) => {
            // SAFETY: `flock` on a descriptor this function owns, with constant flags.
            let rc = unsafe { libc::flock(std::os::fd::AsRawFd::as_raw_fd(&f), libc::LOCK_SH | libc::LOCK_NB) };
            if rc != 0 {
                let e = std::io::Error::last_os_error();
                if e.kind() == std::io::ErrorKind::WouldBlock {
                    g.matched.push(format!("{} is held by another probe", path.display()));
                } else {
                    g.unread([Unreadable::new(path.display().to_string(), &e)]);
                }
            }
        }
        // No lock file: no probe has run, nobody holds it.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        // The lock is closed to every account but root's (mode 0600): another account cannot
        // tell, which is not a fault of the host.
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && !is_root() => g.unreadable.push(format!(
            "{}: cannot tell whether another probe holds it, the lock file is closed to this account (run as root)",
            path.display()
        )),
        Err(e) => g.unread([Unreadable::new(path.display().to_string(), &e)]),
    }
    g
}

/// Every guard, against `targets`.
///
/// # Errors
/// When the configuration holds an invalid glob or regex.
pub fn guards(env: &Env, live_isolated: &CpuSet, targets: &CpuSet) -> Result<Vec<Guard>, Error> {
    Ok(vec![isolation(env, live_isolated), rt_threads(env, targets), fieldbus_master(env)?, site(env)?, lock(env)])
}

/// Pushes one record per guard; the reasons the guards that refuse give.
fn push_guards(report: &mut Report, guards: &[Guard]) -> Vec<String> {
    let mut reasons = Vec::new();
    for g in guards {
        report.push(&Record::Guard { guard: g, refuses: g.refuses() });
        if g.refuses() {
            reasons.push(format!("guard {}", g.guard));
        }
    }
    reasons
}

/// Ends a probe's report with its refusal: `reasons` are the limits, the guards and a missing
/// `--arm`. Nothing has been touched.
fn conclude(env: &Env, mut report: Report, reasons: &[String]) -> Report {
    report.push(&Record::Refusal { reasons });
    report.refused = true;
    observe::finish(env, &mut report);
    report
}
