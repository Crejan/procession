//! The thread table: `stat`, `status`, `sched`, and the scan of RT tasks.

use std::path::PathBuf;

use crate::cpuset::CpuSet;
use crate::error::Error;
use crate::root::{Root, Scan, Unreadable, numeric_entries, read};

/// `PF_KTHREAD` from `include/linux/sched.h`.
pub const PF_KTHREAD: u32 = 0x0020_0000;

/// Scheduling policy as reported in field 41 of `/proc/<tid>/stat`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Policy {
    /// `SCHED_OTHER`.
    Other,
    /// `SCHED_FIFO`.
    Fifo,
    /// `SCHED_RR`.
    Rr,
    /// `SCHED_BATCH`.
    Batch,
    /// `SCHED_IDLE`.
    Idle,
    /// `SCHED_DEADLINE`.
    Deadline,
    /// A number this version does not know.
    Unknown(u32),
}

/// The flag `sched_getscheduler` ORs into the policy number of a task whose children start at
/// `SCHED_OTHER`; Linux uapi value.
pub const SCHED_RESET_ON_FORK: u32 = 0x4000_0000;

#[cfg(target_os = "linux")]
const _: () = assert!(libc::SCHED_RESET_ON_FORK.cast_unsigned() == SCHED_RESET_ON_FORK);

impl Policy {
    /// From the kernel's number; [`SCHED_RESET_ON_FORK`] in it is ignored.
    #[must_use]
    pub fn from_raw(v: u32) -> Self {
        match v & !SCHED_RESET_ON_FORK {
            0 => Self::Other,
            1 => Self::Fifo,
            2 => Self::Rr,
            3 => Self::Batch,
            5 => Self::Idle,
            6 => Self::Deadline,
            v => Self::Unknown(v),
        }
    }

    /// `SCHED_FIFO` or `SCHED_RR`.
    #[must_use]
    pub fn is_rt(self) -> bool {
        matches!(self, Self::Fifo | Self::Rr)
    }
}

impl Policy {
    /// The short lowercase name used in JSON: `other`, `fifo`, `rr`, `batch`, `idle`, `deadline`.
    #[must_use]
    pub fn short(self) -> String {
        match self {
            Self::Other => "other".into(),
            Self::Fifo => "fifo".into(),
            Self::Rr => "rr".into(),
            Self::Batch => "batch".into(),
            Self::Idle => "idle".into(),
            Self::Deadline => "deadline".into(),
            Self::Unknown(v) => format!("unknown-{v}"),
        }
    }
}

impl Policy {
    /// The reverse of [`Policy::short`].
    #[must_use]
    pub fn from_short(s: &str) -> Option<Self> {
        Some(match s {
            "other" => Self::Other,
            "fifo" => Self::Fifo,
            "rr" => Self::Rr,
            "batch" => Self::Batch,
            "idle" => Self::Idle,
            "deadline" => Self::Deadline,
            s => Self::Unknown(s.strip_prefix("unknown-")?.parse().ok()?),
        })
    }
}

impl serde::Serialize for Policy {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.short())
    }
}

impl<'de> serde::Deserialize<'de> for Policy {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = <String as serde::Deserialize>::deserialize(d)?;
        Self::from_short(&s).ok_or_else(|| serde::de::Error::custom(format!("unknown policy {s:?}")))
    }
}

impl std::fmt::Display for Policy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Other => f.write_str("SCHED_OTHER"),
            Self::Fifo => f.write_str("SCHED_FIFO"),
            Self::Rr => f.write_str("SCHED_RR"),
            Self::Batch => f.write_str("SCHED_BATCH"),
            Self::Idle => f.write_str("SCHED_IDLE"),
            Self::Deadline => f.write_str("SCHED_DEADLINE"),
            Self::Unknown(v) => write!(f, "policy {v}"),
        }
    }
}

/// One task as read from `/proc/<tgid>/task/<tid>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadInfo {
    /// Thread group (process) id.
    pub tgid: i32,
    /// Thread id.
    pub tid: i32,
    /// `comm`.
    pub comm: String,
    /// Real uid: the person who started the work.
    pub uid: u32,
    /// Real primary gid.
    pub gid: u32,
    /// Supplementary groups (`Groups:`).
    pub groups: Vec<u32>,
    /// Scheduling policy.
    pub policy: Policy,
    /// Real-time priority (1-99; 0 for non-RT).
    pub rt_priority: u8,
    /// `PF_KTHREAD` set.
    pub kthread: bool,
    /// Allowed CPUs (`Cpus_allowed_list`).
    pub cpus: CpuSet,
}

/// The fields of `/proc/<pid>/stat` that are used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stat {
    /// Field 1.
    pub pid: i32,
    /// Field 2.
    pub comm: String,
    /// Field 3: `R`, `S`, `D`, `Z`, ...
    pub state: char,
    /// Field 4.
    pub ppid: i32,
    /// Field 9.
    pub flags: u32,
    /// Field 14, in clock ticks.
    pub utime: u64,
    /// Field 15, in clock ticks.
    pub stime: u64,
    /// Field 19.
    pub nice: i32,
    /// Field 22: start time in clock ticks since boot (see [`parse_start_time`]).
    pub start_time: u64,
    /// Field 39: the CPU the task last ran on.
    pub processor: u32,
    /// Field 40.
    pub rt_priority: u32,
    /// Field 41.
    pub policy: Policy,
}

fn num<T: std::str::FromStr>(what: &str, v: &str) -> Result<T, Error>
where
    T::Err: std::fmt::Display,
{
    v.parse().map_err(|e| Error::parse(what, e))
}

/// Parses `/proc/<pid>/stat`. The comm may contain spaces and parentheses, so
/// it spans from the first `(` to the last `)`.
///
/// # Errors
/// When a needed field is missing or not a number.
pub fn parse_stat(s: &str) -> Result<Stat, Error> {
    let open = s.find('(').ok_or_else(|| Error::parse("stat", "missing '('"))?;
    let close = s.rfind(')').ok_or_else(|| Error::parse("stat", "missing ')'"))?;
    let pid = num("stat: pid", s[..open].trim())?;
    let comm = s[open + 1..close].to_string();
    let rest: Vec<&str> = s[close + 1..].split_whitespace().collect();
    // rest[0] is field 3 (state), so field n (1-based, man 5 proc) is rest[n - 3].
    let field = |n: usize| -> Result<&str, Error> {
        rest.get(n - 3).copied().ok_or_else(|| Error::parse("stat", format!("missing field {n}")))
    };
    Ok(Stat {
        pid,
        comm,
        state: field(3)?.chars().next().unwrap_or('?'),
        ppid: num("stat: ppid", field(4)?)?,
        flags: num("stat: flags", field(9)?)?,
        utime: num("stat: utime", field(14)?)?,
        stime: num("stat: stime", field(15)?)?,
        nice: num("stat: nice", field(19)?)?,
        start_time: num("stat: starttime", field(22)?)?,
        processor: num("stat: processor", field(39)?)?,
        rt_priority: num("stat: rt_priority", field(40)?)?,
        policy: Policy::from_raw(num("stat: policy", field(41)?)?),
    })
}

/// Field 22 of `/proc/<pid>/stat`: the start time in clock ticks since boot. With the pid it names
/// one task within a boot; a reused pid has another.
///
/// # Errors
/// As [`parse_stat`].
pub fn parse_start_time(s: &str) -> Result<u64, Error> {
    parse_stat(s).map(|st| st.start_time)
}

/// The four ids of a `Uid:` or `Gid:` line of `/proc/<pid>/status`, in the kernel's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ids {
    /// Real: the account that started the work.
    pub real: u32,
    /// Effective: the one permission checks use.
    pub effective: u32,
    /// Saved set: the one the task may switch its effective id back to.
    pub saved: u32,
    /// Filesystem: the one file access checks use.
    pub filesystem: u32,
}

impl Ids {
    /// Parses the value of a `Uid:` or `Gid:` line; `what` names the line in the error.
    ///
    /// # Errors
    /// When the value is not exactly four numbers.
    pub fn parse(what: &str, value: &str) -> Result<Self, Error> {
        let v: Vec<&str> = value.split_whitespace().collect();
        let [real, effective, saved, filesystem] = v[..] else {
            return Err(Error::parse(what, format!("expected four ids, found {}", v.len())));
        };
        Ok(Self {
            real: num(what, real)?,
            effective: num(what, effective)?,
            saved: num(what, saved)?,
            filesystem: num(what, filesystem)?,
        })
    }
}

/// The fields of `/proc/<pid>/status` that are used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    /// `Tgid`.
    pub tgid: i32,
    /// `Pid`.
    pub pid: i32,
    /// `Name`, as the file prints it (the kernel escapes some characters here, not in `stat`).
    pub name: Option<String>,
    /// Real uid, the same as `uids.real`.
    pub uid: u32,
    /// Real gid, the same as `gids.real`.
    pub gid: u32,
    /// All four ids of `Uid:`.
    pub uids: Ids,
    /// All four ids of `Gid:`.
    pub gids: Ids,
    /// `Groups`.
    pub groups: Vec<u32>,
    /// `Cpus_allowed_list`.
    pub cpus_allowed: CpuSet,
    /// `voluntary_ctxt_switches` and `nonvoluntary_ctxt_switches`, when present.
    pub switches: Option<Switches>,
}

/// Parses `/proc/<pid>/status`.
///
/// # Errors
/// When a needed field is missing or malformed.
pub fn parse_status(s: &str) -> Result<Status, Error> {
    let (mut tgid, mut pid, mut name, mut uids, mut gids, mut groups, mut cpus) =
        (None, None, None, None, None, None, None);
    for line in s.lines() {
        let Some((key, value)) = line.split_once(':') else { continue };
        if key == "Name" {
            name = Some(value.strip_prefix('\t').unwrap_or(value).to_string());
            continue;
        }
        let value = value.trim();
        match key {
            "Tgid" => tgid = Some(num("status: Tgid", value)?),
            "Pid" => pid = Some(num("status: Pid", value)?),
            "Uid" => uids = Some(Ids::parse("status: Uid", value)?),
            "Gid" => gids = Some(Ids::parse("status: Gid", value)?),
            "Groups" => {
                groups =
                    Some(value.split_whitespace().map(|g| num("status: Groups", g)).collect::<Result<Vec<u32>, _>>()?);
            }
            "Cpus_allowed_list" => {
                cpus = Some(
                    CpuSet::parse_list(value)
                        .map_err(|source| Error::Cpus { what: "status: Cpus_allowed_list".into(), source })?,
                );
            }
            _ => {}
        }
    }
    let missing = |f: &str| Error::parse(format!("status: missing {f}"), "field absent");
    let uids: Ids = uids.ok_or_else(|| missing("Uid"))?;
    let gids: Ids = gids.ok_or_else(|| missing("Gid"))?;
    Ok(Status {
        tgid: tgid.ok_or_else(|| missing("Tgid"))?,
        pid: pid.ok_or_else(|| missing("Pid"))?,
        name,
        uid: uids.real,
        gid: gids.real,
        uids,
        gids,
        groups: groups.unwrap_or_default(),
        cpus_allowed: cpus.ok_or_else(|| missing("Cpus_allowed_list"))?,
        switches: parse_switches(s).ok(),
    })
}

/// The fields of `/proc/<pid>/sched` that are used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sched {
    /// `policy`.
    pub policy: Policy,
    /// Kernel-internal priority (`99 - rt_priority` for RT tasks).
    pub prio: i32,
}

/// Parses `/proc/<pid>/sched` (needs `CONFIG_SCHED_DEBUG`).
///
/// # Errors
/// When `policy` or `prio` is missing or malformed.
pub fn parse_sched(s: &str) -> Result<Sched, Error> {
    let (mut policy, mut prio) = (None, None);
    for line in s.lines() {
        let Some((key, value)) = line.split_once(':') else { continue };
        match key.trim() {
            "policy" => policy = Some(Policy::from_raw(num("sched: policy", value.trim())?)),
            "prio" => prio = Some(num("sched: prio", value.trim())?),
            _ => {}
        }
    }
    Ok(Sched {
        policy: policy.ok_or_else(|| Error::parse("sched: missing policy", "field absent"))?,
        prio: prio.ok_or_else(|| Error::parse("sched: missing prio", "field absent"))?,
    })
}

/// The `exe` link of a process, `None` when it cannot be read.
#[must_use]
pub fn exe(root: &Root, tgid: i32) -> Option<PathBuf> {
    std::fs::read_link(root.proc.join(tgid.to_string()).join("exe")).ok()
}

/// Reads one task. Returns `None` for tasks that are neither RT nor
/// `SCHED_DEADLINE`, so `status` is only read for the few that matter.
///
/// # Errors
/// When the task cannot be read (see [`Error::is_gone`]) or parsed.
pub fn read_thread(root: &Root, tgid: i32, tid: i32) -> Result<Option<ThreadInfo>, Error> {
    let dir = root.proc.join(tgid.to_string()).join("task").join(tid.to_string());
    let stat = parse_stat(&read(&dir.join("stat"))?)?;
    if !stat.policy.is_rt() && stat.policy != Policy::Deadline {
        return Ok(None);
    }
    let status = parse_status(&read(&dir.join("status"))?)?;
    Ok(Some(ThreadInfo {
        tgid,
        tid,
        comm: stat.comm,
        uid: status.uid,
        gid: status.gid,
        groups: status.groups,
        policy: stat.policy,
        rt_priority: u8::try_from(stat.rt_priority).unwrap_or(u8::MAX),
        kthread: stat.flags & PF_KTHREAD != 0,
        cpus: status.cpus_allowed,
    }))
}

/// How a task is scheduled, whatever its policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scheduling {
    /// `stat` field 41.
    pub policy: Policy,
    /// `stat` field 40 for `SCHED_FIFO` and `SCHED_RR`; 0 for any other policy.
    pub rt_priority: u8,
    /// `stat` field 19, -20 to 19. A soft `RLIMIT_NICE` of L, as [`crate::limits::Limits::nice`] gives it raw,
    /// lets an unprivileged caller lower the nice value down to 20 - L.
    pub nice: i32,
}

impl Stat {
    /// The scheduling fields.
    #[must_use]
    pub fn scheduling(&self) -> Scheduling {
        let rt_priority = if self.policy.is_rt() { u8::try_from(self.rt_priority).unwrap_or(u8::MAX) } else { 0 };
        Scheduling { policy: self.policy, rt_priority, nice: self.nice }
    }
}

/// The scheduling of any task, realtime or not, from its `stat` alone. Beside [`read_thread`], which
/// returns `None` for a task that is neither realtime nor `SCHED_DEADLINE`.
///
/// # Errors
/// When `stat` cannot be read (see [`Error::is_gone`]) or parsed.
pub fn read_scheduling(root: &Root, tgid: i32, tid: i32) -> Result<Scheduling, Error> {
    Ok(parse_stat(&read(&task_dir(root, tgid, tid).join("stat"))?)?.scheduling())
}

/// What is known of one task for a decision about it, each field named with the file and field it
/// came from. A plain record: it decides nothing, and fields that may disagree are kept apart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadFacts {
    /// The thread group asked for: the `<tgid>` of `/proc/<tgid>/task/<tid>`.
    pub tgid: i32,
    /// The thread asked for.
    pub tid: i32,
    /// `status` `Uid:`.
    pub uids: Ids,
    /// `stat` field 22, clock ticks since boot.
    pub start_time: u64,
    /// `stat` field 2.
    pub stat_comm: String,
    /// `status` `Name:`.
    pub status_name: String,
    /// `stat` fields 41, 40 and 19.
    pub scheduling: Scheduling,
    /// `status` `Cpus_allowed_list`.
    pub cpus: CpuSet,
    /// `stat` field 9 has `PF_KTHREAD`.
    pub kthread: bool,
}

/// Reads `stat`, then `status`, then `stat` again, of `/proc/<tgid>/task/<tid>`, and builds the record
/// from the first `stat`. A start time that differs between the two `stat` reads means the tid was
/// reused in between, and is the gone error, so a record is never mixed from two tasks. The task can
/// still die or be replaced after the record is returned: a caller compares the start time again when
/// it acts.
///
/// # Errors
/// When a file cannot be read: [`Error::is_gone`] holds when the task vanished or was replaced at any
/// read, for the whole record. When a file cannot be parsed, or `status` has no `Name:`.
pub fn read_thread_facts(root: &Root, tgid: i32, tid: i32) -> Result<ThreadFacts, Error> {
    let dir = task_dir(root, tgid, tid);
    let stat_path = dir.join("stat");
    let first = read(&stat_path)?;
    let status = read(&dir.join("status"))?;
    let again = read(&stat_path)?;
    thread_facts(tgid, tid, &stat_path, &first, &status, &again)
}

/// [`read_thread_facts`] on texts already read; `stat_path` only names the file in the gone error.
fn thread_facts(
    tgid: i32,
    tid: i32,
    stat_path: &std::path::Path,
    first: &str,
    status: &str,
    again: &str,
) -> Result<ThreadFacts, Error> {
    let stat = parse_stat(first)?;
    let status = parse_status(status)?;
    if parse_stat(again)?.start_time != stat.start_time {
        return Err(Error::io(stat_path, std::io::Error::from_raw_os_error(libc::ESRCH)));
    }
    Ok(ThreadFacts {
        tgid,
        tid,
        uids: status.uids,
        start_time: stat.start_time,
        scheduling: stat.scheduling(),
        kthread: stat.flags & PF_KTHREAD != 0,
        stat_comm: stat.comm,
        status_name: status.name.ok_or_else(|| Error::parse("status: missing Name", "field absent"))?,
        cpus: status.cpus_allowed,
    })
}

/// All RT and `SCHED_DEADLINE` tasks. Tasks that vanish mid-scan are
/// skipped silently; unreadable or unparsable ones are listed in
/// [`Scan::unreadable`].
///
/// # Errors
/// When the process list itself cannot be read.
pub fn rt_threads(root: &Root) -> Result<Scan<ThreadInfo>, Error> {
    walk(root, |tgid, tid| read_thread(root, tgid, tid))
}

/// Calls `read` for every thread of every process: `Ok(None)` skips it, a thread that is gone is
/// skipped silently, any other error is listed.
fn walk<T>(root: &Root, mut read: impl FnMut(i32, i32) -> Result<Option<T>, Error>) -> Result<Scan<T>, Error> {
    let mut out = Scan::default();
    for tgid in numeric_entries(&root.proc)? {
        let Ok(tids) = numeric_entries(&root.proc.join(tgid.to_string()).join("task")) else { continue };
        for tid in tids {
            match read(tgid, tid) {
                Ok(Some(t)) => out.items.push(t),
                Ok(None) => {}
                Err(e) if e.is_gone() => {}
                Err(e) => out.unreadable.push(Unreadable::new(format!("{tgid}/{tid}"), &e)),
            }
        }
    }
    Ok(out)
}

/// One thread as `procs` and `sched` need it: `stat` for every thread,
/// `status` only for those `keep` accepted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Task {
    /// Thread group id.
    pub tgid: i32,
    /// Thread id.
    pub tid: i32,
    /// What `stat` says.
    pub stat: Stat,
    /// What `status` says.
    pub status: Status,
}

impl Task {
    /// `PF_KTHREAD` set.
    #[must_use]
    pub fn kthread(&self) -> bool {
        self.stat.flags & PF_KTHREAD != 0
    }
}

/// Scans every thread of every process. `keep` sees each thread's `stat`
/// and decides whether `status` is read and the thread returned, so a scan
/// for a few threads does not read the files of thousands. Threads that exit
/// mid-scan are skipped silently; unreadable or unparsable ones are listed.
///
/// # Errors
/// When the process list itself cannot be read.
pub fn scan(root: &Root, keep: impl Fn(&Stat) -> bool) -> Result<Scan<Task>, Error> {
    walk(root, |tgid, tid| read_task(root, tgid, tid, &keep))
}

fn task_dir(root: &Root, tgid: i32, tid: i32) -> PathBuf {
    root.proc.join(tgid.to_string()).join("task").join(tid.to_string())
}

/// `stat` of one thread, taken for rates: two samples of the same thread give its CPU share.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sample {
    /// Thread group id.
    pub tgid: i32,
    /// Thread id.
    pub tid: i32,
    /// What `stat` says.
    pub stat: Stat,
}

/// `stat` of every thread of every process, nothing else, so a scan every half second stays cheap.
///
/// # Errors
/// When the process list itself cannot be read.
pub fn samples(root: &Root) -> Result<Scan<Sample>, Error> {
    walk(root, |tgid, tid| {
        Ok(Some(Sample { tgid, tid, stat: parse_stat(&read(&task_dir(root, tgid, tid).join("stat"))?)? }))
    })
}

/// `status` of one thread.
///
/// # Errors
/// When it cannot be read (see [`Error::is_gone`]) or parsed.
pub fn read_status(root: &Root, tgid: i32, tid: i32) -> Result<Status, Error> {
    parse_status(&read(&task_dir(root, tgid, tid).join("status"))?)
}

/// The share of one CPU, in percent, that a thread ran between two samples `elapsed` apart, from
/// `utime + stime` in clock ticks (`ticks_per_second`, see [`crate::sys::clock_ticks`]). `None` when
/// no time passed or the counters went backwards (the tid was reused).
#[must_use]
pub fn cpu_percent(before: &Stat, after: &Stat, elapsed: std::time::Duration, ticks_per_second: u64) -> Option<f64> {
    let ran = (after.utime + after.stime).checked_sub(before.utime + before.stime)?;
    let window = elapsed.as_secs_f64() * ticks_per_second as f64;
    (window > 0.0).then(|| ran as f64 * 100.0 / window)
}

fn read_task(root: &Root, tgid: i32, tid: i32, keep: &impl Fn(&Stat) -> bool) -> Result<Option<Task>, Error> {
    let dir = task_dir(root, tgid, tid);
    let stat = parse_stat(&read(&dir.join("stat"))?)?;
    if !keep(&stat) {
        return Ok(None);
    }
    let status = parse_status(&read(&dir.join("status"))?)?;
    Ok(Some(Task { tgid, tid, stat, status }))
}

/// `schedstat` of a thread: ns on CPU, ns waiting, timeslices run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SchedStat {
    /// Time spent on the CPU, ns.
    pub run_ns: u64,
    /// Time spent waiting on a runqueue, ns.
    pub wait_ns: u64,
    /// Number of timeslices.
    pub slices: u64,
}

/// Parses `/proc/<pid>/schedstat`.
///
/// # Errors
/// When it does not hold three numbers.
pub fn parse_schedstat(s: &str) -> Result<SchedStat, Error> {
    let v: Vec<&str> = s.split_whitespace().collect();
    let [a, b, c] = v[..] else { return Err(Error::parse("schedstat", "expected three fields")) };
    Ok(SchedStat { run_ns: num("schedstat", a)?, wait_ns: num("schedstat", b)?, slices: num("schedstat", c)? })
}

/// Context switches of a thread from `status`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Switches {
    /// `voluntary_ctxt_switches`.
    pub voluntary: u64,
    /// `nonvoluntary_ctxt_switches`.
    pub involuntary: u64,
}

/// Parses the context switch counters out of `/proc/<pid>/status`.
///
/// # Errors
/// When either counter is missing or not a number.
pub fn parse_switches(s: &str) -> Result<Switches, Error> {
    let (mut v, mut n) = (None, None);
    for line in s.lines() {
        let Some((key, value)) = line.split_once(':') else { continue };
        match key {
            "voluntary_ctxt_switches" => v = Some(num("status: voluntary_ctxt_switches", value.trim())?),
            "nonvoluntary_ctxt_switches" => n = Some(num("status: nonvoluntary_ctxt_switches", value.trim())?),
            _ => {}
        }
    }
    match (v, n) {
        (Some(voluntary), Some(involuntary)) => Ok(Switches { voluntary, involuntary }),
        _ => Err(Error::parse("status: context switches", "field absent")),
    }
}

/// What a thread is, from its `comm` and the kthread flag.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ThreadKind {
    /// Not a kernel thread.
    User,
    /// A kernel thread of no other kind.
    Kernel,
    /// `kworker/...`.
    Kworker,
    /// `irq/<n>-<name>`.
    Irq,
    /// Another thread with `softirq` in its name.
    Softirq,
    /// `ksoftirqd/<cpu>`.
    Ksoftirqd,
    /// `rcu_...`, `rcuo...`.
    Rcu,
    /// `migration/<cpu>`.
    Migration,
}

impl ThreadKind {
    /// The kind of a thread named `comm`. A user thread is `User` whatever its name.
    #[must_use]
    pub fn of(comm: &str, kthread: bool) -> Self {
        if !kthread {
            Self::User
        } else if comm.starts_with("irq/") {
            Self::Irq
        } else if comm.starts_with("kworker/") || comm == "kworker" {
            Self::Kworker
        } else if comm.starts_with("ksoftirqd/") {
            Self::Ksoftirqd
        } else if comm.starts_with("migration/") {
            Self::Migration
        } else if comm.starts_with("rcu_") || comm.starts_with("rcuo") {
            Self::Rcu
        } else if comm.contains("softirq") {
            Self::Softirq
        } else {
            Self::Kernel
        }
    }

    /// The lowercase name used in JSON and in filters.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Kernel => "kernel",
            Self::Kworker => "kworker",
            Self::Irq => "irq",
            Self::Softirq => "softirq",
            Self::Ksoftirqd => "ksoftirqd",
            Self::Rcu => "rcu",
            Self::Migration => "migration",
        }
    }
}

impl serde::Serialize for ThreadKind {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.name())
    }
}

/// The IRQ number of an IRQ thread, from a comm such as `irq/125-lan0-TxRx-0`.
#[must_use]
pub fn irq_thread(comm: &str) -> Option<(u32, &str)> {
    let rest = comm.strip_prefix("irq/")?;
    let (n, name) = rest.split_once('-')?;
    Some((n.parse().ok()?, name))
}

/// The pids whose `comm` is exactly `comm` (for example `irqbalance`).
///
/// # Errors
/// When the process list cannot be read.
pub fn pids_with_comm(root: &Root, comm: &str) -> Result<Vec<i32>, Error> {
    Ok(numeric_entries(&root.proc)?
        .into_iter()
        .filter(|pid| {
            crate::text::read_to_string(root.proc.join(pid.to_string()).join("comm"))
                .is_ok_and(|c| c.trim_end() == comm)
        })
        .collect())
}

/// The counters of `/proc/<pid>/sched` (needs `CONFIG_SCHED_DEBUG`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SchedCounters {
    /// `nr_switches`.
    pub switches: Option<u64>,
    /// `nr_voluntary_switches`.
    pub voluntary: Option<u64>,
    /// `nr_involuntary_switches`.
    pub involuntary: Option<u64>,
    /// `se.nr_migrations`.
    pub migrations: Option<u64>,
}

/// Picks the counters out of `/proc/<pid>/sched`; absent keys stay `None`.
#[must_use]
pub fn parse_sched_counters(s: &str) -> SchedCounters {
    let mut c = SchedCounters::default();
    for line in s.lines() {
        let Some((k, v)) = line.split_once(':') else { continue };
        let Ok(v) = v.trim().parse::<u64>() else { continue };
        match k.trim() {
            "nr_switches" => c.switches = Some(v),
            "nr_voluntary_switches" => c.voluntary = Some(v),
            "nr_involuntary_switches" => c.involuntary = Some(v),
            "se.nr_migrations" => c.migrations = Some(v),
            _ => {}
        }
    }
    c
}

/// What `sched` reads of one thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Counters {
    /// `schedstat`.
    pub schedstat: SchedStat,
    /// `sched`; `None` without `CONFIG_SCHED_DEBUG` or when unreadable.
    pub sched: Option<SchedCounters>,
}

/// Reads `schedstat` (required) and `sched` (optional) of a thread.
///
/// # Errors
/// When `schedstat` cannot be read or parsed.
pub fn read_counters(root: &Root, tgid: i32, tid: i32) -> Result<Counters, Error> {
    let dir = root.proc.join(tgid.to_string()).join("task").join(tid.to_string());
    let schedstat = parse_schedstat(&read(&dir.join("schedstat"))?)?;
    let sched = read(&dir.join("sched")).ok().map(|s| parse_sched_counters(&s));
    Ok(Counters { schedstat, sched })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sched_counters_and_schedstat() {
        let c = parse_sched_counters(
            "t (1, 1)\nnr_switches                      :               42\nnr_voluntary_switches            :               40\nse.nr_migrations                 :                3\n",
        );
        assert_eq!((c.switches, c.voluntary, c.involuntary, c.migrations), (Some(42), Some(40), None, Some(3)));
        assert_eq!(parse_schedstat("10 20 3\n").unwrap(), SchedStat { run_ns: 10, wait_ns: 20, slices: 3 });
        assert!(parse_schedstat("10 20").is_err());
        assert_eq!(irq_thread("irq/125-lan0-TxRx-0"), Some((125, "lan0-TxRx-0")));
        assert_eq!(irq_thread("kworker/0:1"), None);
    }

    #[test]
    fn a_tid_reused_between_the_reads_is_reported_as_gone_not_mixed() {
        // Hand-written from the kernel's format; field 22 is the start time.
        let stat = |comm: &str, start: u64| {
            format!(
                "9 ({comm}) S 1 9 9 0 -1 0 1 0 0 0 0 0 0 0 20 0 1 0 {start} 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 17 0 0 0 0\n"
            )
        };
        let status = "Name:\tnew\nTgid:\t9\nPid:\t9\nUid:\t0\t0\t0\t0\nGid:\t0\t0\t0\t0\nCpus_allowed_list:\t0\n";
        let path = std::path::Path::new("9/task/9/stat");
        let reused = thread_facts(9, 9, path, &stat("old", 100), status, &stat("new", 200)).unwrap_err();
        assert!(reused.is_gone(), "{reused}");
        let same = thread_facts(9, 9, path, &stat("old", 100), status, &stat("old", 100)).unwrap();
        assert_eq!((same.start_time, same.stat_comm.as_str()), (100, "old"));
    }

    #[test]
    fn cpu_percent_of_a_reused_tid_is_none_not_a_huge_share() {
        let st = |ticks| {
            parse_stat(&format!(
                "7 (t) R 1 1 1 0 -1 0 0 0 0 0 {ticks} 0 0 0 20 0 1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 3 0 0"
            ))
            .unwrap()
        };
        let s = std::time::Duration::from_secs(1);
        assert_eq!(cpu_percent(&st(100), &st(150), s, 100), Some(50.0));
        assert_eq!(cpu_percent(&st(150), &st(100), s, 100), None);
    }
}

/// The argument vector of a process (`/proc/<pid>/cmdline`); `None` for a
/// kernel thread, an empty command line or an unreadable one.
#[must_use]
pub fn cmdline(root: &Root, pid: i32) -> Option<Vec<String>> {
    let raw = std::fs::read(root.proc.join(pid.to_string()).join("cmdline")).ok()?;
    let args: Vec<String> = raw.split(|b| *b == 0).filter(|a| !a.is_empty()).map(crate::text::from_bytes).collect();
    (!args.is_empty()).then_some(args)
}

/// Every thread of one process, with `stat` and `status`.
///
/// # Errors
/// When the process does not exist or its `task` directory cannot be read.
pub fn process_tasks(root: &Root, tgid: i32) -> Result<Scan<Task>, Error> {
    let mut out = Scan::default();
    for tid in numeric_entries(&root.proc.join(tgid.to_string()).join("task"))? {
        match read_task(root, tgid, tid, &|_: &Stat| true) {
            Ok(Some(t)) => out.items.push(t),
            Ok(None) => {}
            Err(e) if e.is_gone() => {}
            Err(e) => out.unreadable.push(Unreadable::new(format!("{tgid}/{tid}"), &e)),
        }
    }
    Ok(out)
}

/// Memory of a process from `/proc/<pid>/status`, in kB.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Vm {
    /// `VmRSS`.
    pub rss_kb: u64,
    /// `VmLck`.
    pub locked_kb: u64,
}

/// Parses `VmRSS` and `VmLck`; `None` for a kernel thread, which has neither.
#[must_use]
pub fn parse_vm(s: &str) -> Option<Vm> {
    let kb = |key: &str| -> Option<u64> {
        s.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix(':')?.split_whitespace().next()?.parse().ok())
    };
    Some(Vm { rss_kb: kb("VmRSS")?, locked_kb: kb("VmLck").unwrap_or(0) })
}

/// The system call a thread is blocked in, from `/proc/<pid>/task/<tid>/syscall`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Syscall {
    /// The syscall number (architecture specific).
    pub nr: i64,
    /// The six arguments.
    pub args: [u64; 6],
}

/// Parses the `syscall` file: `running` and `-1 sp pc` mean not in a syscall.
#[must_use]
pub fn parse_syscall(s: &str) -> Option<Syscall> {
    let mut f = s.split_whitespace();
    let nr: i64 = f.next()?.parse().ok()?;
    if nr < 0 {
        return None;
    }
    let mut args = [0u64; 6];
    for a in &mut args {
        *a = u64::from_str_radix(f.next()?.trim_start_matches("0x"), 16).ok()?;
    }
    Some(Syscall { nr, args })
}

#[cfg(test)]
mod more_tests {
    use super::*;

    #[test]
    fn vm_and_syscall() {
        assert_eq!(parse_vm("VmRSS:\t  2048 kB\nVmLck:\t   512 kB\n"), Some(Vm { rss_kb: 2048, locked_kb: 512 }));
        assert_eq!(parse_vm("Name:\tkthreadd\n"), None);
        let s = parse_syscall("230 0x0 0x0 0x7ffd 0x0 0x0 0x0 0x7ffc 0x7f00\n").unwrap();
        assert_eq!((s.nr, s.args[0], s.args[2]), (230, 0, 0x7ffd));
        assert_eq!(parse_syscall("running"), None);
        assert_eq!(parse_syscall("-1 0x7ffc 0x7f00"), None);
    }
}
