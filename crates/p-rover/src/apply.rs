//! `apply <report.json>` and `revert <revert-file>`: the changes a report's
//! findings recommend, written through a ledger that is the revert file.
//!
//! Each `Change` carries the value it replaces; `apply` checks it against the
//! live value and skips (and reports) one that has moved since the report. A change is also
//! skipped when it is not about its finding's subject, when its thread is not the one the report
//! saw (another start time) or when its `from` could not be written back. A report of another
//! host, or started before this boot, is refused whole. A
//! thread is never left in a state p-usher counts as a violation (a FIFO or RR thread whose
//! affinity meets housekeeping), judged on the state after the change. The ledger is
//! written before each knob changes, so a probe's `probe status` and
//! `probe restore` see it too; `revert` is the restore of that one ledger.

use std::path::{Path, PathBuf};

use p_roc::change::{Applied, Change};
use p_roc::cpus::{self, Isolation};
use p_roc::host;
use p_roc::ledger::{Ledger, LedgerError, Lock};
use p_roc::sys::Knobs;
use p_roc::usher;
use p_roc::{CpuSet, Error as RocError, Policy};
use serde::{Deserialize, Serialize};

use crate::env::Env;
use crate::error::Error;
use crate::observe;
use crate::probe::session::{self, Hands};
use crate::probe::store::{self, KEPT_TOOL, Which};
use crate::report::{Cost, Finding, Metric, Mode, Report, SCHEMA_VERSION, Severity, Subject, rfc3339};

/// A report file is read to at most this size.
const MAX_REPORT: u64 = 64 << 20;

/// Arguments of `apply`.
#[derive(Clone, Debug)]
pub struct Args {
    /// The report to read the changes from.
    pub report: PathBuf,
    /// Only the findings with these ids; empty: every finding that carries changes.
    pub only: Vec<String>,
    /// Check and say what would be written; write nothing.
    pub dry_run: bool,
}

/// The part of a report `apply` reads.
#[derive(Deserialize)]
struct Input {
    schema_version: u32,
    subcommand: String,
    host: String,
    started_at: String,
    findings: Vec<InFinding>,
}

#[derive(Deserialize)]
struct InFinding {
    id: String,
    subject: InSubject,
    #[serde(default)]
    changes: Vec<Change>,
}

/// What a finding is about, as far as `apply` compares it with its changes.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum InSubject {
    Thread {
        tid: i32,
        #[serde(default)]
        start_time: Option<u64>,
    },
    Irq {
        irq: u32,
        #[serde(default)]
        thread: Option<InIrqThread>,
    },
    Interface {
        name: String,
    },
    Host,
}

#[derive(Deserialize)]
struct InIrqThread {
    tid: i32,
    start_time: u64,
}

/// What became of one change.
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum Outcome {
    /// Written; `after` is the value read back.
    Applied,
    /// Dry run: it would be written.
    WouldApply,
    /// Not written, with the reason.
    Skipped,
    /// The ledger could not be written around this change: the value may have changed. The
    /// revert file restores it.
    Unsure,
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Record<'a> {
    Source {
        report: String,
        subcommand: &'a str,
        dry_run: bool,
        allowed_cpus: &'a CpuSet,
        /// False when the allowed set is empty: p-usher evaluates no thread then, so the
        /// housekeeping rule skips nothing.
        housekeeping_rule: bool,
    },
    Change {
        finding: &'a str,
        change: &'a Change,
        outcome: Outcome,
        before: Option<String>,
        after: Option<String>,
        reason: Option<String>,
    },
    BootWarning {
        finding: &'a str,
        irq: u32,
        reason: String,
    },
    RevertFile {
        path: String,
        ledger: &'a str,
        command: String,
    },
}

/// The report file, read as a settings file is: a regular file, owned by root or the running
/// user, not writable by group or others; JSON without a repeated key.
fn read_report(path: &Path) -> Result<Input, Error> {
    let fail = |detail: String| Error::Config { path: path.display().to_string(), detail };
    let bytes = p_ermit::settings::read_checked(path, MAX_REPORT).map_err(|e| fail(e.to_string()))?;
    let value = p_ermit::json::parse_slice(&bytes).map_err(|e| fail(e.to_string()))?;
    let input: Input = serde_json::from_value(value).map_err(|e| fail(e.to_string()))?;
    if input.schema_version != SCHEMA_VERSION {
        return Err(fail(format!(
            "schema version {}, this program reads {SCHEMA_VERSION}: take a new report",
            input.schema_version
        )));
    }
    Ok(input)
}

/// A report is for this host and this boot: a thread id and a start time of another host or of an
/// earlier boot name other threads. Refused whole otherwise.
fn check_report(env: &Env, input: &Input) -> Result<(), Error> {
    if input.host != env.host {
        return Err(Error::Refused(format!(
            "the report is of host {:?}, this is {:?}: take a new report on this host",
            input.host, env.host
        )));
    }
    let boot = host::boot_time(&env.root).map_err(|e| {
        Error::Refused(format!("cannot tell when the host booted, so not whether the report is older: {e}"))
    })?;
    let booted = rfc3339(std::time::UNIX_EPOCH + std::time::Duration::from_secs(boot));
    // Both are `YYYY-MM-DDTHH:MM:SSZ`, which sorts as time does.
    if input.started_at.as_str() < booted.as_str() {
        return Err(Error::Refused(format!(
            "the report was started at {}, before this boot at {booted}: take a new report",
            input.started_at
        )));
    }
    Ok(())
}

/// Why `change` is not about its finding's subject, or not about the thread the report saw: a
/// change of a thread needs the finding's subject to be that thread with the start time the
/// observer read, and an IRQ thread's priority needs the thread to be named `irq/<irq>-...`.
fn not_the_subject(change: &Change, subject: &InSubject, k: &mut dyn Knobs) -> Option<String> {
    let same_thread = |tid: i32, seen: Option<u64>, k: &mut dyn Knobs| -> Option<String> {
        let Some(seen) = seen else { return Some(format!("the report carries no start time for thread {tid}")) };
        match k.start_time(tid) {
            Ok(live) if live == seen => None,
            Ok(live) => {
                Some(format!("thread {tid} is not the one the report saw: it started at {live}, the report saw {seen}"))
            }
            Err(e) if p_roc::sys::is_gone(&e) => Some(format!("thread {tid} is gone")),
            Err(e) => Some(format!("the start time of thread {tid} cannot be read: {e}")),
        }
    };
    match (change, subject) {
        (
            Change::SetAffinity { tid, .. } | Change::SetPolicy { tid, .. } | Change::SetNice { tid, .. },
            InSubject::Thread { tid: of, start_time },
        ) if tid == of => same_thread(*tid, *start_time, k),
        (Change::SetIrqAffinity { irq, .. }, InSubject::Irq { irq: of, .. }) if irq == of => None,
        (Change::SetIrqThreadPriority { irq, tid, .. }, InSubject::Irq { irq: of, thread: Some(t) })
            if irq == of && *tid == t.tid =>
        {
            same_thread(*tid, Some(t.start_time), k).or_else(|| match k.comm(*tid) {
                Ok(comm) if comm.starts_with(&format!("irq/{irq}-")) => None,
                Ok(comm) => Some(format!("thread {tid} is {comm:?}, not a thread of IRQ {irq}")),
                Err(e) => Some(format!("the name of thread {tid} cannot be read: {e}")),
            })
        }
        (
            Change::SetRing { ifname, .. } | Change::SetCoalesce { ifname, .. } | Change::SetLinkUp { ifname, .. },
            InSubject::Interface { name },
        ) if ifname == name => None,
        _ => Some("the change is not about the subject of its finding".into()),
    }
}

/// Why the value `change` replaces could not be written back by the revert, so the change would
/// leave what it cannot undo.
fn cannot_write_back(change: &Change) -> Option<String> {
    match change {
        Change::SetPolicy { from: (p, prio), .. } => match p {
            Policy::Fifo | Policy::Rr if !(1..=99).contains(prio) => {
                Some(format!("the priority {prio} of a {} thread is outside 1 to 99", p.short()))
            }
            Policy::Other | Policy::Batch | Policy::Idle if *prio != 0 => {
                Some(format!("a {} thread has priority 0, not {prio}", p.short()))
            }
            Policy::Deadline | Policy::Unknown(_) => {
                Some(format!("the policy {} cannot be set by this program, so it cannot be put back", p.short()))
            }
            _ => None,
        },
        Change::SetNice { from, .. } if !(-20..=19).contains(from) => {
            Some(format!("the nice value {from} is outside -20 to 19"))
        }
        Change::SetAffinity { from, .. } | Change::SetIrqAffinity { from, .. } if from.is_empty() => {
            Some("an empty set of CPUs cannot be put back".into())
        }
        Change::SetIrqThreadPriority { from, .. } if !(1..=99).contains(from) => {
            Some(format!("the FIFO priority {from} is outside 1 to 99"))
        }
        Change::SetRing { from: (rx, tx), .. } if *rx == 0 || *tx == 0 => {
            Some(format!("a ring of rx {rx} tx {tx} has a size the driver does not take"))
        }
        _ => None,
    }
}

/// p-usher's allowed set: its status file, else `/etc/p-usher.toml` (under `env.etc`).
fn allowed(env: &Env) -> Result<usher::AllowedSet, Error> {
    let path = env.etc.join("p-usher.toml");
    usher::allowed_set(
        &env.root,
        || {
            p_ermit::settings::read_toml_optional::<usher::Keys>(&path)
                .map_err(|e| Error::Config { path: path.display().to_string(), detail: e.to_string() })
        },
        |e: RocError| Error::Roc(e),
    )
}

/// Why `change` must not be written whatever the live value is: p-usher's own violation rule
/// (a FIFO or RR thread whose affinity meets housekeeping `h`) judged on the thread's state after
/// the change. Every FIFO or RR thread counts as a candidate, p-usher's exemptions are not read.
/// IRQ and interface changes are outside the rule.
fn policy(change: &Change, h: &CpuSet, allowed: &CpuSet, k: &mut dyn Knobs) -> Option<String> {
    let would_violate = |cpus: &CpuSet, what: &str| {
        let on = cpus.intersection(h);
        (!on.is_empty()).then(|| format!("{what} {on}, outside p-usher's allowed set {allowed}"))
    };
    match change {
        // A thread whose policy cannot be read counts as a candidate, as does one whose affinity
        // cannot be read below.
        Change::SetAffinity { tid, to, .. } if k.policy(*tid).map_or(true, |(p, _)| is_rt(p)) => {
            would_violate(to, "moves a FIFO or RR thread onto")
        }
        Change::SetPolicy { tid, to, .. } if is_rt(to.0) => match k.affinity(*tid) {
            Ok(live) => would_violate(&live, "makes a thread FIFO or RR while its affinity holds"),
            Err(e) => Some(format!("the affinity of the thread cannot be read: {e}")),
        },
        _ => None,
    }
}

fn is_rt(p: Policy) -> bool {
    matches!(p, Policy::Fifo | Policy::Rr)
}

/// Where a static pinning will put an IRQ's affinity back at boot, for a change to `to`.
fn boot_warnings(env: &Env, irq: u32, to: &CpuSet) -> Vec<String> {
    let mut why = Vec::new();
    let (iso, _) = Isolation::read(&env.root);
    if !iso.irqaffinity.is_empty() && iso.irqaffinity != *to {
        why.push(format!("the command line holds irqaffinity={}, which the kernel applies at boot", iso.irqaffinity));
    }
    let names: Vec<String> = p_roc::irq::read_irqs(&env.root)
        .ok()
        .and_then(|s| s.items.into_iter().find(|i| i.irq == irq))
        .map(|i| i.actions)
        .unwrap_or_default();
    for e in env.config.irq_expectations().unwrap_or_default() {
        if e.cpus != *to && names.iter().any(|n| e.matches(n)) {
            why.push(format!("[irq] expected {:?} says {} and is the site's boot pinning", e.pattern, e.cpus));
        }
    }
    why
}

/// `apply`.
///
/// # Errors
/// [`Error::Config`] when the report cannot be read; [`Error::Refused`] when an `--only` names no
/// finding with changes, the lock is held, or the ledger cannot be written.
pub fn run(env: &Env, args: &Args, hands: Option<&mut Hands<'_>>) -> Result<Report, Error> {
    let input = read_report(&args.report)?;
    check_report(env, &input)?;
    let chosen: Vec<&InFinding> = {
        for id in &args.only {
            if !input.findings.iter().any(|f| &f.id == id && !f.changes.is_empty()) {
                return Err(Error::Refused(format!("--only {id}: no finding of that id with changes in the report")));
            }
        }
        input
            .findings
            .iter()
            .filter(|f| !f.changes.is_empty() && (args.only.is_empty() || args.only.contains(&f.id)))
            .collect()
    };
    let mut report = Report::new(env, "apply", Cost::Light);
    report.mode = Mode::Probe;
    let allowed = allowed(env)?;
    report.push(&Record::Source {
        report: args.report.display().to_string(),
        subcommand: &input.subcommand,
        dry_run: args.dry_run,
        allowed_cpus: &allowed.cpus,
        housekeeping_rule: !allowed.cpus.is_empty(),
    });
    match hands {
        Some(h) => write(env, args, &chosen, &allowed.cpus, h, &mut report)?,
        None => session::with_system(env, |h| write(env, args, &chosen, &allowed.cpus, h, &mut report))?,
    }
    observe::finish(env, &mut report);
    Ok(report)
}

fn write(
    env: &Env,
    args: &Args,
    chosen: &[&InFinding],
    allowed: &CpuSet,
    hands: &mut Hands<'_>,
    report: &mut Report,
) -> Result<(), Error> {
    let dir = &env.config.probe.ledger_dir;
    let refuse = |e: LedgerError| Error::Refused(e.to_string());
    // A dry run reads and writes nothing, not even the lock.
    let lock = if args.dry_run {
        None
    } else {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o755)
            .create(dir)
            .map_err(|e| Error::Refused(format!("ledger directory {}: {e}", dir.display())))?;
        Some(Lock::take(dir).map_err(refuse)?)
    };
    let id = store::new_id(env);
    let mut ledger = match &lock {
        Some(l) => Some(Ledger::create(&dir.join(&id), l, &id, KEPT_TOOL, hands.knobs).map_err(refuse)?),
        None => None,
    };
    // p-usher's housekeeping set H: the online CPUs minus the allowed set. With an empty allowed
    // set p-usher has no target and evaluates no thread, so H is empty and the rule skips nothing.
    let h = if allowed.is_empty() {
        CpuSet::default()
    } else {
        cpus::online(&env.root).map_err(Error::Roc)?.difference(allowed)
    };
    let mut skipped = Vec::new();
    // Set when the ledger could not be written: the loop stops, the report says so.
    let mut ledger_error: Option<String> = None;
    'findings: for f in chosen {
        for change in &f.changes {
            let before = change.live(hands.knobs).ok();
            let refusal = not_the_subject(change, &f.subject, hands.knobs)
                .or_else(|| cannot_write_back(change))
                .or_else(|| policy(change, &h, allowed, hands.knobs));
            let (outcome, after, reason) = if let Some(why) = refusal {
                (Outcome::Skipped, None, Some(why))
            } else if before.as_deref() != Some(change.from_text().as_str()) {
                let why = match &before {
                    Some(live) => {
                        format!("moved since the report: live {live}, the report says {}", change.from_text())
                    }
                    None => "the live value cannot be read".into(),
                };
                (Outcome::Skipped, None, Some(why))
            } else if let Some(l) = ledger.as_mut() {
                match l.apply(change, hands.knobs) {
                    Ok(Applied::Done { read_back }) => (Outcome::Applied, Some(read_back), None),
                    Ok(other) => (Outcome::Skipped, None, Some(format!("{other:?}"))),
                    Err(e) => {
                        let why = format!("the ledger could not be written: {e}");
                        ledger_error = Some(why.clone());
                        (Outcome::Unsure, None, Some(why))
                    }
                }
            } else {
                (Outcome::WouldApply, None, None)
            };
            if matches!(outcome, Outcome::Skipped) {
                skipped.push(f.id.clone());
            }
            if let (Change::SetIrqAffinity { irq, to, .. }, Outcome::Applied | Outcome::WouldApply) = (change, &outcome)
            {
                for reason in boot_warnings(env, *irq, to) {
                    report.push(&Record::BootWarning { finding: &f.id, irq: *irq, reason });
                }
            }
            report.push(&Record::Change { finding: &f.id, change, outcome, before, after, reason });
            if ledger_error.is_some() {
                break 'findings;
            }
        }
    }
    if let Some(l) = ledger.as_mut() {
        if l.plan().entries.is_empty() && ledger_error.is_none() {
            // Nothing was written: no revert file stays open.
            if let Err(e) = l.restore(hands.knobs, false) {
                ledger_error = Some(format!("the empty ledger could not be closed: {e}"));
            }
        }
        if !l.plan().entries.is_empty() || ledger_error.is_some() {
            let path = dir.join(&id);
            report.push(&Record::RevertFile {
                path: path.display().to_string(),
                ledger: &id,
                command: format!("prover revert {}", path.display()),
            });
        }
    }
    if let Some(why) = ledger_error {
        // Earlier changes may be written: the report is returned with the way back, not refused.
        report.failed = true;
        report.findings.push(Finding {
            id: "apply-ledger-error",
            severity: Severity::Crit,
            subject: Subject::Host,
            evidence: vec![Metric::new("error", why)],
            recommendation: format!(
                "apply stopped at the ledger: the changes before it are written and the one it stopped at may be; `prover revert {}` puts back what the ledger holds, then take a new report",
                dir.join(&id).display()
            ),
            changes: Vec::new(),
        });
    }
    if !skipped.is_empty() {
        skipped.sort();
        skipped.dedup();
        report.findings.push(Finding {
            id: "apply-skipped",
            severity: Severity::Warn,
            subject: Subject::Host,
            evidence: vec![Metric::new("findings", &skipped)],
            recommendation: "a change was not written (it moved since the report, is not about the thread or subject the report saw, could not be put back, or would leave a thread in p-usher's violation); take a new report".into(),
            changes: Vec::new(),
        });
    }
    Ok(())
}

/// `revert <revert-file>`: restores the ledger `apply` wrote. The argument is its directory or
/// its `plan.json`.
///
/// # Errors
/// As [`store::restore`].
pub fn revert(env: &Env, file: &Path, force: bool, hands: Option<&mut Hands<'_>>) -> Result<Report, Error> {
    let which = Which::Path(file.to_path_buf());
    let mut report = match hands {
        Some(h) => store::restore(env, h.knobs, &which, force)?,
        None => session::with_system(env, |h| store::restore(env, h.knobs, &which, force))?,
    };
    report.subcommand = "revert";
    Ok(report)
}
