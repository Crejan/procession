//! The watchdog with a fake clock, synthetic thread tables and fake writers: thresholds, episodes,
//! cooldown, attribution, who is never acted on, report mode, the watched set, the control rule,
//! the status file and a failing notifier.

mod common;

use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use common::{FakeSetter, Recorder, clock, cpus, env, fixture_procfs, settings};
use p_roc::change::Change;
use p_roc::task::{PF_KTHREAD, Sample, Stat};
use p_usher::accounts::StaticAccounts;
use p_usher::config::Config;
use p_usher::control::{Request, admits};
use p_usher::decide::Exemptions;
use p_usher::engine::{Engine, SetError};
use p_usher::event::Event;
use p_usher::status::{Snapshot, StatusFile};
use p_usher::throttle::Clock;
use p_usher::watchdog::{
    Actuator, Canaries, Check, Cpus, Lookup, Owner, Sentinel, SentinelEnv, Watchdog, WatchdogSettings,
};
use p_usher::{CpuSet, Mode, Notifier, Policy, WatchdogEvent, WatchdogKind};

const ALICE: u32 = 1000;
const HALF: Duration = Duration::from_millis(500);

/// A thread of the synthetic table: `percent` of one CPU on `cpu`.
#[derive(Clone)]
struct T {
    tid: i32,
    comm: &'static str,
    cpu: u32,
    percent: u64,
    policy: Policy,
    prio: u32,
    uid: u32,
    kernel: bool,
}

fn rt(tid: i32, cpu: u32, uid: u32) -> T {
    T { tid, comm: "spin", cpu, percent: 100, policy: Policy::Fifo, prio: 50, uid, kernel: false }
}

fn stat(t: &T, ticks: u64) -> Stat {
    Stat {
        pid: t.tid,
        comm: t.comm.into(),
        state: 'R',
        ppid: 1,
        flags: if t.kernel { PF_KTHREAD } else { 0 },
        utime: ticks,
        stime: 0,
        nice: 0,
        start_time: 0,
        processor: t.cpu,
        rt_priority: t.prio,
        policy: t.policy,
    }
}

#[derive(Clone, Default)]
struct FakeLookup {
    owners: HashMap<i32, Owner>,
    irqs: HashMap<u32, CpuSet>,
}

impl Lookup for FakeLookup {
    fn owner(&self, _tgid: i32, tid: i32) -> Option<Owner> {
        self.owners.get(&tid).cloned()
    }

    fn irq_affinity(&self, irq: u32) -> Option<CpuSet> {
        self.irqs.get(&irq).cloned()
    }
}

#[derive(Clone, Default)]
struct FakeActuator(Arc<Mutex<Vec<Change>>>);

impl Actuator for FakeActuator {
    fn apply(&mut self, change: &Change) -> Result<(), SetError> {
        self.0.lock().unwrap().push(change.clone());
        Ok(())
    }
}

fn watchdog_settings(mode: Mode) -> WatchdogSettings {
    WatchdogSettings {
        host: "rt-host".into(),
        mode,
        starvation_warn: Duration::from_secs(2),
        starvation_act: Duration::from_secs(5),
        irq_warn_percent: 60.0,
        irq_act_percent: 80.0,
        cooldown: Duration::from_secs(5),
        demote: true,
        irq_move: false,
        irq_target: None,
        ticks_per_second: 100,
        exemptions: Exemptions { uids: [0].into(), ..Default::default() },
    }
}

fn sentinel(s: WatchdogSettings, threads: &[T], actuator: &FakeActuator) -> Sentinel {
    let mut lookup = FakeLookup::default();
    for t in threads {
        lookup.owners.insert(t.tid, Owner { uid: t.uid, gid: t.uid, groups: vec![] });
    }
    lookup.irqs.insert(125, cpus("0"));
    let accounts = StaticAccounts { users: [(ALICE, "alice".into()), (0, "root".into())].into(), ..Default::default() };
    Sentinel::new(
        s,
        SentinelEnv { lookup: Box::new(lookup), actuator: Box::new(actuator.clone()), accounts: Box::new(accounts) },
    )
}

/// A host with H = 0-1 and A = 2-3, driven half a second at a time.
struct Sim {
    sentinel: Sentinel,
    now: Instant,
    stamps: BTreeMap<u32, Instant>,
    threads: Vec<(T, u64)>,
}

impl Sim {
    fn new(s: WatchdogSettings, canaries: &str, threads: Vec<T>, actuator: &FakeActuator) -> Self {
        let now = base();
        let sentinel = sentinel(s, &threads, actuator);
        Self {
            sentinel,
            now,
            stamps: cpus(canaries).iter().map(|c| (c, now)).collect(),
            threads: threads.into_iter().map(|t| (t, 0)).collect(),
        }
    }

    /// Half a second passes; the canaries on `ran` get to run.
    fn step(&mut self, ran: &str) -> Vec<WatchdogEvent> {
        self.now += HALF;
        for c in cpus(ran).iter() {
            self.stamps.insert(c, self.now);
        }
        for (t, ticks) in &mut self.threads {
            *ticks += t.percent / 2;
        }
        let threads =
            self.threads.iter().map(|(t, ticks)| Sample { tgid: t.tid, tid: t.tid, stat: stat(t, *ticks) }).collect();
        self.sentinel.check(Check {
            now: self.now,
            at: SystemTime::UNIX_EPOCH,
            allowed: &cpus("2-3"),
            housekeeping: &cpus("0-1"),
            stamps: &self.stamps,
            threads,
        })
    }

    /// `n` steps; every event in order.
    fn run(&mut self, n: usize, ran: &str) -> Vec<WatchdogEvent> {
        (0..n).flat_map(|_| self.step(ran)).collect()
    }
}

fn kinds(events: &[WatchdogEvent]) -> Vec<(WatchdogKind, u32)> {
    events.iter().map(|e| (e.kind, e.cpu)).collect()
}

fn demote(tid: i32, prio: u8) -> Change {
    Change::SetPolicy { tid, from: (Policy::Fifo, prio), to: (Policy::Other, 0) }
}

/// One point for every test to count from. Time passes only where a test moves it.
fn base() -> Instant {
    static BASE: OnceLock<Instant> = OnceLock::new();
    *BASE.get_or_init(|| clock().now())
}

#[derive(Clone, Default)]
struct FakeCanaries(BTreeMap<u32, Instant>);

impl Canaries for FakeCanaries {
    fn start(&mut self, cpu: u32) -> anyhow::Result<()> {
        self.0.insert(cpu, base());
        Ok(())
    }

    fn stop(&mut self, cpu: u32) {
        self.0.remove(&cpu);
    }

    fn running(&self) -> CpuSet {
        self.0.keys().copied().collect()
    }

    fn stamps(&self) -> BTreeMap<u32, Instant> {
        self.0.clone()
    }
}

fn host_cpus() -> Cpus {
    Cpus { online: cpus("0-3"), allowed: cpus("2-3"), housekeeping: cpus("0-1") }
}

fn watchdog_from(cfg: &Config) -> Watchdog {
    let c = host_cpus();
    let s = sentinel(watchdog_settings(Mode::Enforce), &[], &FakeActuator::default());
    let mut w =
        Watchdog::new(s, Box::new(FakeCanaries::default()), &cfg.watchdog.canary_cpus, &c.online, &c.housekeeping);
    w.reconcile(&c.online);
    w
}

#[test]
fn by_default_no_canary_runs_on_an_isolated_cpu() {
    let cfg = Config::parse("[watchdog]\nenabled = true\n").unwrap();
    let w = watchdog_from(&cfg);
    assert_eq!(w.watched(), &cpus("0-1"));
    assert_eq!(w.running(), cpus("0-1"));
    assert!(!w.running().intersects(&host_cpus().allowed));
    assert!(!Config::parse("").unwrap().watchdog.enabled, "the watchdog is off by default");
}

#[test]
fn a_canary_on_an_isolated_cpu_reports_and_never_acts() {
    let act = FakeActuator::default();
    let mut sim = Sim::new(watchdog_settings(Mode::Enforce), "2", vec![rt(500, 2, ALICE)], &act);
    let events = sim.run(20, "");
    assert_eq!(kinds(&events), [(WatchdogKind::Starvation, 2)]);
    assert_eq!(events[0].offenders[0].tid, 500);
    assert_eq!(kinds(&sim.step("2")), [(WatchdogKind::Recovered, 2)]);
    assert!(act.0.lock().unwrap().is_empty());
}

#[test]
fn starvation_is_reported_once_per_episode_and_recovery_once() {
    let mut s = watchdog_settings(Mode::Enforce);
    s.demote = false;
    let mut sim = Sim::new(s, "0-1", vec![rt(500, 0, ALICE)], &FakeActuator::default());
    // Under 2 s stale: nothing; CPU 1 keeps running throughout.
    assert!(sim.run(3, "1").is_empty());
    let episode = sim.run(20, "1");
    assert_eq!(kinds(&episode), [(WatchdogKind::Starvation, 0)]);
    assert!(episode[0].staleness >= Duration::from_secs(2));
    let back = sim.run(5, "0-1");
    assert_eq!(kinds(&back), [(WatchdogKind::Recovered, 0)]);
    assert_eq!(kinds(&sim.run(8, "1")), [(WatchdogKind::Starvation, 0)], "a new episode");
}

#[test]
fn demote_fires_only_past_starvation_act_on_a_user_rt_thread_and_at_most_once_per_cooldown() {
    let act = FakeActuator::default();
    let busy_other = T { tid: 600, comm: "batch", percent: 100, policy: Policy::Other, prio: 0, ..rt(600, 0, ALICE) };
    let hog = T { percent: 60, ..rt(500, 0, ALICE) };
    let mut sim = Sim::new(watchdog_settings(Mode::Enforce), "0", vec![busy_other.clone(), hog], &act);
    // 4.5 s stale: warned, not acted.
    let before = sim.run(9, "");
    assert_eq!(kinds(&before), [(WatchdogKind::Starvation, 0)]);
    let names: Vec<i32> = before[0].offenders.iter().map(|o| o.tid).collect();
    assert_eq!(names, [500, 600], "RT first, although the other thread ran more");
    assert!(act.0.lock().unwrap().is_empty());
    // 5 s: demoted, once.
    let at_act = sim.step("");
    assert_eq!(kinds(&at_act), [(WatchdogKind::Demoted, 0)]);
    assert_eq!(at_act[0].change, Some(demote(500, 50)));
    assert!(at_act[0].enforced);
    // The thread made itself FIFO again (the table does not change): not again within the cooldown.
    assert!(sim.run(9, "").is_empty());
    assert_eq!(kinds(&sim.step("")), [(WatchdogKind::Demoted, 0)], "after the cooldown");
    assert_eq!(*act.0.lock().unwrap(), [demote(500, 50), demote(500, 50)]);

    // Only a SCHED_OTHER thread on the starved CPU: named, never acted on.
    let act = FakeActuator::default();
    let mut sim = Sim::new(watchdog_settings(Mode::Enforce), "0", vec![busy_other], &act);
    assert_eq!(kinds(&sim.run(20, "")), [(WatchdogKind::Starvation, 0)]);
    assert!(act.0.lock().unwrap().is_empty());
}

#[test]
fn exempt_and_kernel_threads_are_named_and_never_acted_on() {
    let root = rt(500, 0, 0);
    let kernel = T { tid: 501, comm: "ksoftirqd/1", cpu: 1, kernel: true, ..rt(501, 1, 0) };
    let mut s = watchdog_settings(Mode::Enforce);
    s.exemptions.comm.push(regex::Regex::new("^ptp4l$").unwrap());
    let by_comm = T { comm: "ptp4l", ..rt(502, 1, ALICE) };
    let act = FakeActuator::default();
    let mut sim = Sim::new(s, "0-1", vec![root, kernel, by_comm], &act);
    let events = sim.run(30, "");
    assert_eq!(kinds(&events), [(WatchdogKind::Starvation, 0), (WatchdogKind::Starvation, 1)]);
    let named = |cpu: usize| -> Vec<(i32, bool, bool)> {
        events[cpu].offenders.iter().map(|o| (o.tid, o.exempt, o.kernel)).collect()
    };
    assert_eq!(named(0), [(500, true, false)]);
    assert_eq!(named(1), [(501, true, true), (502, true, false)]);
    assert!(act.0.lock().unwrap().is_empty());
}

#[test]
fn nothing_is_acted_on_for_an_allowed_cpu() {
    let mut s = watchdog_settings(Mode::Enforce);
    s.irq_move = true;
    s.irq_target = Some(2);
    let irq_on_a = T { tid: 700, comm: "irq/125-lan0", cpu: 3, kernel: true, ..rt(700, 3, 0) };
    let irq_on_h = T { tid: 701, comm: "irq/125-lan0", cpu: 0, kernel: true, ..rt(701, 0, 0) };
    let act = FakeActuator::default();
    let mut sim = Sim::new(s, "2-3", vec![rt(500, 2, ALICE), irq_on_a, irq_on_h], &act);
    let events = sim.run(30, "");
    // Starved canaries on A only report; an IRQ thread on A is not a flood of H; a target in A is no target.
    assert_eq!(
        kinds(&events),
        [(WatchdogKind::IrqFlood, 0), (WatchdogKind::Starvation, 2), (WatchdogKind::Starvation, 3)]
    );
    assert!(act.0.lock().unwrap().is_empty());
}

#[test]
fn report_mode_yields_the_same_watchdog_events_unenforced_and_changes_nothing() {
    let run = |mode| {
        let act = FakeActuator::default();
        let mut sim = Sim::new(watchdog_settings(mode), "0-1", vec![rt(500, 0, ALICE)], &act);
        let mut events = sim.run(10, "1");
        events.extend(sim.run(3, "0-1"));
        (events, act.0.lock().unwrap().len())
    };
    let (enforce, applied) = run(Mode::Enforce);
    let (report, untouched) = run(Mode::Report);
    let shape = |evs: &[WatchdogEvent]| -> Vec<(WatchdogKind, u32, Option<Change>)> {
        evs.iter().map(|e| (e.kind, e.cpu, e.change.clone())).collect()
    };
    assert_eq!(
        shape(&enforce),
        [
            (WatchdogKind::Starvation, 0, None),
            (WatchdogKind::Demoted, 0, Some(demote(500, 50))),
            (WatchdogKind::Recovered, 0, None)
        ]
    );
    assert_eq!(shape(&report), shape(&enforce));
    assert!(enforce.iter().all(|e| e.enforced) && report.iter().all(|e| !e.enforced));
    assert_eq!((applied, untouched), (1, 0));

    // Trap: the unchanged thread is reported once, as enforce demotes it once, not every cooldown.
    let mut sim = Sim::new(watchdog_settings(Mode::Report), "0", vec![rt(500, 0, ALICE)], &FakeActuator::default());
    assert_eq!(kinds(&sim.run(40, "")), [(WatchdogKind::Starvation, 0), (WatchdogKind::Demoted, 0)]);
}

#[test]
fn irq_move_is_off_unless_configured() {
    assert!(!Config::parse("").unwrap().watchdog.irq_move);
    assert!(Config::parse("[watchdog]\nirq_move = true\n").is_err(), "no move without a target");
    let flood = T { tid: 700, comm: "irq/125-lan0", cpu: 0, percent: 90, kernel: true, ..rt(700, 0, 0) };
    let run = |irq_move: bool| {
        let mut s = watchdog_settings(Mode::Enforce);
        s.irq_move = irq_move;
        s.irq_target = Some(1);
        let act = FakeActuator::default();
        let mut sim = Sim::new(s, "0-1", vec![flood.clone()], &act);
        let events = sim.run(4, "0-1");
        let applied = act.0.lock().unwrap().clone();
        (kinds(&events), applied)
    };
    assert_eq!(run(false), (vec![(WatchdogKind::IrqFlood, 0)], vec![]));
    let to_1 = Change::SetIrqAffinity { irq: 125, from: cpus("0"), to: cpus("1") };
    assert_eq!(run(true), (vec![(WatchdogKind::IrqFlood, 0), (WatchdogKind::IrqMoved, 0)], vec![to_1]));
}

#[test]
fn canary_start_and_stop_change_the_watched_set_and_a_restart_returns_to_canary_cpus() {
    let cfg = Config::parse("[watchdog]\nenabled = true\n").unwrap();
    let c = host_cpus();
    let mut w = watchdog_from(&cfg);
    w.check(base(), SystemTime::UNIX_EPOCH, &c, vec![]);
    let r = w.command(&Request::Start { cpus: "3".into() }, 1000, &c);
    assert!(r.ok);
    assert_eq!((r.watched.as_str(), r.running.as_str()), ("0-1,3", "0-1,3"));
    let r = w.command(&Request::Stop { cpus: "0".into() }, 1000, &c);
    assert_eq!((r.watched.as_str(), r.running.as_str()), ("1,3", "1,3"));
    assert!(!r.staleness.contains_key(&0), "a stopped CPU's staleness is dropped at once");
    assert!(!w.command(&Request::Start { cpus: "x".into() }, 1000, &c).ok);

    let mut status = StatusFile::new(std::env::temp_dir().join("unused.json"));
    status.push(Event::Watchdog(sample_event(0)));
    let snap = Snapshot { watched: Some(w.watched().clone()), staleness: w.staleness().clone(), ..Snapshot::default() };
    let state: serde_json::Value = serde_json::from_str(&status.render(&snap).unwrap()).unwrap();
    assert_eq!(state["watched"], "1,3");
    assert!(state["staleness"].get("0").is_none() && state["staleness"].get("1").is_some());

    assert_eq!(watchdog_from(&cfg).watched(), &cpus("0-1"), "a restart returns to canary_cpus");
}

#[test]
fn a_peer_that_is_not_permitted_is_refused_on_the_control_socket() {
    // A second account is needed to connect as somebody else, so the rule is tested as such.
    const OWN: u32 = 0;
    let none = || Err::<Vec<u32>, ()>(());
    assert!(admits(None, (0, 0), 501, none), "root");
    assert!(admits(None, (501, 20), 501, none), "the socket's owner");
    assert!(!admits(None, (502, 900), OWN, || Ok::<_, ()>(vec![900])), "no group configured");
    assert!(admits(Some(900), (502, 900), OWN, || -> Result<Vec<u32>, ()> { panic!("the primary group decided") }));
    assert!(admits(Some(900), (502, 20), OWN, || Ok::<_, ()>(vec![5, 900])), "a supplementary group");
    assert!(!admits(Some(900), (502, 20), OWN, || Ok::<_, ()>(vec![5])), "not a member");
    assert!(!admits(Some(900), (502, 20), OWN, none), "groups that cannot be read refuse");
}

fn sample_event(cpu: u32) -> WatchdogEvent {
    WatchdogEvent {
        host: "rt-host".into(),
        at: SystemTime::UNIX_EPOCH,
        cpu,
        kind: WatchdogKind::Starvation,
        staleness: Duration::from_secs(3),
        offenders: vec![],
        change: None,
        enforced: true,
    }
}

#[test]
fn the_status_file_is_replaced_atomically_and_holds_the_last_100_events() {
    use std::os::unix::fs::MetadataExt;
    let dir = tempfile::tempdir().unwrap();
    let mut status = StatusFile::new(dir.path().join("state.json"));
    let snap = Snapshot { mode: Mode::Report, allowed: cpus("2-3"), housekeeping: cpus("0-1"), ..Snapshot::default() };
    assert!(status.write(&snap).unwrap());
    let first = std::fs::metadata(status.path()).unwrap().ino();
    assert!(!status.write(&snap).unwrap(), "unchanged: not rewritten");
    for cpu in 0..105 {
        status.push(Event::Watchdog(sample_event(cpu)));
    }
    assert!(status.write(&snap).unwrap());
    assert_ne!(std::fs::metadata(status.path()).unwrap().ino(), first, "a new file renamed over the old one");
    let names: Vec<_> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(names, ["state.json"], "no temp file left");

    let state: serde_json::Value = serde_json::from_slice(&std::fs::read(status.path()).unwrap()).unwrap();
    assert_eq!(
        (state["mode"].as_str(), state["allowed"].as_str(), state["housekeeping"].as_str()),
        (Some("report"), Some("2-3"), Some("0-1"))
    );
    let events = state["events"].as_array().unwrap();
    assert_eq!(events.len(), 100);
    assert_eq!((events[0]["cpu"].as_u64(), events[99]["cpu"].as_u64()), (Some(5), Some(104)));
    assert_eq!((events[0]["type"].as_str(), events[0]["kind"].as_str()), (Some("watchdog"), Some("starvation")));
}

struct Failing;

impl Notifier for Failing {
    fn notify(&mut self, _ev: &Event) -> anyhow::Result<()> {
        anyhow::bail!("relay down")
    }

    fn staleness(&mut self, _per_cpu: &BTreeMap<u32, Duration>) -> anyhow::Result<()> {
        anyhow::bail!("disk full")
    }
}

#[test]
fn a_failing_notifier_never_blocks_the_watchdog() {
    let rec = Recorder::new(true);
    let clock = clock();
    let mut engine = Engine::new(
        settings(Mode::Enforce),
        env(fixture_procfs(), FakeSetter::default(), &clock, vec![Box::new(Failing), Box::new(rec.clone())]),
    );
    let act = FakeActuator::default();
    let mut sim = Sim::new(watchdog_settings(Mode::Enforce), "0", vec![rt(500, 0, ALICE)], &act);
    for _ in 0..12 {
        for ev in sim.step("") {
            engine.publish_watchdog(&ev);
        }
        engine.publish_staleness(sim.sentinel.staleness());
    }
    let got: Vec<WatchdogKind> = rec.watchdog.lock().unwrap().iter().map(|e| e.kind).collect();
    assert_eq!(got, [WatchdogKind::Starvation, WatchdogKind::Demoted]);
    assert_eq!(act.0.lock().unwrap().len(), 1, "the action was taken");
}

#[test]
fn watchdog_events_are_mailed_once_per_throttle_per_cpu_and_kind() {
    let clock = clock();
    let mail = Recorder::new(true);
    let metrics = Recorder::new(false);
    let mut engine = Engine::new(
        settings(Mode::Enforce),
        env(fixture_procfs(), FakeSetter::default(), &clock, vec![Box::new(mail.clone()), Box::new(metrics.clone())]),
    );
    let event = |cpu, kind| WatchdogEvent {
        host: "rt-host".into(),
        at: SystemTime::UNIX_EPOCH,
        cpu,
        kind,
        staleness: Duration::from_secs(5),
        offenders: Vec::new(),
        change: None,
        enforced: true,
    };
    let mailed =
        || -> Vec<(u32, WatchdogKind)> { mail.watchdog.lock().unwrap().iter().map(|e| (e.cpu, e.kind)).collect() };
    // A CPU that keeps starving and recovering, and a second one that starves.
    for _ in 0..5 {
        for (cpu, kind) in [(0, WatchdogKind::Starvation), (0, WatchdogKind::Recovered), (1, WatchdogKind::Starvation)]
        {
            engine.publish_watchdog(&event(cpu, kind));
        }
        clock.advance(Duration::from_secs(60));
    }
    assert_eq!(mailed(), [(0, WatchdogKind::Starvation), (0, WatchdogKind::Recovered), (1, WatchdogKind::Starvation)]);
    assert_eq!(metrics.watchdog.lock().unwrap().len(), 15, "metrics see every event");

    clock.advance(Duration::from_secs(3600));
    engine.publish_watchdog(&event(0, WatchdogKind::Starvation));
    assert_eq!(mailed().len(), 4);
}
