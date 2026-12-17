//! `apply` and `revert` against the fake knobs: what a report recommends is
//! written through a ledger, and what moved since is left alone.

mod common;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::Host;
use p_roc::change::Change;
use p_roc::sys::{FakeIrq, FakeKnobs, FakeTask, Knobs};
use p_roc::{CpuSet, Policy};
use p_rover::apply::{self, Args};
use p_rover::probe::session::Hands;
use p_rover::probe::store;
use serde_json::{Value, json};

fn set(s: &str) -> CpuSet {
    CpuSet::parse_list(s).unwrap()
}

/// host1: CPUs 0-3, isolated 2-3, so p-usher's allowed set is 2-3.
fn setup() -> (Host, tempfile::TempDir, PathBuf, p_rover::Env) {
    let host = Host::new("host1");
    let ledger = tempfile::tempdir().unwrap();
    let mut env = host.env(|_| {});
    env.root = env.root.with_run(host.path("run"));
    env.config.probe.ledger_dir = ledger.path().join("ledgers");
    let report = ledger.path().join("report.json");
    (host, ledger, report, env)
}

fn write_report(path: &Path, findings: &[(&str, Vec<Change>)]) {
    let findings: Vec<Value> = findings.iter().map(|(id, changes)| json!({"id": id, "changes": changes})).collect();
    let body = json!({"schema_version": 1, "subcommand": "procs", "findings": findings});
    fs::write(path, serde_json::to_vec(&body).unwrap()).unwrap();
    fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o644)).unwrap();
}

fn knobs() -> FakeKnobs {
    let mut k = FakeKnobs::default();
    k.tasks.insert(100, FakeTask::new(7, set("0-3")));
    k.irqs.insert(125, FakeIrq { affinity: set("2-3"), managed: false });
    k
}

fn changes() -> Vec<(&'static str, Vec<Change>)> {
    vec![
        ("rt-on-housekeeping", vec![Change::SetAffinity { tid: 100, from: set("0-3"), to: set("2-3") }]),
        ("irq-on-isolated", vec![Change::SetIrqAffinity { irq: 125, from: set("2-3"), to: set("0-1") }]),
    ]
}

fn hands<'a>(k: &'a mut dyn Knobs) -> Hands<'a> {
    Hands { knobs: k, signal: &|| None, cap_grace: Duration::ZERO }
}

fn args(report: &Path, dry_run: bool) -> Args {
    Args { report: report.to_path_buf(), only: Vec::new(), dry_run }
}

fn outcomes(r: &p_rover::Report) -> Vec<String> {
    r.values.iter().filter(|v| v["type"] == "change").map(|v| v["outcome"].as_str().unwrap().to_string()).collect()
}

/// Knobs that look at the ledger on disk at every write.
struct Spy {
    inner: FakeKnobs,
    dir: PathBuf,
    /// For each write: whether `plan.json` already held a planned entry.
    planned_first: Vec<bool>,
}

impl Spy {
    fn check(&mut self) {
        let plan = fs::read_dir(&self.dir)
            .ok()
            .and_then(|d| d.filter_map(Result::ok).find(|e| e.path().join("plan.json").exists()))
            .and_then(|e| fs::read_to_string(e.path().join("plan.json")).ok())
            .unwrap_or_default();
        self.planned_first.push(plan.contains("\"planned\""));
    }
}

impl Knobs for Spy {
    fn affinity(&mut self, tid: i32) -> io::Result<CpuSet> {
        self.inner.affinity(tid)
    }
    fn set_affinity(&mut self, tid: i32, cpus: &CpuSet) -> io::Result<()> {
        self.check();
        self.inner.set_affinity(tid, cpus)
    }
    fn policy(&mut self, tid: i32) -> io::Result<(Policy, u8)> {
        self.inner.policy(tid)
    }
    fn set_policy(&mut self, tid: i32, policy: Policy, priority: u8) -> io::Result<()> {
        self.check();
        self.inner.set_policy(tid, policy, priority)
    }
    fn nice(&mut self, tid: i32) -> io::Result<i8> {
        self.inner.nice(tid)
    }
    fn set_nice(&mut self, tid: i32, nice: i8) -> io::Result<()> {
        self.check();
        self.inner.set_nice(tid, nice)
    }
    fn irq_affinity(&mut self, irq: u32) -> io::Result<CpuSet> {
        self.inner.irq_affinity(irq)
    }
    fn set_irq_affinity(&mut self, irq: u32, cpus: &CpuSet) -> io::Result<()> {
        self.check();
        self.inner.set_irq_affinity(irq, cpus)
    }
    fn start_time(&mut self, pid: i32) -> io::Result<u64> {
        self.inner.start_time(pid)
    }
    fn signal(&mut self, pid: i32, signal: i32) -> io::Result<()> {
        self.inner.signal(pid, signal)
    }
}

#[test]
fn the_ledger_is_on_disk_before_a_knob_changes() {
    let (_host, _ledger, report, env) = setup();
    write_report(&report, &changes());
    let mut spy = Spy { inner: knobs(), dir: env.config.probe.ledger_dir.clone(), planned_first: Vec::new() };
    let r = apply::run(&env, &args(&report, false), Some(&mut hands(&mut spy))).unwrap();
    assert_eq!(outcomes(&r), ["applied", "applied"]);
    assert_eq!(spy.planned_first, [true, true], "each write found its entry already planned on disk");
    assert_eq!(spy.inner.tasks[&100].affinity, set("2-3"));
    // The site pins this IRQ at boot ([irq] expected): the change will not outlive a reboot.
    let warn = r.values.iter().find(|v| v["type"] == "boot_warning").expect("boot warning");
    assert!(warn["reason"].as_str().unwrap().contains("[irq] expected"), "{warn}");
    // The ledger apply wrote is a revert file, not a probe that died.
    assert!(r.findings.iter().all(|f| f.id != "stale-probe"));
}

#[test]
fn apply_skips_what_moved_or_would_leave_the_allowed_set_and_a_dry_run_writes_nothing() {
    let (_host, ledger, report, env) = setup();
    let mut k = knobs();
    k.tasks.get_mut(&100).unwrap().affinity = set("1-3"); // moved since the report
    write_report(
        &report,
        &[
            ("moved", vec![Change::SetAffinity { tid: 100, from: set("0-3"), to: set("2-3") }]),
            ("onto-housekeeping", vec![Change::SetAffinity { tid: 100, from: set("1-3"), to: set("0-1") }]),
            ("fine", vec![Change::SetIrqAffinity { irq: 125, from: set("2-3"), to: set("0-1") }]),
        ],
    );
    let dry = apply::run(&env, &args(&report, true), Some(&mut hands(&mut k))).unwrap();
    assert_eq!(outcomes(&dry), ["skipped", "skipped", "would_apply"]);
    assert!(k.log.is_empty(), "a dry run writes no knob: {:?}", k.log);
    assert!(!env.config.probe.ledger_dir.exists(), "and no ledger");
    let reasons: Vec<String> = dry.values.iter().filter_map(|v| v["reason"].as_str().map(str::to_owned)).collect();
    assert!(reasons[0].contains("moved since the report: live 1-3"), "{reasons:?}");
    assert!(reasons[1].contains("outside p-usher's allowed set"), "{reasons:?}");

    let done = apply::run(&env, &args(&report, false), Some(&mut hands(&mut k))).unwrap();
    assert_eq!(outcomes(&done), ["skipped", "skipped", "applied"]);
    assert_eq!(k.tasks[&100].affinity, set("1-3"), "the thread that moved is left alone");
    assert_eq!(k.irqs[&125].affinity, set("0-1"));
    assert_eq!(done.exit_code(), 1, "a skipped change is a warning");
    drop(ledger);
}

#[test]
fn revert_puts_back_what_apply_changed_and_a_second_revert_does_nothing() {
    let (_host, _ledger, report, env) = setup();
    write_report(&report, &changes());
    let mut k = knobs();
    let done = apply::run(&env, &args(&report, false), Some(&mut hands(&mut k))).unwrap();
    let file = done.values.iter().find(|v| v["type"] == "revert_file").expect("revert file")["path"]
        .as_str()
        .unwrap()
        .to_string();
    let status = store::status(&env, &mut k).unwrap();
    assert_eq!(status.values.iter().find(|v| v["type"] == "ledger").unwrap()["standing"], "kept");
    // A probe's next run would not restore it: only revert, or probe restore with its id, does.
    assert_eq!((k.tasks[&100].affinity.clone(), k.irqs[&125].affinity.clone()), (set("2-3"), set("0-1")));

    let reverted = apply::revert(&env, Path::new(&file), false, Some(&mut hands(&mut k))).unwrap();
    assert_eq!(reverted.exit_code(), 0);
    assert_eq!((k.tasks[&100].affinity.clone(), k.irqs[&125].affinity.clone()), (set("0-3"), set("2-3")));
    let again = apply::revert(&env, Path::new(&file), false, Some(&mut hands(&mut k))).unwrap();
    assert!(again.restored.is_empty());
}
