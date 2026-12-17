//! The writers: affinity, scheduler policy, nice, IRQ affinity, memory locking, and the interface
//! knobs of [`crate::ifctl`] (ring, rx coalescing, admin state). The syscalls are
//! Linux only; elsewhere they return `Unsupported` so the crate still builds and its pure parts can
//! be tested. The IRQ affinity is a file under the [`Root`], so it is written on any OS.
//!
//! [`Knobs`] is what a [`crate::change::Change`] and the ledger read and write through:
//! [`SystemKnobs`] on the live host, [`FakeKnobs`] in tests.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use crate::cpuset::CpuSet;
use crate::root::Root;
use crate::task::{self, Policy};

#[cfg(target_os = "linux")]
mod imp {
    use std::io;
    use std::mem::size_of;

    use libc::c_ulong;

    use crate::cpuset::CpuSet;

    const BITS: usize = c_ulong::BITS as usize;

    fn check(r: libc::c_int) -> io::Result<()> {
        if r == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
    }

    pub fn set_affinity(tid: i32, cpus: &CpuSet) -> io::Result<()> {
        // A mask sized to the highest CPU, so hosts beyond CPU_SETSIZE work too.
        let words = cpus.iter().max().map_or(1, |m| m as usize / BITS + 1);
        let mut mask = vec![0 as c_ulong; words];
        for cpu in cpus.iter() {
            mask[cpu as usize / BITS] |= (1 as c_ulong) << (cpu as usize % BITS);
        }
        check(unsafe { libc::sched_setaffinity(tid, mask.len() * size_of::<c_ulong>(), mask.as_ptr().cast()) })
    }

    pub fn get_affinity(tid: i32) -> io::Result<CpuSet> {
        let mut mask = vec![0 as c_ulong; 8192 / BITS];
        check(unsafe { libc::sched_getaffinity(tid, mask.len() * size_of::<c_ulong>(), mask.as_mut_ptr().cast()) })?;
        Ok((0..mask.len() * BITS)
            .filter(|cpu| mask[cpu / BITS] & ((1 as c_ulong) << (cpu % BITS)) != 0)
            .map(|cpu| cpu as u32)
            .collect())
    }

    pub fn set_scheduler(tid: i32, policy: libc::c_int, priority: u8) -> io::Result<()> {
        let mut param: libc::sched_param = unsafe { std::mem::zeroed() };
        param.sched_priority = priority.into();
        check(unsafe { libc::sched_setscheduler(tid, policy, &param) })
    }

    pub fn get_scheduler(tid: i32) -> io::Result<libc::c_int> {
        // SAFETY: sched_getscheduler takes only an id.
        let r = unsafe { libc::sched_getscheduler(tid) };
        if r < 0 { Err(io::Error::last_os_error()) } else { Ok(r) }
    }

    pub fn set_fifo(tid: i32, priority: u8) -> io::Result<()> {
        set_scheduler(tid, libc::SCHED_FIFO, priority)
    }

    pub fn set_normal(tid: i32) -> io::Result<()> {
        set_scheduler(tid, libc::SCHED_OTHER, 0)
    }

    pub fn set_nice(tid: i32, nice: i8) -> io::Result<()> {
        // On Linux `PRIO_PROCESS` with a tid addresses that one thread.
        let who = libc::id_t::try_from(tid).map_err(|_| io::Error::from_raw_os_error(libc::ESRCH))?;
        check(unsafe { libc::setpriority(libc::PRIO_PROCESS, who, nice.into()) })
    }

    pub fn mlockall() -> io::Result<()> {
        check(unsafe { libc::mlockall(libc::MCL_CURRENT | libc::MCL_FUTURE) })
    }

    pub fn gettid() -> i32 {
        unsafe { libc::syscall(libc::SYS_gettid) as i32 }
    }

    pub fn die_with_parent(parent: u32, signal: i32) -> io::Result<()> {
        // SAFETY: prctl with an integer argument; getppid has no preconditions.
        check(unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, signal as c_ulong) })?;
        // A parent that died before the prctl is never reported.
        if unsafe { libc::getppid() }.cast_unsigned() == parent {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(libc::ESRCH))
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod imp {
    use std::io;

    use crate::cpuset::CpuSet;

    fn unsupported<T>() -> io::Result<T> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn set_affinity(_tid: i32, _cpus: &CpuSet) -> io::Result<()> {
        unsupported()
    }

    pub fn get_affinity(_tid: i32) -> io::Result<CpuSet> {
        unsupported()
    }

    pub fn set_fifo(_tid: i32, _priority: u8) -> io::Result<()> {
        unsupported()
    }

    pub fn set_normal(_tid: i32) -> io::Result<()> {
        unsupported()
    }

    pub fn set_scheduler(_tid: i32, _policy: libc::c_int, _priority: u8) -> io::Result<()> {
        unsupported()
    }

    pub fn get_scheduler(_tid: i32) -> io::Result<libc::c_int> {
        unsupported()
    }

    pub fn die_with_parent(_parent: u32, _signal: i32) -> io::Result<()> {
        unsupported()
    }

    pub fn set_nice(_tid: i32, _nice: i8) -> io::Result<()> {
        unsupported()
    }

    pub fn mlockall() -> io::Result<()> {
        unsupported()
    }

    pub fn gettid() -> i32 {
        0
    }
}

/// `sched_setaffinity(tid, cpus)`.
pub fn set_affinity(tid: i32, cpus: &CpuSet) -> io::Result<()> {
    imp::set_affinity(tid, cpus)
}

/// `sched_getaffinity(tid)`.
pub fn get_affinity(tid: i32) -> io::Result<CpuSet> {
    imp::get_affinity(tid)
}

/// `SCHED_FIFO` at `priority` for `tid` (0 = calling thread).
pub fn set_fifo(tid: i32, priority: u8) -> io::Result<()> {
    imp::set_fifo(tid, priority)
}

/// `SCHED_OTHER` for `tid` (0 = calling thread).
pub fn set_normal(tid: i32) -> io::Result<()> {
    imp::set_normal(tid)
}

/// `sched_setscheduler` for `tid`: `other`, `batch` and `idle` take priority 0, `fifo` and `rr` 1 to 99.
/// `deadline` has three parameters this call does not carry and is `Unsupported`. A
/// `SCHED_RESET_ON_FORK` the thread carries is kept; reading it is part of the call.
pub fn set_policy(tid: i32, policy: Policy, priority: u8) -> io::Result<()> {
    // The kernel's numbers, as `Policy::from_raw` reads them.
    let raw = match policy {
        Policy::Other => 0,
        Policy::Fifo => 1,
        Policy::Rr => 2,
        Policy::Batch => 3,
        Policy::Idle => 5,
        Policy::Deadline | Policy::Unknown(_) => return Err(io::ErrorKind::Unsupported.into()),
    };
    imp::set_scheduler(tid, keep_reset_on_fork(raw, imp::get_scheduler(tid)?), priority)
}

/// `policy` with the `SCHED_RESET_ON_FORK` bit of `live`, a `sched_getscheduler` result.
fn keep_reset_on_fork(policy: libc::c_int, live: libc::c_int) -> libc::c_int {
    policy | (live & task::SCHED_RESET_ON_FORK.cast_signed())
}

/// The nice value of `tid` (0 = calling thread).
pub fn set_nice(tid: i32, nice: i8) -> io::Result<()> {
    imp::set_nice(tid, nice)
}

/// Writes `cpus` to `/proc/irq/<irq>/smp_affinity_list` under `root`.
pub fn set_irq_affinity(root: &Root, irq: u32, cpus: &CpuSet) -> io::Result<()> {
    std::fs::write(root.proc.join("irq").join(irq.to_string()).join("smp_affinity_list"), format!("{cpus}\n"))
}

/// Clock ticks per second (`sysconf(_SC_CLK_TCK)`), the unit of `utime` and `stime`; 100 if it cannot be read.
#[must_use]
pub fn clock_ticks() -> u64 {
    // SAFETY: sysconf has no preconditions.
    u64::try_from(unsafe { libc::sysconf(libc::_SC_CLK_TCK) }).ok().filter(|t| *t > 0).unwrap_or(100)
}

pub fn mlockall() -> io::Result<()> {
    imp::mlockall()
}

pub fn gettid() -> i32 {
    imp::gettid()
}

/// For a child between `fork` and `exec` (`CommandExt::pre_exec`): the kernel sends `signal` when the
/// thread that spawned it ends (`PR_SET_PDEATHSIG`). `parent` is the spawner's pid, read before the
/// fork; a parent already gone is an error, so the spawn fails instead of leaving an orphan. The
/// kernel clears the setting when the child executes a set-uid binary or one with file capabilities.
pub fn die_with_parent(parent: u32, signal: i32) -> io::Result<()> {
    imp::die_with_parent(parent, signal)
}

/// `kill(pid, signal)`.
pub fn signal(pid: i32, signal: i32) -> io::Result<()> {
    if pid <= 0 {
        // 0 and negative numbers address process groups.
        return Err(esrch());
    }
    // SAFETY: kill has no memory preconditions.
    if unsafe { libc::kill(pid, signal) } == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// The task or IRQ is gone: `ESRCH`, or its file under `/proc` is missing.
#[must_use]
pub fn is_gone(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::NotFound || e.raw_os_error() == Some(libc::ESRCH)
}

fn esrch() -> io::Error {
    io::Error::from_raw_os_error(libc::ESRCH)
}

fn einval() -> io::Error {
    io::Error::from_raw_os_error(libc::EINVAL)
}

/// The values a [`crate::change::Change`] reads and writes, the identity of a task and a signal to
/// it. A task that does not exist is an error for which [`is_gone`] holds.
pub trait Knobs {
    /// The allowed CPUs of a thread.
    fn affinity(&mut self, tid: i32) -> io::Result<CpuSet>;
    /// Sets the allowed CPUs of a thread.
    fn set_affinity(&mut self, tid: i32, cpus: &CpuSet) -> io::Result<()>;
    /// Scheduler policy and RT priority of a thread.
    fn policy(&mut self, tid: i32) -> io::Result<(Policy, u8)>;
    /// Sets scheduler policy and RT priority of a thread.
    fn set_policy(&mut self, tid: i32, policy: Policy, priority: u8) -> io::Result<()>;
    /// The nice value of a thread.
    fn nice(&mut self, tid: i32) -> io::Result<i8>;
    /// Sets the nice value of a thread.
    fn set_nice(&mut self, tid: i32, nice: i8) -> io::Result<()>;
    /// The requested affinity of an IRQ (`smp_affinity_list`).
    fn irq_affinity(&mut self, irq: u32) -> io::Result<CpuSet>;
    /// Sets the requested affinity of an IRQ.
    fn set_irq_affinity(&mut self, irq: u32, cpus: &CpuSet) -> io::Result<()>;
    /// The start time of a task ([`task::parse_start_time`]); a zombie is gone.
    fn start_time(&mut self, pid: i32) -> io::Result<u64>;
    /// The name of a thread (`comm`).
    fn comm(&mut self, _tid: i32) -> io::Result<String> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// Sends `signal` to a process.
    fn signal(&mut self, pid: i32, signal: i32) -> io::Result<()>;
    /// The index of an interface; `NotFound` when it does not exist.
    fn if_index(&mut self, _ifname: &str) -> io::Result<u32> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// The rx and tx ring sizes of an interface.
    fn ring(&mut self, _ifname: &str) -> io::Result<(u32, u32)> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// Sets the rx and tx ring sizes of an interface.
    fn set_ring(&mut self, _ifname: &str, _rx: u32, _tx: u32) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// The rx coalescing of an interface in microseconds.
    fn rx_usecs(&mut self, _ifname: &str) -> io::Result<u32> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// Sets the rx coalescing of an interface in microseconds.
    fn set_rx_usecs(&mut self, _ifname: &str, _usecs: u32) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// Whether an interface is administratively up (`IFF_UP`).
    fn link_up(&mut self, _ifname: &str) -> io::Result<bool> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// Sets or clears `IFF_UP` of an interface.
    fn set_link_up(&mut self, _ifname: &str, _up: bool) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// The id of this boot (`/proc/sys/kernel/random/boot_id`), which tells a ledger of this boot
    /// from one a boot before left.
    ///
    /// # Errors
    /// When it cannot be read.
    fn boot_id(&mut self) -> io::Result<String> {
        read_boot_id(Path::new("/proc"))
    }
}

fn read_boot_id(proc: &Path) -> io::Result<String> {
    let text = crate::text::read_to_string(proc.join("sys/kernel/random/boot_id"))?;
    let id = text.trim();
    if id.is_empty() { Err(io::Error::other("empty boot id")) } else { Ok(id.to_string()) }
}

/// [`Knobs`] of the live host: the syscalls above, and `/proc` under a [`Root`].
#[derive(Clone, Debug, Default)]
pub struct SystemKnobs {
    /// Where `/proc` lives.
    pub root: Root,
}

impl SystemKnobs {
    /// `stat` of one thread; `/proc/<tid>/task/<tid>` is the thread's own, also for a thread that
    /// does not lead its process.
    fn stat(&self, tid: i32) -> io::Result<String> {
        let tid = tid.to_string();
        crate::text::read_to_string(self.root.proc.join(&tid).join("task").join(&tid).join("stat"))
    }

    fn parsed(&self, tid: i32) -> io::Result<task::Stat> {
        task::parse_stat(&self.stat(tid)?).map_err(io::Error::other)
    }
}

impl Knobs for SystemKnobs {
    fn affinity(&mut self, tid: i32) -> io::Result<CpuSet> {
        get_affinity(tid)
    }

    fn set_affinity(&mut self, tid: i32, cpus: &CpuSet) -> io::Result<()> {
        set_affinity(tid, cpus)
    }

    fn policy(&mut self, tid: i32) -> io::Result<(Policy, u8)> {
        let stat = self.parsed(tid)?;
        Ok((stat.policy, u8::try_from(stat.rt_priority).map_err(io::Error::other)?))
    }

    fn set_policy(&mut self, tid: i32, policy: Policy, priority: u8) -> io::Result<()> {
        set_policy(tid, policy, priority)
    }

    fn nice(&mut self, tid: i32) -> io::Result<i8> {
        i8::try_from(self.parsed(tid)?.nice).map_err(io::Error::other)
    }

    fn set_nice(&mut self, tid: i32, nice: i8) -> io::Result<()> {
        set_nice(tid, nice)
    }

    fn irq_affinity(&mut self, irq: u32) -> io::Result<CpuSet> {
        let path = self.root.proc.join("irq").join(irq.to_string()).join("smp_affinity_list");
        CpuSet::parse_list(&crate::text::read_to_string(path)?).map_err(io::Error::other)
    }

    fn set_irq_affinity(&mut self, irq: u32, cpus: &CpuSet) -> io::Result<()> {
        set_irq_affinity(&self.root, irq, cpus)
    }

    fn start_time(&mut self, pid: i32) -> io::Result<u64> {
        let stat = task::parse_stat(&self.stat(pid)?).map_err(io::Error::other)?;
        if matches!(stat.state, 'Z' | 'X') {
            return Err(esrch());
        }
        Ok(stat.start_time)
    }

    fn comm(&mut self, tid: i32) -> io::Result<String> {
        Ok(self.parsed(tid)?.comm)
    }

    fn signal(&mut self, pid: i32, sig: i32) -> io::Result<()> {
        signal(pid, sig)
    }

    fn if_index(&mut self, ifname: &str) -> io::Result<u32> {
        crate::ifctl::if_index(ifname)
    }

    fn ring(&mut self, ifname: &str) -> io::Result<(u32, u32)> {
        crate::ifctl::ring(ifname)
    }

    fn set_ring(&mut self, ifname: &str, rx: u32, tx: u32) -> io::Result<()> {
        crate::ifctl::set_ring(ifname, rx, tx)
    }

    fn rx_usecs(&mut self, ifname: &str) -> io::Result<u32> {
        crate::ifctl::rx_usecs(ifname)
    }

    fn set_rx_usecs(&mut self, ifname: &str, usecs: u32) -> io::Result<()> {
        crate::ifctl::set_rx_usecs(ifname, usecs)
    }

    fn link_up(&mut self, ifname: &str) -> io::Result<bool> {
        crate::ifctl::link_up(ifname)
    }

    fn set_link_up(&mut self, ifname: &str, up: bool) -> io::Result<()> {
        crate::ifctl::set_link_up(ifname, up)
    }

    fn boot_id(&mut self) -> io::Result<String> {
        read_boot_id(&self.root.proc)
    }
}

/// A task of [`FakeKnobs`]: a thread with its values, and a process a signal can end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FakeTask {
    /// Its start time.
    pub start: u64,
    /// Allowed CPUs.
    pub affinity: CpuSet,
    /// Policy and RT priority.
    pub policy: (Policy, u8),
    /// Nice value.
    pub nice: i8,
    /// Its name.
    pub comm: String,
    /// The CPUs its cgroup allows: an affinity is cut down to them, as `sched_setaffinity` does.
    pub cgroup: Option<CpuSet>,
    /// It ignores every signal but `SIGKILL`.
    pub ignores_signals: bool,
}

impl FakeTask {
    /// A `SCHED_OTHER` task with nice 0.
    #[must_use]
    pub fn new(start: u64, affinity: CpuSet) -> Self {
        Self {
            start,
            affinity,
            policy: (Policy::Other, 0),
            nice: 0,
            comm: String::new(),
            cgroup: None,
            ignores_signals: false,
        }
    }
}

/// An IRQ of [`FakeKnobs`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FakeIrq {
    /// The requested affinity.
    pub affinity: CpuSet,
    /// A managed IRQ: the kernel refuses a write with `EIO`.
    pub managed: bool,
}

/// An interface of [`FakeKnobs`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FakeIface {
    /// Its index; a replaced interface has another.
    pub index: u32,
    /// Current rx and tx ring.
    pub ring: (u32, u32),
    /// Largest rx and tx ring; a write beyond it is `EINVAL`.
    pub ring_max: (u32, u32),
    /// Rx coalescing in microseconds.
    pub rx_usecs: u32,
    /// `IFF_UP`.
    pub up: bool,
    /// Every write to this interface fails with this errno (`EPERM`, `ENOMEM`), and changes nothing.
    pub write_fails: Option<i32>,
}

impl FakeIface {
    /// An interface that is up, with rings of 512 (largest 4096) and no coalescing.
    #[must_use]
    pub fn new(index: u32) -> Self {
        Self { index, ring: (512, 512), ring_max: (4096, 4096), rx_usecs: 0, up: true, write_fails: None }
    }
}

/// [`Knobs`] over tables a test fills and changes between calls, which is how a third party's
/// write, an exited thread or a reused pid is played. Every write and signal is logged in order,
/// refused ones included.
#[derive(Clone, Debug, Default)]
pub struct FakeKnobs {
    /// Threads and processes by id.
    pub tasks: BTreeMap<i32, FakeTask>,
    /// IRQs by number.
    pub irqs: BTreeMap<u32, FakeIrq>,
    /// The writes and signals asked for, as text: `set_affinity 7 2-3`, `signal 40 15`.
    pub log: Vec<String>,
    /// Every read of a value (affinity, policy, nice, IRQ affinity, interface knobs) fails with this errno.
    pub reads_fail: Option<i32>,
    /// Interfaces by name.
    pub ifaces: BTreeMap<String, FakeIface>,
    /// The id of this boot; a test changes it to play a reboot.
    pub boot: String,
}

impl FakeKnobs {
    fn readable(&self) -> io::Result<()> {
        self.reads_fail.map_or(Ok(()), |errno| Err(io::Error::from_raw_os_error(errno)))
    }

    fn task(&mut self, tid: i32) -> io::Result<&mut FakeTask> {
        self.tasks.get_mut(&tid).ok_or_else(esrch)
    }

    fn irq(&mut self, irq: u32) -> io::Result<&mut FakeIrq> {
        self.irqs.get_mut(&irq).ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    fn iface(&mut self, name: &str) -> io::Result<&mut FakeIface> {
        self.ifaces.get_mut(name).ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    /// A write to an interface: logged, then refused when the interface is set to refuse.
    fn iface_write(&mut self, name: &str, verb: &str, value: String) -> io::Result<&mut FakeIface> {
        self.log.push(format!("{verb} {name} {value}"));
        let i = self.iface(name)?;
        match i.write_fails {
            Some(errno) => Err(io::Error::from_raw_os_error(errno)),
            None => Ok(i),
        }
    }
}

impl Knobs for FakeKnobs {
    fn affinity(&mut self, tid: i32) -> io::Result<CpuSet> {
        self.readable()?;
        Ok(self.task(tid)?.affinity.clone())
    }

    fn set_affinity(&mut self, tid: i32, cpus: &CpuSet) -> io::Result<()> {
        self.log.push(format!("set_affinity {tid} {cpus}"));
        let task = self.task(tid)?;
        let taken = task.cgroup.as_ref().map_or_else(|| cpus.clone(), |c| cpus.intersection(c));
        if taken.is_empty() {
            return Err(einval());
        }
        task.affinity = taken;
        Ok(())
    }

    fn policy(&mut self, tid: i32) -> io::Result<(Policy, u8)> {
        self.readable()?;
        Ok(self.task(tid)?.policy)
    }

    fn set_policy(&mut self, tid: i32, policy: Policy, priority: u8) -> io::Result<()> {
        self.log.push(format!("set_policy {tid} {} {priority}", policy.short()));
        let task = self.task(tid)?;
        match policy {
            Policy::Fifo | Policy::Rr if (1..=99).contains(&priority) => {}
            Policy::Other | Policy::Batch | Policy::Idle if priority == 0 => {}
            Policy::Deadline | Policy::Unknown(_) => return Err(io::ErrorKind::Unsupported.into()),
            _ => return Err(einval()),
        }
        task.policy = (policy, priority);
        Ok(())
    }

    fn nice(&mut self, tid: i32) -> io::Result<i8> {
        self.readable()?;
        Ok(self.task(tid)?.nice)
    }

    fn set_nice(&mut self, tid: i32, nice: i8) -> io::Result<()> {
        self.log.push(format!("set_nice {tid} {nice}"));
        // `setpriority` clamps to the range instead of refusing.
        self.task(tid)?.nice = nice.clamp(-20, 19);
        Ok(())
    }

    fn irq_affinity(&mut self, irq: u32) -> io::Result<CpuSet> {
        self.readable()?;
        Ok(self.irq(irq)?.affinity.clone())
    }

    fn set_irq_affinity(&mut self, irq: u32, cpus: &CpuSet) -> io::Result<()> {
        self.log.push(format!("set_irq_affinity {irq} {cpus}"));
        let entry = self.irq(irq)?;
        if entry.managed {
            return Err(io::Error::from_raw_os_error(libc::EIO));
        }
        if cpus.is_empty() {
            return Err(einval());
        }
        entry.affinity = cpus.clone();
        Ok(())
    }

    fn start_time(&mut self, pid: i32) -> io::Result<u64> {
        Ok(self.task(pid)?.start)
    }

    fn comm(&mut self, tid: i32) -> io::Result<String> {
        self.readable()?;
        Ok(self.task(tid)?.comm.clone())
    }

    fn boot_id(&mut self) -> io::Result<String> {
        Ok(self.boot.clone())
    }

    fn signal(&mut self, pid: i32, signal: i32) -> io::Result<()> {
        self.log.push(format!("signal {pid} {signal}"));
        let ignores = self.task(pid)?.ignores_signals;
        if signal == libc::SIGKILL || (signal != 0 && !ignores) {
            self.tasks.remove(&pid);
        }
        Ok(())
    }

    fn if_index(&mut self, ifname: &str) -> io::Result<u32> {
        self.readable()?;
        Ok(self.iface(ifname)?.index)
    }

    fn ring(&mut self, ifname: &str) -> io::Result<(u32, u32)> {
        self.readable()?;
        Ok(self.iface(ifname)?.ring)
    }

    fn set_ring(&mut self, ifname: &str, rx: u32, tx: u32) -> io::Result<()> {
        let i = self.iface_write(ifname, "set_ring", format!("{rx} {tx}"))?;
        if rx == 0 || tx == 0 || rx > i.ring_max.0 || tx > i.ring_max.1 {
            return Err(einval());
        }
        i.ring = (rx, tx);
        Ok(())
    }

    fn rx_usecs(&mut self, ifname: &str) -> io::Result<u32> {
        self.readable()?;
        Ok(self.iface(ifname)?.rx_usecs)
    }

    fn set_rx_usecs(&mut self, ifname: &str, usecs: u32) -> io::Result<()> {
        self.iface_write(ifname, "set_rx_usecs", usecs.to_string())?.rx_usecs = usecs;
        Ok(())
    }

    fn link_up(&mut self, ifname: &str) -> io::Result<bool> {
        self.readable()?;
        Ok(self.iface(ifname)?.up)
    }

    fn set_link_up(&mut self, ifname: &str, up: bool) -> io::Result<()> {
        self.iface_write(ifname, "set_link_up", up.to_string())?.up = up;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_policy_keeps_reset_on_fork_and_the_read_back_ignores_it() {
        let flag = task::SCHED_RESET_ON_FORK.cast_signed();
        assert_eq!(keep_reset_on_fork(1, 2 | flag), 1 | flag);
        assert_eq!(keep_reset_on_fork(1, 2), 1);
        assert_eq!(Policy::from_raw(task::SCHED_RESET_ON_FORK | 1), Policy::Fifo);
    }
}
