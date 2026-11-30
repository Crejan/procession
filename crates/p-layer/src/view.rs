//! The four views (host, threads, IRQs, kernel) as typed records, read through p-roc from a [`Root`].
//! Rates come from two readings; a first reading has none.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use p_roc::cmdline::Cmdline;
use p_roc::cpus::Isolation;
use p_roc::describe::{self, Description};
use p_roc::host::{self, CpuTimes, LoadAvg, RtThrottle};
use p_roc::irq::{self, Interrupts, Row};
use p_roc::task::{self, Stat, Switches, ThreadKind};
use p_roc::{CpuSet, Error, Policy, Root, Unreadable};
use serde::{Deserialize, Serialize};

/// The version of every record written here.
pub const SCHEMA_VERSION: u32 = 1;

const NAME_CHARS: usize = 256;
const CMDLINE_CHARS: usize = 512;

/// A host string made fit to be written: the bytes the host had, escaped by the rule of p-ermit and bounded.
fn clean(s: &str, max_chars: usize) -> String {
    p_ermit::text::escape_bytes_clipped(&p_roc::text::to_bytes(s), max_chars).text
}

/// A thread's `comm` as the threads view shows it, from the name of its `stat` line.
pub(crate) fn shown_comm(stat_comm: &str) -> String {
    clean(stat_comm, NAME_CHARS)
}

fn clean_all(notes: Vec<Unreadable>) -> Vec<Unreadable> {
    notes
        .into_iter()
        .map(|u| Unreadable { source: clean(&u.source, CMDLINE_CHARS), reason: clean(&u.reason, CMDLINE_CHARS) })
        .collect()
}

fn text_of(d: Option<Description>) -> (Option<&'static str>, Option<&'static str>) {
    (d.map(|d| d.text), d.and_then(|d| d.doc_url))
}

/// What a CPU is for. Isolated: named by `/sys/devices/system/cpu/isolated` or by `isolcpus=`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Housekeeping,
    Isolated,
}

#[derive(Clone, Debug, Serialize)]
pub struct HostCpu {
    pub cpu: u32,
    pub package: Option<u32>,
    pub core: Option<u32>,
    pub siblings: CpuSet,
    pub node: Option<u32>,
    pub role: Role,
    /// The isolation sources that name this CPU.
    pub isolated_by: Vec<&'static str>,
    pub busy_percent: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct HostView {
    pub schema_version: u32,
    pub cpus: Vec<HostCpu>,
    pub loadavg: Option<LoadAvg>,
    pub isolation: Isolation,
    pub unreadable: Vec<Unreadable>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ThreadRow {
    pub pid: i32,
    pub tid: i32,
    /// `stat` field 22, clock ticks since boot: with `tid` it names the thread within a boot, so a change can name it.
    pub start_time: u64,
    pub uid: u32,
    pub comm: String,
    /// The command line of the process; `None` for a kernel thread.
    pub cmdline: Option<String>,
    pub kind: ThreadKind,
    pub state: char,
    pub policy: Policy,
    pub priority: u32,
    pub nice: i32,
    pub last_cpu: u32,
    pub allowed: CpuSet,
    pub cpu_percent: Option<f64>,
    pub voluntary_per_s: Option<f64>,
    pub involuntary_per_s: Option<f64>,
    pub description: Option<&'static str>,
    pub doc_url: Option<&'static str>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ThreadsView {
    pub schema_version: u32,
    pub threads: Vec<ThreadRow>,
    pub unreadable: Vec<Unreadable>,
}

#[derive(Clone, Debug, Serialize)]
pub struct IrqThread {
    pub tid: i32,
    pub policy: Policy,
    pub priority: u32,
}

#[derive(Clone, Debug, Serialize)]
pub struct IrqRow {
    pub irq: u32,
    pub name: String,
    pub chip: Option<String>,
    pub devices: Vec<String>,
    pub affinity: Option<CpuSet>,
    pub effective: Option<CpuSet>,
    /// Counts since boot, one per entry of the view's `cpus`.
    pub counts: Vec<u64>,
    pub total: u64,
    /// Interrupts per second, one per entry of the view's `cpus`.
    pub per_s: Option<Vec<f64>>,
    pub thread: Option<IrqThread>,
    pub description: Option<&'static str>,
    pub doc_url: Option<&'static str>,
}

/// A row without a number: `LOC` and the inter-processor interrupts.
#[derive(Clone, Debug, Serialize)]
pub struct NamedRow {
    pub id: String,
    pub name: String,
    pub counts: Vec<u64>,
    pub per_s: Option<Vec<f64>>,
}

#[derive(Clone, Debug, Serialize)]
pub struct IrqsView {
    pub schema_version: u32,
    /// The CPU of each column of `counts` and `per_s`.
    pub cpus: Vec<u32>,
    pub irqs: Vec<IrqRow>,
    pub named: Vec<NamedRow>,
    pub unreadable: Vec<Unreadable>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Param {
    pub param: String,
    pub value: Option<String>,
    pub description: Option<&'static str>,
    pub doc_url: Option<&'static str>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Irqbalance {
    pub running: bool,
    pub pids: Vec<i32>,
}

#[derive(Clone, Debug, Serialize)]
pub struct KernelView {
    pub schema_version: u32,
    pub parameters: Vec<Param>,
    pub isolation: Isolation,
    pub rt_throttling: Option<RtThrottle>,
    pub irqbalance: Option<Irqbalance>,
    pub unreadable: Vec<Unreadable>,
}

/// The filter of the threads view: `kind=irq&cpu=3&policy=fifo&text=lan`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ThreadFilter {
    pub(crate) kind: Option<String>,
    pub(crate) cpu: Option<u32>,
    pub(crate) policy: Option<String>,
    pub(crate) text: Option<String>,
    unit: Option<String>,
}

pub(crate) const KINDS: [&str; 8] = ["user", "kernel", "kworker", "irq", "softirq", "ksoftirqd", "rcu", "migration"];
pub(crate) const POLICIES: [&str; 6] = ["other", "fifo", "rr", "batch", "idle", "deadline"];

impl ThreadFilter {
    /// Reads a query string. The error says what is wrong and repeats no value.
    ///
    /// # Errors
    /// An unknown or repeated key, a kind or policy that does not exist, a CPU that is no number, `unit`.
    pub fn parse(query: &str) -> Result<Self, String> {
        let f: Self = serde_urlencoded::from_str(query).map_err(|_| {
            "the filter takes kind, cpu, policy and text, each at most once; cpu is a number".to_owned()
        })?;
        if f.unit.is_some() {
            return Err("the unit filter is not built".into());
        }
        if f.kind.as_deref().is_some_and(|k| !KINDS.contains(&k)) {
            return Err(format!("kind is one of {}", KINDS.join(", ")));
        }
        if f.policy.as_deref().is_some_and(|p| !POLICIES.contains(&p)) {
            return Err(format!("policy is one of {}", POLICIES.join(", ")));
        }
        Ok(f)
    }

    /// As [`ThreadFilter::parse`], for the form of the page: a field left empty is absent, and the text, which the
    /// page shows again, carries no control character and no bidirectional mark.
    ///
    /// # Errors
    /// As [`ThreadFilter::parse`], and such a character in the text.
    pub fn parse_form(query: &str) -> Result<Self, String> {
        let fields: Vec<(String, String)> =
            serde_urlencoded::from_str(query).map_err(|_| "the filter is not a query string".to_owned())?;
        let filled: Vec<_> = fields.into_iter().filter(|(_, value)| !value.is_empty()).collect();
        let f = Self::parse(&serde_urlencoded::to_string(filled).unwrap_or_default())?;
        if f.text.as_deref().is_some_and(|t| p_ermit::text::check(t).is_err()) {
            return Err("text has a character that is not allowed".into());
        }
        Ok(f)
    }

    /// The topic whose snapshots hold the threads that pass.
    #[must_use]
    pub fn topic(&self) -> String {
        match serde_urlencoded::to_string(self) {
            Ok(query) if !query.is_empty() => format!("threads?{query}"),
            _ => "threads".into(),
        }
    }

    /// Whether `row` passes: its kind, a CPU in its allowed set, its policy, the text in its name or command line
    /// (letter case ignored).
    #[must_use]
    pub fn admits(&self, row: &ThreadRow) -> bool {
        let text = self.text.as_ref().map(|t| t.to_lowercase());
        self.kind.as_deref().is_none_or(|k| row.kind.name() == k)
            && self.cpu.is_none_or(|c| row.allowed.contains(c))
            && self.policy.as_deref().is_none_or(|p| row.policy.short() == p)
            && text.is_none_or(|t| {
                row.comm.to_lowercase().contains(&t)
                    || row.cmdline.as_ref().is_some_and(|c| c.to_lowercase().contains(&t))
            })
    }

    /// `view` with only the rows that pass.
    #[must_use]
    pub fn apply(&self, view: &ThreadsView) -> ThreadsView {
        ThreadsView {
            schema_version: view.schema_version,
            threads: view.threads.iter().filter(|r| self.admits(r)).cloned().collect(),
            unreadable: view.unreadable.clone(),
        }
    }
}

/// The views that are sampled. The kernel view has no rates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sampled {
    Host,
    Threads,
    Irqs,
    Kernel,
}

struct Slot<R, V> {
    at: Option<Instant>,
    raw: Option<R>,
    view: Option<Arc<V>>,
}

impl<R, V> Default for Slot<R, V> {
    fn default() -> Self {
        Self { at: None, raw: None, view: None }
    }
}

type ThreadCounters = HashMap<i32, (Stat, Option<Switches>)>;

/// Reads the views. It keeps the last reading of each, for the rates of the next one, and gives a reading
/// younger than `max_age` again instead of taking a new one, so many clients cost one sample.
pub struct Sampler {
    root: Root,
    max_age: Duration,
    clock: Box<dyn Fn() -> Instant + Send + Sync>,
    ticks_per_second: u64,
    taken: [AtomicU64; 4],
    host: Mutex<Slot<Vec<CpuTimes>, HostView>>,
    threads: Mutex<Slot<ThreadCounters, ThreadsView>>,
    irqs: Mutex<Slot<Interrupts, IrqsView>>,
    kernel: Mutex<Slot<(), KernelView>>,
}

fn per_second(delta: u64, elapsed: Duration) -> f64 {
    delta as f64 / elapsed.as_secs_f64()
}

impl Sampler {
    /// A sampler on `root` with the system clock.
    #[must_use]
    pub fn new(root: Root, max_age: Duration) -> Self {
        Self::with_clock(root, max_age, Box::new(Instant::now))
    }

    /// As [`Sampler::new`] with a clock of the caller's.
    #[must_use]
    pub fn with_clock(root: Root, max_age: Duration, clock: Box<dyn Fn() -> Instant + Send + Sync>) -> Self {
        Self {
            root,
            max_age,
            clock,
            ticks_per_second: p_roc::sys::clock_ticks(),
            taken: Default::default(),
            host: Mutex::default(),
            threads: Mutex::default(),
            irqs: Mutex::default(),
            kernel: Mutex::default(),
        }
    }

    /// How many samples of `which` were taken.
    #[must_use]
    pub fn samples_taken(&self, which: Sampled) -> u64 {
        self.taken[which as usize].load(Ordering::Relaxed)
    }

    fn read<R, V>(
        &self,
        which: Sampled,
        slot: &Mutex<Slot<R, V>>,
        take: impl FnOnce(Option<(&R, Duration)>) -> Result<(R, V), Error>,
    ) -> Result<Arc<V>, Error> {
        let mut slot = slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = (self.clock)();
        let age = slot.at.map(|at| now.saturating_duration_since(at));
        if let (Some(age), Some(view)) = (age, &slot.view)
            && age < self.max_age
        {
            return Ok(Arc::clone(view));
        }
        self.taken[which as usize].fetch_add(1, Ordering::Relaxed);
        let before = slot.raw.as_ref().zip(age).filter(|(_, age)| !age.is_zero());
        let (raw, view) = take(before)?;
        let view = Arc::new(view);
        (slot.at, slot.raw, slot.view) = (Some(now), Some(raw), Some(Arc::clone(&view)));
        Ok(view)
    }

    /// The host view.
    ///
    /// # Errors
    /// When the online CPUs cannot be read.
    pub fn host(&self) -> Result<Arc<HostView>, Error> {
        self.read(Sampled::Host, &self.host, |before| {
            let topology = p_roc::cpus::topology(&self.root)?;
            let (isolation, mut unreadable) = Isolation::read(&self.root);
            let mut keep = |source: &str, e: &Error| unreadable.push(Unreadable::new(source, e));
            let times = host::cpu_times(&self.root).unwrap_or_else(|e| {
                keep("proc/stat", &e);
                Vec::new()
            });
            let loadavg = host::loadavg(&self.root).map_err(|e| keep("proc/loadavg", &e)).ok();
            let busy = |cpu: u32| {
                let now = times.iter().find(|t| t.cpu == cpu)?;
                host::busy_percent(before?.0.iter().find(|t| t.cpu == cpu)?, now)
            };
            let sources: [(&'static str, &CpuSet); 5] = [
                ("sysfs_isolated", &isolation.sysfs_isolated),
                ("isolcpus", &isolation.isolcpus),
                ("nohz_full", &isolation.nohz_full),
                ("rcu_nocbs", &isolation.rcu_nocbs),
                ("irqaffinity", &isolation.irqaffinity),
            ];
            let cpus = topology
                .into_iter()
                .map(|c| {
                    let isolated = isolation.sysfs_isolated.contains(c.cpu) || isolation.isolcpus.contains(c.cpu);
                    HostCpu {
                        cpu: c.cpu,
                        package: c.package,
                        core: c.core,
                        siblings: c.siblings,
                        node: c.node,
                        role: if isolated { Role::Isolated } else { Role::Housekeeping },
                        isolated_by: sources.iter().filter(|(_, s)| s.contains(c.cpu)).map(|(n, _)| *n).collect(),
                        busy_percent: busy(c.cpu),
                    }
                })
                .collect();
            let unreadable = clean_all(unreadable);
            Ok((times, HostView { schema_version: SCHEMA_VERSION, cpus, loadavg, isolation, unreadable }))
        })
    }

    /// Every thread of the host, unfiltered.
    ///
    /// # Errors
    /// When the process list cannot be read.
    pub fn threads(&self) -> Result<Arc<ThreadsView>, Error> {
        self.read(Sampled::Threads, &self.threads, |before| {
            let scan = task::scan(&self.root, |_| true)?;
            let mut cmdlines: HashMap<i32, Option<String>> = HashMap::new();
            let mut raw = ThreadCounters::with_capacity(scan.items.len());
            let mut threads = Vec::with_capacity(scan.items.len());
            for t in scan.items {
                let kthread = t.kthread();
                let cmdline = cmdlines
                    .entry(t.tgid)
                    .or_insert_with(|| {
                        (!kthread)
                            .then(|| task::cmdline(&self.root, t.tgid))
                            .flatten()
                            .map(|args| clean(&args.join(" "), CMDLINE_CHARS))
                    })
                    .clone();
                let was = before.and_then(|(old, elapsed)| Some((old.get(&t.tid)?, elapsed)));
                let rate = |pick: fn(&Switches) -> u64| {
                    let ((_, old), elapsed) = was?;
                    Some(per_second(pick(&t.status.switches?).checked_sub(pick(old.as_ref()?))?, elapsed))
                };
                let (description, doc_url) = text_of(describe::thread(&t.stat.comm));
                threads.push(ThreadRow {
                    pid: t.tgid,
                    tid: t.tid,
                    start_time: t.stat.start_time,
                    uid: t.status.uid,
                    comm: shown_comm(&t.stat.comm),
                    cmdline,
                    kind: ThreadKind::of(&t.stat.comm, kthread),
                    state: if t.stat.state.is_ascii_alphabetic() { t.stat.state } else { '?' },
                    policy: t.stat.policy,
                    priority: t.stat.rt_priority,
                    nice: t.stat.nice,
                    last_cpu: t.stat.processor,
                    allowed: t.status.cpus_allowed.clone(),
                    cpu_percent: was.and_then(|((old, _), elapsed)| {
                        task::cpu_percent(old, &t.stat, elapsed, self.ticks_per_second)
                    }),
                    voluntary_per_s: rate(|s| s.voluntary),
                    involuntary_per_s: rate(|s| s.involuntary),
                    description,
                    doc_url,
                });
                raw.insert(t.tid, (t.stat, t.status.switches));
            }
            let unreadable = clean_all(scan.unreadable);
            Ok((raw, ThreadsView { schema_version: SCHEMA_VERSION, threads, unreadable }))
        })
    }

    /// Every IRQ of `/proc/irq` with its row of `/proc/interrupts`, and the named rows.
    ///
    /// # Errors
    /// When `/proc/interrupts` or `/proc/irq` cannot be read.
    pub fn irqs(&self) -> Result<Arc<IrqsView>, Error> {
        self.read(Sampled::Irqs, &self.irqs, |before| {
            let now = irq::read_interrupts(&self.root)?;
            let scan = irq::read_irqs(&self.root)?;
            let mut unreadable = scan.unreadable;
            let mut handlers: BTreeMap<u32, IrqThread> = BTreeMap::new();
            match task::samples(&self.root) {
                Ok(samples) => {
                    for s in samples.items.iter().filter(|s| s.stat.flags & task::PF_KTHREAD != 0) {
                        if let Some((n, _)) = task::irq_thread(&s.stat.comm) {
                            // samples come in tid order: the first thread of an IRQ stays
                            handlers.entry(n).or_insert(IrqThread {
                                tid: s.tid,
                                policy: s.stat.policy,
                                priority: s.stat.rt_priority,
                            });
                        }
                    }
                }
                Err(e) => unreadable.push(Unreadable::new("proc: threads", &e)),
            }
            let rates = |row: &Row| -> Option<Vec<f64>> {
                let (old, elapsed) = before?;
                let was = old.row(&row.id).filter(|_| old.cpus == now.cpus)?;
                Some(irq::delta(&now.cpus, was, row).into_iter().map(|(_, d)| per_second(d, elapsed)).collect())
            };
            let irqs = scan
                .items
                .into_iter()
                .map(|i| {
                    let row = now.row(&i.irq.to_string());
                    let devices: Vec<String> = row.map(|r| r.devices.clone()).unwrap_or_default();
                    let name = devices.first().cloned().unwrap_or_else(|| format!("irq{}", i.irq));
                    let chip = row.and_then(|r| r.chip.clone());
                    let (description, doc_url) =
                        text_of(describe::irq(&name, chip.as_deref().unwrap_or_default(), &devices));
                    IrqRow {
                        irq: i.irq,
                        name: clean(&name, NAME_CHARS),
                        chip: chip.map(|c| clean(&c, NAME_CHARS)),
                        devices: devices.iter().map(|d| clean(d, NAME_CHARS)).collect(),
                        affinity: i.affinity,
                        effective: i.effective,
                        counts: row.map(|r| r.counts.clone()).unwrap_or_default(),
                        total: row.map_or(0, |r| r.counts.iter().sum()),
                        per_s: row.and_then(&rates),
                        thread: handlers.remove(&i.irq),
                        description,
                        doc_url,
                    }
                })
                .collect();
            let named = irq::NAMED_ROWS
                .iter()
                .filter_map(|id| now.row(id))
                .map(|r| NamedRow {
                    id: r.id.clone(),
                    name: clean(&r.name, NAME_CHARS),
                    counts: r.counts.clone(),
                    per_s: rates(r),
                })
                .collect();
            let view = IrqsView {
                schema_version: SCHEMA_VERSION,
                cpus: now.cpus.clone(),
                irqs,
                named,
                unreadable: clean_all(unreadable),
            };
            Ok((now, view))
        })
    }

    /// The kernel view: the command line, isolation, RT throttling, irqbalance.
    ///
    /// # Errors
    /// When `/proc/cmdline` cannot be read.
    pub fn kernel(&self) -> Result<Arc<KernelView>, Error> {
        self.read(Sampled::Kernel, &self.kernel, |_| Ok(((), self.read_kernel()?)))
    }

    fn read_kernel(&self) -> Result<KernelView, Error> {
        let cmdline = Cmdline::read(&self.root)?;
        let parameters = cmdline
            .tokens()
            .iter()
            .map(|t| {
                let (param, value) = t.split_once('=').map_or((t.as_str(), None), |(k, v)| (k, Some(v)));
                let (description, doc_url) = text_of(describe::kernel_param(param));
                Param {
                    param: clean(param, NAME_CHARS),
                    value: value.map(|v| clean(v, CMDLINE_CHARS)),
                    description,
                    doc_url,
                }
            })
            .collect();
        let (isolation, mut unreadable) = Isolation::read(&self.root);
        let rt_throttling =
            host::rt_throttle(&self.root).map_err(|e| unreadable.push(Unreadable::new("proc/sys/kernel", &e))).ok();
        let irqbalance = task::pids_with_comm(&self.root, "irqbalance")
            .map(|pids| Irqbalance { running: !pids.is_empty(), pids })
            .map_err(|e| unreadable.push(Unreadable::new("proc: irqbalance", &e)))
            .ok();
        Ok(KernelView {
            schema_version: SCHEMA_VERSION,
            parameters,
            isolation,
            rt_throttling,
            irqbalance,
            unreadable: clean_all(unreadable),
        })
    }
}
