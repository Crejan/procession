//! Real kernel: a SCHED_FIFO thread pinned to a housekeeping CPU is moved, and
//! one that starves a canary is demoted.
//! Needs Linux, CAP_SYS_NICE and at least two online CPUs. Without them a test says SKIPPED, and fails when
//! PUSHER_TESTS_STRICT is set.
#![cfg(target_os = "linux")]

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use common::{Recorder, settings};
use p_roc::Root;
use p_usher::accounts::SystemAccounts;
use p_usher::decide::Exemptions;
use p_usher::engine::{Engine, Env, SystemSetter};
use p_usher::procfs::ProcFs;
use p_usher::throttle::SystemClock;
use p_usher::watchdog::system::{CanaryPool, SystemActuator, SystemLookup, sample};
use p_usher::watchdog::{Canaries, Check, Sentinel, SentinelEnv, WatchdogSettings};
use p_usher::{Action, CpuSet, Mode, Policy, WatchdogEvent, WatchdogKind, sys};

const CAP_SYS_NICE: u32 = 23;

fn has_cap_sys_nice() -> bool {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    status
        .lines()
        .find_map(|l| l.strip_prefix("CapEff:"))
        .and_then(|v| u64::from_str_radix(v.trim(), 16).ok())
        .is_some_and(|caps| caps & (1 << CAP_SYS_NICE) != 0)
}

fn skipped(why: &str) {
    eprintln!("SKIPPED: {why}");
    assert!(std::env::var_os("PUSHER_TESTS_STRICT").is_none(), "strict mode: a skipped test is a failure");
}

fn one(cpu: u32) -> CpuSet {
    [cpu].into_iter().collect()
}

#[test]
fn fifo_thread_on_housekeeping_cpu_is_moved() {
    if !has_cap_sys_nice() {
        skipped("needs CAP_SYS_NICE");
        return;
    }
    let procfs = ProcFs::system();
    let online = procfs.online_cpus().unwrap();
    if online.len() < 2 {
        skipped("needs two online CPUs");
        return;
    }
    let housekeeping_cpu = online.first().unwrap();
    let allowed_cpu = online.iter().last().unwrap();

    // A FIFO thread that sleeps in its loop, pinned to H.
    let stop = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel();
    let worker = {
        let stop = Arc::clone(&stop);
        thread::spawn(move || {
            sys::set_affinity(0, &one(housekeeping_cpu)).unwrap();
            sys::set_fifo(0, 1).unwrap();
            tx.send(sys::gettid()).unwrap();
            while !stop.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(5));
            }
        })
    };
    let tid = rx.recv().unwrap();
    let tgid = std::process::id() as i32;
    let t = procfs.read_thread(tgid, tid).unwrap().expect("thread is SCHED_FIFO");
    assert_eq!(t.policy, Policy::Fifo);
    assert_eq!(t.cpus, one(housekeeping_cpu));

    // Root (as the test may well run) must not be exempt here.
    let mut s = settings(Mode::Enforce);
    s.allowed_override = Some(one(allowed_cpu));
    s.exemptions = Exemptions::default();
    let rec = Recorder::new(false);
    let mut engine = Engine::new(
        s,
        Env {
            procfs: procfs.clone(),
            setter: Box::new(SystemSetter),
            clock: Arc::new(SystemClock),
            accounts: Box::new(SystemAccounts),
            notifiers: vec![Box::new(rec.clone())],
        },
    );
    assert!(engine.refresh_sets().unwrap().is_some());
    // Only our own thread: never touch other RT threads on the test host.
    let events = engine.process(vec![t]);

    stop.store(true, Ordering::Relaxed);
    let after = sys::get_affinity(tid);
    worker.join().unwrap();

    assert_eq!(events.len(), 1);
    assert_eq!(events[0].action, Action::Move);
    assert!(events[0].enforced);
    assert_eq!(events[0].cpus_after, one(allowed_cpu));
    assert_eq!(after.unwrap(), one(allowed_cpu));
    assert_eq!(rec.count(), 1);
}

/// A real canary on the first CPU, starved by a busy `SCHED_FIFO` thread of this test, is seen,
/// and the thread is demoted to `SCHED_OTHER`. Only this process's threads are looked at.
#[test]
fn a_starved_canary_gets_its_fifo_hog_demoted() {
    if !has_cap_sys_nice() {
        skipped("needs CAP_SYS_NICE");
        return;
    }
    let online = ProcFs::system().online_cpus().unwrap();
    if online.len() < 2 {
        skipped("needs two online CPUs");
        return;
    }
    let starved = online.first().unwrap();
    // The sentinel (this thread) runs elsewhere.
    sys::set_affinity(0, &one(online.iter().last().unwrap())).unwrap();

    let mut canaries = CanaryPool::new(Duration::from_millis(50));
    canaries.start(starved).unwrap();
    let s = WatchdogSettings {
        host: "test".into(),
        mode: Mode::Enforce,
        starvation_warn: Duration::from_millis(300),
        starvation_act: Duration::from_millis(600),
        irq_warn_percent: 100.0,
        irq_act_percent: 100.0,
        cooldown: Duration::from_secs(5),
        demote: true,
        irq_move: false,
        irq_target: None,
        ticks_per_second: sys::clock_ticks(),
        // Root (as the test may well run) must not be exempt here.
        exemptions: Exemptions::default(),
    };
    let mut sentinel = Sentinel::new(
        s,
        SentinelEnv {
            lookup: Box::new(SystemLookup { root: Root::system() }),
            actuator: Box::new(SystemActuator { root: Root::system() }),
            accounts: Box::new(SystemAccounts),
        },
    );

    let stop = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel();
    let hog = {
        let stop = Arc::clone(&stop);
        thread::spawn(move || {
            sys::set_affinity(0, &one(starved)).unwrap();
            sys::set_fifo(0, 1).unwrap();
            tx.send(sys::gettid()).unwrap();
            // Busy, and bounded: it ends after 15 s whatever happens.
            let deadline = Instant::now() + Duration::from_secs(15);
            while !stop.load(Ordering::Relaxed) && Instant::now() < deadline {
                std::hint::spin_loop();
            }
        })
    };
    let hog_tid = rx.recv().unwrap();

    let own = std::process::id() as i32;
    let (root, none, all) = (Root::system(), CpuSet::new(), online.clone());
    let mut events = Vec::new();
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(10)
        && !events.iter().any(|e: &WatchdogEvent| e.kind == WatchdogKind::Demoted)
    {
        thread::sleep(Duration::from_millis(100));
        let threads = sample(&root).into_iter().filter(|t| t.tgid == own).collect();
        events.extend(sentinel.check(Check {
            now: Instant::now(),
            at: SystemTime::now(),
            allowed: &none,
            housekeeping: &all,
            stamps: &canaries.stamps(),
            threads,
        }));
    }
    let policy = std::fs::read_to_string(format!("/proc/self/task/{hog_tid}/stat"))
        .ok()
        .and_then(|s| p_roc::task::parse_stat(&s).ok())
        .map(|s| s.policy);
    stop.store(true, Ordering::Relaxed);
    hog.join().unwrap();
    canaries.stop(starved);

    // A starvation, then the demotion. Not necessarily the first two events: a kernel that gives the canary a slice
    // between the two thresholds ends one episode and begins another.
    let demoted = events.iter().position(|e| e.kind == WatchdogKind::Demoted).expect("a demotion");
    assert!(events[..demoted].iter().any(|e| e.kind == WatchdogKind::Starvation), "{events:#?}");
    assert_eq!(events[demoted].subject().map(|o| o.tid), Some(hog_tid), "{events:#?}");
    assert_eq!(policy, Some(Policy::Other));
}
