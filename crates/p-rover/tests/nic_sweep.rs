//! `probe nic-sweep` against fake knobs and a stand-in for the frames: what it writes goes through
//! the ledger first and is put back on every way out. The real frames, the real ioctl writes and a
//! cabled pair are the operator's check on a host (the guest has no `CAP_NET_ADMIN` and no
//! `CAP_NET_RAW`).

mod common;

use std::cell::Cell;
use std::fs;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use common::Host;
use p_roc::sys::{FakeIface, FakeIrq, FakeKnobs, Knobs};
use p_roc::{CpuSet, Policy};
use p_rover::Env;
use p_rover::probe::nic_sweep::{self, Args, Exchange, Load, Matrix, Rig};
use p_rover::probe::session::Hands;
use p_rover::probe::store::{self, Which};
use serde_json::Value;

fn set(s: &str) -> CpuSet {
    CpuSet::parse_list(s).unwrap()
}

/// host1 (CPUs 0-3, isolated 2-3) without its RT threads, with a second interface `lan1`: the pair
/// is `[lan1, lan0]`, the receiver `lan0` has IRQs 125 and 126.
fn setup() -> (Host, tempfile::TempDir, Env) {
    let host = Host::new("host1");
    for pid in ["10", "11"] {
        fs::remove_dir_all(host.path("proc").join(pid)).unwrap();
    }
    fs::create_dir_all(host.path("sys/bus/pci/devices")).unwrap();
    let lan1 = host.path("sys/class/net/lan1");
    fs::create_dir_all(lan1.join("statistics")).unwrap();
    fs::write(lan1.join("address"), "aa:bb:cc:00:11:23\n").unwrap();
    fs::write(lan1.join("ifindex"), "4\n").unwrap();
    let ledger = tempfile::tempdir().unwrap();
    let mut env = host.env(|_| {});
    env.config.probe.ledger_dir = ledger.path().to_path_buf();
    let cfg = &mut env.config.probe.nic_sweep;
    cfg.pair = vec!["lan1".into(), "lan0".into()];
    cfg.cell_duration = "1s".into();
    (host, ledger, env)
}

fn knobs() -> FakeKnobs {
    let mut k = FakeKnobs::default();
    k.ifaces.insert("lan0".into(), FakeIface::new(3));
    k.ifaces.insert("lan1".into(), FakeIface { up: false, ..FakeIface::new(4) });
    for irq in [125, 126, 225, 226] {
        k.irqs.insert(irq, FakeIrq { affinity: set("0-1"), managed: false });
    }
    k
}

fn args(arm: bool) -> Args {
    Args { arm, iface: "lan0".into(), matrix: Some(Matrix::Quick), cell: None }
}

/// Knobs that look at the ledger on disk at every write, and play what a driver does.
struct Spy {
    inner: FakeKnobs,
    dir: PathBuf,
    /// For each write: whether `plan.json` already held a planned entry.
    planned_first: Vec<bool>,
    /// A ring change gives the receiver's IRQs these numbers instead (the files of `msi_irqs`).
    reallocate: Option<(PathBuf, Vec<u32>)>,
    /// A ring write fails with `ENOMEM` once this is set.
    no_memory: Rc<Cell<bool>>,
    /// No forward write follows: the writes from here on are the restore's, whose entries are applied.
    restoring: Rc<Cell<bool>>,
}

impl Spy {
    fn new(inner: FakeKnobs, dir: &Path) -> Self {
        Self {
            inner,
            dir: dir.to_path_buf(),
            planned_first: Vec::new(),
            reallocate: None,
            no_memory: Rc::default(),
            restoring: Rc::default(),
        }
    }

    fn check(&mut self) {
        if self.restoring.get() {
            return;
        }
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
        self.inner.set_affinity(tid, cpus)
    }
    fn policy(&mut self, tid: i32) -> io::Result<(Policy, u8)> {
        self.inner.policy(tid)
    }
    fn set_policy(&mut self, tid: i32, policy: Policy, priority: u8) -> io::Result<()> {
        self.inner.set_policy(tid, policy, priority)
    }
    fn nice(&mut self, tid: i32) -> io::Result<i8> {
        self.inner.nice(tid)
    }
    fn set_nice(&mut self, tid: i32, nice: i8) -> io::Result<()> {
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
    fn if_index(&mut self, ifname: &str) -> io::Result<u32> {
        self.inner.if_index(ifname)
    }
    fn ring(&mut self, ifname: &str) -> io::Result<(u32, u32)> {
        self.inner.ring(ifname)
    }
    fn set_ring(&mut self, ifname: &str, rx: u32, tx: u32) -> io::Result<()> {
        self.check();
        if self.no_memory.get() {
            return Err(io::Error::from_raw_os_error(libc::ENOMEM));
        }
        self.inner.set_ring(ifname, rx, tx)?;
        if let Some((dir, irqs)) = &self.reallocate {
            for e in fs::read_dir(dir).unwrap() {
                fs::remove_file(e.unwrap().path()).unwrap();
            }
            for irq in irqs {
                fs::write(dir.join(irq.to_string()), "").unwrap();
            }
        }
        Ok(())
    }
    fn rx_usecs(&mut self, ifname: &str) -> io::Result<u32> {
        self.inner.rx_usecs(ifname)
    }
    fn set_rx_usecs(&mut self, ifname: &str, usecs: u32) -> io::Result<()> {
        self.check();
        self.inner.set_rx_usecs(ifname, usecs)
    }
    fn link_up(&mut self, ifname: &str) -> io::Result<bool> {
        self.inner.link_up(ifname)
    }
    fn set_link_up(&mut self, ifname: &str, up: bool) -> io::Result<()> {
        self.check();
        self.inner.set_link_up(ifname, up)
    }
}

/// The frames: every exchange gets `on_call(n)` first, then fails, or carries `received` of `sent`.
struct Frames {
    calls: usize,
    on_call: Box<dyn FnMut(usize)>,
    fail_at: Option<usize>,
    panic_at: Option<usize>,
    /// The first exchange is the pre-flight.
    preflight_receives: u64,
}

impl Frames {
    fn new(on_call: impl FnMut(usize) + 'static) -> Self {
        Self { calls: 0, on_call: Box::new(on_call), fail_at: None, panic_at: None, preflight_receives: 50 }
    }
}

impl Rig for Frames {
    fn exchange(&mut self, load: &Load, _stop: &dyn Fn() -> bool) -> io::Result<Exchange> {
        self.calls += 1;
        (self.on_call)(self.calls);
        assert!(self.panic_at != Some(self.calls), "the frames broke");
        if self.fail_at == Some(self.calls) {
            return Err(io::Error::other("the link was lost"));
        }
        let sent = load.max_frames.unwrap_or(1000);
        Ok(Exchange { sent, received: if self.calls == 1 { self.preflight_receives } else { sent - 3 } })
    }
}

fn records<'a>(report: &'a p_rover::Report, kind: &str) -> Vec<&'a Value> {
    report.values.iter().filter(|v| v["type"] == kind).collect()
}

fn reasons(report: &p_rover::Report) -> Vec<String> {
    let r = records(report, "refusal");
    serde_json::from_value(r.first().expect("refusal record")["reasons"].clone()).unwrap()
}

fn ledger_dirs(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).filter(|p| p.join("plan.json").exists()).collect()
}

/// A sweep ends in every way the probe has, and every knob it changed is back, its entry having
/// been on disk before the write.
#[test]
fn a_sweep_change_is_in_the_ledger_before_it_is_written_and_put_back_on_every_way_out() {
    // (name, fail the load at, panic at, signal at, the pre-flight sees, expected exit, expected ending)
    #[allow(clippy::type_complexity)]
    let ways: [(&str, Option<usize>, Option<usize>, Option<usize>, u64, i32, &str); 5] = [
        ("completed", None, None, None, 50, 0, "completed"),
        ("load fails", Some(3), None, None, 50, 3, "the link was lost"),
        ("signal", None, None, Some(3), 50, 3, "stopped by SIGTERM"),
        ("pre-flight sees nothing", None, None, None, 0, 4, "the loop is not closed"),
        ("panic", None, Some(3), None, 50, 101, ""),
    ];
    for (name, fail_at, panic_at, signal_at, sees, exit, ending) in ways {
        let (host, ledger, env) = setup();
        let initial = knobs();
        let mut spy = Spy::new(initial.clone(), ledger.path());
        let signal = Rc::new(Cell::new(None));
        // The exchange after which the sweep ends, and so the restore is all that writes.
        let last = fail_at.or(panic_at).or(signal_at).unwrap_or(if sees == 0 { 1 } else { 6 });
        let mut frames = Frames::new({
            let (signal, restoring) = (signal.clone(), spy.restoring.clone());
            move |n| {
                restoring.set(n == last);
                if signal_at == Some(n) {
                    signal.set(Some(libc::SIGTERM));
                }
            }
        });
        frames.fail_at = fail_at;
        frames.panic_at = panic_at;
        frames.preflight_receives = sees;
        let seen = signal.clone();
        let signal = move || seen.get();
        let mut hands = Hands { knobs: &mut spy, signal: &signal, cap_grace: Duration::ZERO };
        let out = catch_unwind(AssertUnwindSafe(|| {
            nic_sweep::run_with(&env, &args(true), Some(&mut hands), Some(Box::new(frames)))
        }));
        let code = match &out {
            Ok(r) => r.as_ref().unwrap().exit_code(),
            Err(_) => 101,
        };
        assert_eq!(code, exit, "{name}");
        if let Ok(Ok(report)) = &out {
            let run = records(report, "nic_sweep_run");
            if exit == 4 {
                assert!(reasons(report).iter().any(|r| r.contains(ending)), "{name}: {:?}", reasons(report));
            } else {
                assert!(run[0]["ended"].as_str().unwrap().contains(ending), "{name}: {}", run[0]);
                assert_eq!(run[0]["restored_clean"], true, "{name}");
            }
        }
        // Every write found its entry already planned on disk, and every knob is as it was.
        assert!(
            !spy.planned_first.is_empty() && spy.planned_first.iter().all(|p| *p),
            "{name}: {:?}",
            spy.planned_first
        );
        assert_eq!(spy.inner.ifaces, initial.ifaces, "{name}");
        assert_eq!(spy.inner.irqs, initial.irqs, "{name}");
        let dirs = ledger_dirs(ledger.path());
        assert_eq!(dirs.len(), 1, "{name}");
        assert!(dirs[0].join("restored").exists(), "{name}: marked restored");
        drop(host);
    }
}

/// After a ring change the device may have other IRQ numbers: the affinity goes to the ones read
/// again, never to a number read before.
#[test]
fn irqs_are_read_again_after_a_ring_change() {
    let (host, ledger, env) = setup();
    let mut spy = Spy::new(knobs(), ledger.path());
    spy.reallocate = Some((host.path("sys/class/net/lan0/device/msi_irqs"), vec![225, 226]));
    let mut hands = Hands { knobs: &mut spy, signal: &|| None, cap_grace: Duration::ZERO };
    let report = nic_sweep::run_with(&env, &args(true), Some(&mut hands), Some(Box::new(Frames::new(|_| {})))).unwrap();
    assert_eq!(report.exit_code(), 0);
    let log = &spy.inner.log;
    assert!(log.iter().any(|l| l == "set_irq_affinity 225 2"), "{log:?}");
    assert!(
        !log.iter().any(|l| l.starts_with("set_irq_affinity 125") || l.starts_with("set_irq_affinity 126")),
        "{log:?}"
    );
}

/// A ring that cannot be put back is a finding, the ledger stays unrestored, and `probe restore`
/// puts it back once the driver takes it.
#[test]
fn a_failed_restore_is_a_finding_and_probe_restore_retries_it() {
    let (_host, ledger, env) = setup();
    let mut spy = Spy::new(knobs(), ledger.path());
    let no_memory = spy.no_memory.clone();
    let frames = Frames::new(move |n| no_memory.set(n == 6));
    let mut hands = Hands { knobs: &mut spy, signal: &|| None, cap_grace: Duration::ZERO };
    let report = nic_sweep::run_with(&env, &args(true), Some(&mut hands), Some(Box::new(frames))).unwrap();
    assert!(report.findings.iter().any(|f| f.id == "probe-restore-incomplete"), "{:?}", report.findings.len());
    let run = records(&report, "nic_sweep_run")[0].clone();
    assert_eq!(run["restored_clean"], false);
    assert_eq!(spy.inner.ifaces["lan0"].ring, (256, 512), "the small ring stayed");
    let id = run["ledger"].as_str().unwrap().to_string();
    assert!(!ledger.path().join(&id).join("restored").exists());

    // The writer is gone (this process is not it): the driver takes the ring now.
    let plan = ledger.path().join(&id).join("plan.json");
    let mut v: Value = serde_json::from_slice(&fs::read(&plan).unwrap()).unwrap();
    v["writer"]["start_time"] = Value::from(1);
    fs::write(&plan, serde_json::to_vec(&v).unwrap()).unwrap();
    spy.no_memory.set(false);
    store::restore(&env, &mut spy, &Which::Id(id.clone()), false).unwrap();
    assert_eq!(spy.inner.ifaces["lan0"].ring, (512, 512));
    assert!(ledger.path().join(&id).join("restored").exists());
}

/// Nothing is written, no ledger is made, when the arguments, the pair, the host or `--arm` say no.
#[test]
fn a_sweep_refuses_before_it_touches_anything() {
    type Tweak = fn(&mut Env);
    let cases: [(&str, bool, &str, Tweak); 6] = [
        ("missing --arm", false, "lan0", |_| {}),
        ("not the receiver", true, "lan1", |_| {}),
        ("no pair configured", true, "lan0", |e| e.config.probe.nic_sweep.pair.clear()),
        ("cell over its cap", true, "lan0", |e| e.config.probe.nic_sweep.cell_duration = "31s".into()),
        ("longer than max_duration", true, "lan0", |e| e.config.probe.nic_sweep.max_duration = "10s".into()),
        ("ring not above ring_small", true, "lan0", |e| e.config.probe.nic_sweep.ring_small = 512),
    ];
    for (why, arm, iface, tweak) in cases {
        let (_host, ledger, mut env) = setup();
        tweak(&mut env);
        let mut spy = Spy::new(knobs(), ledger.path());
        let mut hands = Hands { knobs: &mut spy, signal: &|| None, cap_grace: Duration::ZERO };
        let a = Args { iface: iface.into(), ..args(arm) };
        let report = nic_sweep::run_with(&env, &a, Some(&mut hands), Some(Box::new(Frames::new(|_| {})))).unwrap();
        assert_eq!(report.exit_code(), 4, "{why}: {:?}", reasons(&report));
        assert!(spy.inner.log.is_empty(), "{why}: {:?}", spy.inner.log);
        assert!(ledger_dirs(ledger.path()).is_empty(), "{why}");
    }
}
