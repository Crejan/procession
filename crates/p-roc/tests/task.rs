//! The thread scan and CPU readers against a fixture tree built in a temp dir.

use std::fs;
use std::path::Path;

use p_roc::{Policy, Root, cpus, task};

fn stat_line(pid: i32, comm: &str, policy: u32, prio: u32) -> String {
    // Fields 3..=52 after the comm; field 9 = flags, 40 = rt_priority, 41 = policy.
    let mut f = vec!["0".to_string(); 50];
    f[0] = "S".into();
    f[6] = "0".into(); // field 9
    f[37] = prio.to_string(); // field 40
    f[38] = policy.to_string(); // field 41
    format!("{pid} ({comm}) {}", f.join(" "))
}

fn task_dir(proc: &Path, pid: i32, stat: &str, status: Option<&str>) {
    let d = proc.join(pid.to_string()).join("task").join(pid.to_string());
    fs::create_dir_all(&d).unwrap();
    fs::write(d.join("stat"), stat).unwrap();
    if let Some(s) = status {
        fs::write(d.join("status"), s).unwrap();
    }
}

#[test]
fn scan_returns_rt_tasks_and_lists_unreadable_ones() {
    let t = tempfile::tempdir().unwrap();
    let (proc, sys) = (t.path().join("proc"), t.path().join("sys"));
    let status = "Tgid:\t10\nPid:\t10\nUid:\t1000\t1000\t1000\t1000\nGid:\t100\t100\t100\t100\nGroups:\t100 200\nCpus_allowed_list:\t0-3\n";
    task_dir(&proc, 10, &stat_line(10, "rt (loop)", 1, 50), Some(status));
    task_dir(&proc, 11, &stat_line(11, "normal", 0, 0), None); // not RT: status never read
    task_dir(&proc, 12, &stat_line(12, "nostatus", 2, 10), None); // RT but status missing: ENOENT, treated as exited, skipped silently
    task_dir(&proc, 13, "garbage", None);
    fs::create_dir_all(sys.join("devices/system/cpu")).unwrap();
    fs::write(sys.join("devices/system/cpu/online"), "0-7\n").unwrap();
    fs::write(sys.join("devices/system/cpu/isolated"), "\n").unwrap();
    let root = Root::new(&proc, &sys, t.path().join("dev"));

    let scan = task::rt_threads(&root).unwrap();
    assert_eq!(scan.items.len(), 1);
    let th = &scan.items[0];
    assert_eq!((th.tid, th.comm.as_str(), th.policy, th.rt_priority), (10, "rt (loop)", Policy::Fifo, 50));
    assert_eq!(th.groups, vec![100, 200]);
    assert_eq!(th.cpus.to_string(), "0-3");
    let mut bad: Vec<_> = scan.unreadable.iter().map(|u| u.source.as_str()).collect();
    bad.sort_unstable();
    assert_eq!(bad, ["13/13"]);

    assert_eq!(cpus::online(&root).unwrap().to_string(), "0-7");
    assert!(cpus::sysfs_isolated(&root).unwrap().is_empty());
    assert!(cpus::possible(&root).is_err());
}

#[test]
fn a_vanished_task_is_gone() {
    let t = tempfile::tempdir().unwrap();
    let root = Root::new(t.path(), t.path(), t.path());
    assert!(task::read_thread(&root, 1, 1).unwrap_err().is_gone());
}

#[test]
fn topology_gives_what_sysfs_has_and_none_for_what_it_lacks() {
    let t = tempfile::tempdir().unwrap();
    let cpu = t.path().join("devices/system/cpu");
    for (n, core, siblings) in [(0, "0", "0,2"), (2, "0", "0,2")] {
        let topo = cpu.join(format!("cpu{n}/topology"));
        fs::create_dir_all(&topo).unwrap();
        fs::write(topo.join("physical_package_id"), "1\n").unwrap();
        fs::write(topo.join("core_id"), core).unwrap();
        fs::write(topo.join("thread_siblings_list"), siblings).unwrap();
        fs::create_dir(cpu.join(format!("cpu{n}/node1"))).unwrap();
    }
    fs::create_dir_all(cpu.join("cpu3")).unwrap(); // online, no topology directory
    fs::write(cpu.join("online"), "0,2-3\n").unwrap();
    let topo = cpus::topology(&Root::new(t.path(), t.path(), t.path())).unwrap();
    let seen: Vec<_> = topo.iter().map(|c| (c.cpu, c.package, c.core, c.siblings.to_string(), c.node)).collect();
    assert_eq!(
        seen,
        [
            (0, Some(1), Some(0), "0,2".into(), Some(1)),
            (2, Some(1), Some(0), "0,2".into(), Some(1)),
            (3, None, None, String::new(), None)
        ]
    );
}

// Fixtures below are written by hand from the kernel's format, not captured on a host.

#[test]
fn status_keeps_all_four_uids_of_a_setuid_task() {
    let s = task::parse_status(
        "Name:\tsu\nTgid:\t7\nPid:\t7\nUid:\t1000\t0\t2000\t3000\nGid:\t100\t0\t200\t300\nCpus_allowed_list:\t0\n",
    )
    .unwrap();
    let ids = |real, effective, saved, filesystem| task::Ids { real, effective, saved, filesystem };
    assert_eq!((s.uids, s.gids), (ids(1000, 0, 2000, 3000), ids(100, 0, 200, 300)));
    assert_eq!((s.uid, s.gid), (1000, 100));
}

#[test]
fn a_uid_line_without_four_ids_is_an_error_naming_the_line() {
    let e = task::parse_status("Tgid:\t7\nPid:\t7\nUid:\t1000\t1000\t1000\nGid:\t1\t1\t1\t1\nCpus_allowed_list:\t0\n")
        .unwrap_err();
    assert!(e.to_string().starts_with("status: Uid:"), "{e}");
}

/// A full `stat` line, fields 1 to 52 (man 5 proc).
fn full_stat(pid: i32, comm: &str, flags: u32, nice: i32, start: u64, rt_prio: u32, policy: u32) -> String {
    let prio = if rt_prio > 0 { -1 - i64::from(rt_prio) } else { 20 + i64::from(nice) };
    format!(
        "{pid} ({comm}) S 1 {pid} {pid} 0 -1 {flags} 101 0 0 0 7 3 0 0 {prio} {nice} 1 0 {start} 8388608 200 \
         18446744073709551615 1 1 0 0 0 0 0 0 0 0 0 0 17 3 {rt_prio} {policy} 0 0 0 0 0 0 0 0 0 0 0\n"
    )
}

#[test]
fn start_time_is_field_22_counted_from_the_last_parenthesis() {
    assert_eq!(task::parse_start_time(&full_stat(42, "sleep", 0, 0, 123_456, 0, 0)).unwrap(), 123_456);
    let odd = task::parse_stat(&full_stat(43, "a) (b c", 0, 0, 98_765, 0, 0)).unwrap();
    assert_eq!((odd.comm.as_str(), odd.start_time), ("a) (b c", 98_765));
    assert!(task::parse_start_time("42 (sleep) S 1 42 42 0 -1 0 101 0 0 0 7 3 0 0 20 0 1 0").is_err());
}

#[test]
fn scheduling_is_read_for_a_non_realtime_task_too() {
    let t = tempfile::tempdir().unwrap();
    let proc = t.path().join("proc");
    task_dir(&proc, 20, &full_stat(20, "worker", 0, 5, 1000, 0, 0), None);
    task_dir(&proc, 21, &full_stat(21, "rt", 0, 0, 1001, 50, 1), None);
    let root = Root::new(&proc, t.path(), t.path());
    let sched = |tid| task::read_scheduling(&root, tid, tid);
    let other = task::Scheduling { policy: Policy::Other, rt_priority: 0, nice: 5 };
    assert_eq!(sched(20).unwrap(), other);
    assert_eq!(sched(21).unwrap(), task::Scheduling { policy: Policy::Fifo, rt_priority: 50, nice: 0 });
    fs::remove_dir_all(proc.join("20")).unwrap();
    assert!(sched(20).unwrap_err().is_gone());
}

#[test]
fn thread_facts_are_read_as_found_and_a_half_read_task_is_gone() {
    let t = tempfile::tempdir().unwrap();
    let proc = t.path().join("proc");
    let thread = |tgid: i32, tid: i32, stat: &str, status: Option<&str>| {
        let d = proc.join(tgid.to_string()).join("task").join(tid.to_string());
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("stat"), stat).unwrap();
        if let Some(s) = status {
            fs::write(d.join("status"), s).unwrap();
        }
    };
    let status = |tgid, tid, name: &str, uid: &str| {
        format!(
            "Name:\t{name}\nTgid:\t{tgid}\nPid:\t{tid}\nUid:\t{uid}\nGid:\t100\t100\t100\t100\nCpus_allowed_list:\t1-2\n"
        )
    };
    thread(
        30,
        31,
        &full_stat(31, "worker", 0x0040_0040, 5, 777, 0, 0),
        Some(&status(30, 31, "worker", "1000\t0\t0\t1000")),
    );
    thread(
        40,
        40,
        &full_stat(40, "stat name", task::PF_KTHREAD, 0, 5, 50, 1),
        Some(&status(40, 40, "status name", "0\t0\t0\t0")),
    );
    thread(50, 50, &full_stat(50, "half", 0, 0, 9, 0, 0), None);
    let root = Root::new(&proc, t.path(), t.path());

    let f = task::read_thread_facts(&root, 30, 31).unwrap();
    assert_eq!((f.tgid, f.tid, f.start_time, f.kthread), (30, 31, 777, false));
    assert_eq!(f.uids, task::Ids { real: 1000, effective: 0, saved: 0, filesystem: 1000 });
    assert_eq!(f.scheduling, task::Scheduling { policy: Policy::Other, rt_priority: 0, nice: 5 });
    assert_eq!(f.cpus.to_string(), "1-2");

    let k = task::read_thread_facts(&root, 40, 40).unwrap();
    assert_eq!((k.stat_comm.as_str(), k.status_name.as_str(), k.kthread), ("stat name", "status name", true));
    assert_eq!(k.scheduling, task::Scheduling { policy: Policy::Fifo, rt_priority: 50, nice: 0 });

    assert!(task::read_thread_facts(&root, 50, 50).unwrap_err().is_gone());
}

#[test]
fn a_user_thread_named_like_a_kernel_thread_is_a_user_thread() {
    assert_eq!(task::ThreadKind::of("irq/9-fake", false), task::ThreadKind::User);
    assert_eq!(task::ThreadKind::of("irq/9-acpi", true), task::ThreadKind::Irq);
    assert_eq!(task::ThreadKind::of("rcuop/3", true), task::ThreadKind::Rcu);
    assert_eq!(task::ThreadKind::of("kthreadd", true), task::ThreadKind::Kernel);
}
