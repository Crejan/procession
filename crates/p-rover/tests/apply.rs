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
    // The host booted before the fixed clock's now; a report is read against it.
    fs::write(host.path("proc/stat"), "cpu 1 1 1 1\nbtime 1793000000\n").unwrap();
    (host, ledger, report, env)
}

/// The subject the observer gives a finding about `change`, with the start time of the thread in `k`.
fn subject_of(change: &Change, k: &FakeKnobs) -> Value {
    let start = |tid: &i32| k.tasks.get(tid).map(|t| t.start);
    match change {
        Change::SetAffinity { tid, .. } | Change::SetPolicy { tid, .. } | Change::SetNice { tid, .. } => {
            json!({"kind": "thread", "tid": tid, "comm": "t", "start_time": start(tid)})
        }
        Change::SetIrqAffinity { irq, .. } => json!({"kind": "irq", "irq": irq, "name": "n"}),
        Change::SetIrqThreadPriority { irq, tid, .. } => {
            json!({"kind": "irq", "irq": irq, "name": "n", "thread": {"tid": tid, "start_time": start(tid)}})
        }
        _ => json!({"kind": "host"}),
    }
}

/// A report of `testhost`, started after the boot, as the observer would write it while `k` held.
fn write_report(path: &Path, findings: &[(&str, Vec<Change>)], k: &FakeKnobs) {
    let findings: Vec<Value> = findings
        .iter()
        .map(|(id, changes)| json!({"id": id, "subject": subject_of(&changes[0], k), "changes": changes}))
        .collect();
    let body = json!({"schema_version": 2, "subcommand": "procs", "host": "testhost",
        "started_at": "2026-11-06T21:20:00Z", "findings": findings});
    write_body(path, &body);
}

fn write_body(path: &Path, body: &Value) {
    fs::write(path, serde_json::to_vec(body).unwrap()).unwrap();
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
    let k = knobs();
    write_report(&report, &changes(), &k);
    let mut spy = Spy { inner: k, dir: env.config.probe.ledger_dir.clone(), planned_first: Vec::new() };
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
    let (host, ledger, report, env) = setup();
    let mut k = knobs();
    k.tasks.get_mut(&100).unwrap().affinity = set("1-3"); // moved since the report
    let mut rt = FakeTask::new(8, set("2-3"));
    rt.policy = (Policy::Fifo, 50);
    k.tasks.insert(101, rt); // an RT thread inside the allowed set
    k.tasks.insert(102, FakeTask::new(9, set("2-3"))); // a SCHED_OTHER thread inside it
    k.tasks.insert(103, FakeTask::new(10, set("0-1"))); // a SCHED_OTHER thread on housekeeping
    let k_report = k.clone();
    write_report(
        &report,
        &[
            ("moved", vec![Change::SetAffinity { tid: 100, from: set("0-3"), to: set("2-3") }]),
            ("rt-onto-housekeeping", vec![Change::SetAffinity { tid: 101, from: set("2-3"), to: set("0-1") }]),
            ("other-onto-housekeeping", vec![Change::SetAffinity { tid: 102, from: set("2-3"), to: set("0-1") }]),
            (
                "rt-while-on-housekeeping",
                vec![Change::SetPolicy { tid: 103, from: (Policy::Other, 0), to: (Policy::Fifo, 50) }],
            ),
            ("fine", vec![Change::SetIrqAffinity { irq: 125, from: set("2-3"), to: set("0-1") }]),
        ],
        &k_report,
    );
    let dry = apply::run(&env, &args(&report, true), Some(&mut hands(&mut k))).unwrap();
    assert_eq!(outcomes(&dry), ["skipped", "skipped", "would_apply", "skipped", "would_apply"]);
    assert!(k.log.is_empty(), "a dry run writes no knob: {:?}", k.log);
    assert!(!env.config.probe.ledger_dir.exists(), "and no ledger");
    let reasons: Vec<String> = dry.values.iter().filter_map(|v| v["reason"].as_str().map(str::to_owned)).collect();
    assert!(reasons[0].contains("moved since the report: live 1-3"), "{reasons:?}");
    assert!(reasons[1].contains("outside p-usher's allowed set"), "{reasons:?}");
    assert!(reasons[2].contains("affinity holds 0-1, outside p-usher's allowed set"), "{reasons:?}");

    let done = apply::run(&env, &args(&report, false), Some(&mut hands(&mut k))).unwrap();
    assert_eq!(outcomes(&done), ["skipped", "skipped", "applied", "skipped", "applied"]);
    assert_eq!(k.tasks[&100].affinity, set("1-3"), "the thread that moved is left alone");
    assert_eq!(k.tasks[&101].affinity, set("2-3"), "an RT thread stays in the allowed set");
    assert_eq!(k.tasks[&102].affinity, set("0-1"), "a SCHED_OTHER thread may go to housekeeping");
    assert_eq!(k.tasks[&103].policy, (Policy::Other, 0), "no thread becomes RT on housekeeping");
    assert_eq!(k.irqs[&125].affinity, set("0-1"));
    assert_eq!(done.exit_code(), 1, "a skipped change is a warning");

    // An empty allowed set (no isolated CPU, no configuration): p-usher evaluates no thread, so the
    // rule is off and an RT thread's affinity and a policy change to FIFO are applied.
    fs::write(host.path("sys/devices/system/cpu/isolated"), "\n").unwrap();
    fs::remove_dir_all(&env.config.probe.ledger_dir).unwrap(); // the fixed clock gives the same ledger id
    let mut k = knobs();
    let mut rt = FakeTask::new(8, set("2-3"));
    rt.policy = (Policy::Fifo, 50);
    k.tasks.insert(101, rt);
    k.tasks.insert(103, FakeTask::new(10, set("0-1")));
    write_report(
        &report,
        &[
            ("rt-affinity", vec![Change::SetAffinity { tid: 101, from: set("2-3"), to: set("0-1") }]),
            ("rt-policy", vec![Change::SetPolicy { tid: 103, from: (Policy::Other, 0), to: (Policy::Fifo, 50) }]),
        ],
        &k,
    );
    let none = apply::run(&env, &args(&report, false), Some(&mut hands(&mut k))).unwrap();
    assert_eq!(outcomes(&none), ["applied", "applied"]);
    assert_eq!(k.tasks[&101].affinity, set("0-1"));
    assert_eq!(k.tasks[&103].policy, (Policy::Fifo, 50));
    let source = none.values.iter().find(|v| v["type"] == "source").expect("source record");
    assert_eq!(source["housekeeping_rule"], false, "{source}");
    drop(ledger);
}

#[test]
fn an_applied_change_is_a_finding_of_every_subcommand_until_it_is_reverted() {
    let (_host, _ledger, report, env) = setup();
    let mut k = knobs();
    write_report(&report, &changes(), &k);
    let done = apply::run(&env, &args(&report, false), Some(&mut hands(&mut k))).unwrap();
    let file = done.values.iter().find(|v| v["type"] == "revert_file").expect("revert file")["path"]
        .as_str()
        .unwrap()
        .to_string();
    let seen = |r: &p_rover::Report| r.findings.iter().find(|f| f.id == "applied-changes").cloned();
    // The run that wrote it, and a later run of another subcommand, say so.
    assert!(seen(&done).is_some());
    let status = store::status(&env, &mut k).unwrap();
    let f = seen(&status).expect("applied-changes in probe status");
    assert!(f.evidence.iter().any(|m| m.name == "entries" && m.value == 2), "{f:?}");
    assert!(f.recommendation.contains(&format!("prover revert {file}")), "{}", f.recommendation);

    apply::revert(&env, Path::new(&file), false, Some(&mut hands(&mut k))).unwrap();
    assert!(seen(&store::status(&env, &mut k).unwrap()).is_none(), "reverted: no finding");
}

#[test]
fn revert_puts_back_what_apply_changed_and_a_second_revert_does_nothing() {
    let (_host, _ledger, report, env) = setup();
    let mut k = knobs();
    write_report(&report, &changes(), &k);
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

fn skip_reasons(r: &p_rover::Report) -> Vec<String> {
    r.values.iter().filter_map(|v| v["reason"].as_str().map(str::to_owned)).collect()
}

#[test]
fn apply_changes_only_the_thread_the_report_saw() {
    let (_host, _ledger, report, env) = setup();
    let mut k = knobs();
    let change = Change::SetAffinity { tid: 100, from: set("0-3"), to: set("2-3") };
    write_report(&report, &[("rt-on-housekeeping", vec![change.clone()])], &k);

    // The thread ended and its tid went to another thread with the same mask.
    k.tasks.insert(100, FakeTask::new(99, set("0-3")));
    let r = apply::run(&env, &args(&report, false), Some(&mut hands(&mut k))).unwrap();
    assert_eq!(outcomes(&r), ["skipped"]);
    assert!(skip_reasons(&r)[0].contains("not the one the report saw"), "{:?}", skip_reasons(&r));
    assert!(k.log.is_empty(), "nothing was written: {:?}", k.log);

    // A change about a thread the finding is not about.
    let mut k = knobs();
    let body = json!({"schema_version": 2, "subcommand": "procs", "host": "testhost",
        "started_at": "2026-11-06T21:20:00Z", "findings": [{"id": "other-thread",
        "subject": {"kind": "thread", "tid": 101, "comm": "t", "start_time": 7}, "changes": [change]}]});
    write_body(&report, &body);
    let r = apply::run(&env, &args(&report, true), Some(&mut hands(&mut k))).unwrap();
    assert_eq!(outcomes(&r), ["skipped"]);
    assert!(k.log.is_empty(), "{:?}", k.log);

    // A report of another host, one from before this boot, one of the older schema: refused whole.
    for (key, value) in
        [("host", json!("other")), ("started_at", json!("2026-10-01T00:00:00Z")), ("schema_version", json!(1))]
    {
        let mut body = json!({"schema_version": 2, "subcommand": "procs", "host": "testhost",
            "started_at": "2026-11-06T21:20:00Z", "findings": []});
        body[key] = value;
        write_body(&report, &body);
        assert!(apply::run(&env, &args(&report, true), Some(&mut hands(&mut k))).is_err(), "{key}");
    }
}

#[test]
fn apply_refuses_a_change_it_cannot_write_back() {
    let (_host, _ledger, report, env) = setup();
    let mut k = FakeKnobs::default();
    let live = |policy, nice, cpus: &str| {
        let mut t = FakeTask::new(7, set(cpus));
        t.policy = policy;
        t.nice = nice;
        t
    };
    k.tasks.insert(1, live((Policy::Deadline, 0), 0, "2-3")); // the write back is unsupported
    k.tasks.insert(2, live((Policy::Fifo, 120), 0, "2-3")); // a priority the kernel refuses
    k.tasks.insert(3, live((Policy::Other, 0), 25, "2-3")); // a nice value outside the range
    k.tasks.insert(4, live((Policy::Other, 0), 0, "")); // no CPU to put back
    write_report(
        &report,
        &[
            ("deadline", vec![Change::SetPolicy { tid: 1, from: (Policy::Deadline, 0), to: (Policy::Fifo, 50) }]),
            ("priority", vec![Change::SetPolicy { tid: 2, from: (Policy::Fifo, 120), to: (Policy::Fifo, 50) }]),
            ("nice", vec![Change::SetNice { tid: 3, from: 25, to: 0 }]),
            ("empty", vec![Change::SetAffinity { tid: 4, from: set(""), to: set("2-3") }]),
        ],
        &k,
    );
    let r = apply::run(&env, &args(&report, false), Some(&mut hands(&mut k))).unwrap();
    assert_eq!(outcomes(&r), ["skipped"; 4]);
    assert!(k.log.is_empty(), "nothing was written: {:?}", k.log);
}

#[test]
fn an_irq_thread_priority_change_reaches_only_that_irqs_thread() {
    let (_host, _ledger, report, env) = setup();
    let mut k = FakeKnobs::default();
    let task = |start, policy, comm: &str| {
        let mut t = FakeTask::new(start, set("2-3"));
        t.policy = policy;
        t.comm = comm.into();
        t
    };
    k.tasks.insert(200, task(5, (Policy::Fifo, 10), "irq/125-eth0"));
    k.tasks.insert(201, task(6, (Policy::Other, 0), "worker")); // an ordinary thread
    k.tasks.insert(202, task(7, (Policy::Rr, 40), "irq/126-eth1")); // RR, not the FIFO the change writes
    k.tasks.insert(203, task(8, (Policy::Fifo, 20), "irq/130-eth2")); // the thread of another IRQ
    let prio = |irq, tid, from| Change::SetIrqThreadPriority { irq, tid, from, to: 60 };
    write_report(
        &report,
        &[
            ("right", vec![prio(125, 200, 10)]),
            ("ordinary", vec![prio(125, 201, 0)]),
            ("rr", vec![prio(126, 202, 40)]),
            ("other-irq", vec![prio(125, 203, 20)]),
        ],
        &k,
    );
    let r = apply::run(&env, &args(&report, false), Some(&mut hands(&mut k))).unwrap();
    assert_eq!(outcomes(&r), ["applied", "skipped", "skipped", "skipped"]);
    assert_eq!(k.tasks[&200].policy, (Policy::Fifo, 60));
    assert_eq!(k.tasks[&201].policy, (Policy::Other, 0));
    assert_eq!(k.tasks[&202].policy, (Policy::Rr, 40));
    assert_eq!(k.tasks[&203].policy, (Policy::Fifo, 20));
    assert_eq!(k.log, ["set_policy 200 fifo 60"]);
}
