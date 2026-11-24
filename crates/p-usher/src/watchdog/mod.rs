//! The starvation watchdog. [`Sentinel`] decides from a clock reading, the canaries' stamps and two
//! thread-table samples, and acts through an [`Actuator`]; [`Watchdog`] adds the watched set and the
//! canaries behind [`Canaries`]. Neither needs threads, root or `/proc`: the system edges are in
//! [`system`].

pub mod system;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;
use std::str::FromStr;
use std::time::{Duration, Instant, SystemTime};

use p_roc::change::Change;
use p_roc::task::{PF_KTHREAD, Sample, cpu_percent, irq_thread};

use crate::accounts::Accounts;
use crate::control::{Reply, Request};
use crate::cpuset::CpuSet;
use crate::decide::Exemptions;
use crate::engine::SetError;
use crate::event::{Offender, WatchdogEvent, WatchdogKind, describe_watchdog};
use crate::model::{Mode, Policy};
use crate::text::{COMM_MAX, NAME_MAX, clean};

/// How many threads an event names.
pub const OFFENDERS_MAX: usize = 5;

/// A set of CPUs as `canary_cpus` and `canary start|stop` name it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CpuChoice {
    /// H, the housekeeping CPUs.
    Housekeeping,
    /// Every online CPU.
    All,
    List(CpuSet),
}

impl CpuChoice {
    pub fn resolve(&self, online: &CpuSet, housekeeping: &CpuSet) -> CpuSet {
        match self {
            Self::Housekeeping => housekeeping.clone(),
            Self::All => online.clone(),
            Self::List(cpus) => cpus.clone(),
        }
    }
}

impl FromStr for CpuChoice {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> anyhow::Result<Self> {
        Ok(match s.trim() {
            "housekeeping" => Self::Housekeeping,
            "all" => Self::All,
            list => Self::List(CpuSet::parse_list(list)?),
        })
    }
}

impl fmt::Display for CpuChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Housekeeping => f.write_str("housekeeping"),
            Self::All => f.write_str("all"),
            Self::List(cpus) => write!(f, "{cpus}"),
        }
    }
}

pub struct WatchdogSettings {
    pub host: String,
    pub mode: Mode,
    pub starvation_warn: Duration,
    pub starvation_act: Duration,
    pub irq_warn_percent: f64,
    pub irq_act_percent: f64,
    pub cooldown: Duration,
    pub demote: bool,
    pub irq_move: bool,
    pub irq_target: Option<u32>,
    /// Unit of `utime` and `stime` (`sysconf(_SC_CLK_TCK)`).
    pub ticks_per_second: u64,
    pub exemptions: Exemptions,
}

/// Real uid, gid and groups of a thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Owner {
    pub uid: u32,
    pub gid: u32,
    pub groups: Vec<u32>,
}

/// What the sentinel reads beyond the samples, for the few threads it names.
pub trait Lookup: Send {
    fn owner(&self, tgid: i32, tid: i32) -> Option<Owner>;
    /// `smp_affinity_list` of an IRQ.
    fn irq_affinity(&self, irq: u32) -> Option<CpuSet>;
}

/// Applies a demotion (`SetPolicy` to `SCHED_OTHER`, nice 0) or an IRQ move (`SetIrqAffinity`).
pub trait Actuator: Send {
    fn apply(&mut self, change: &Change) -> Result<(), SetError>;
}

pub struct SentinelEnv {
    pub lookup: Box<dyn Lookup>,
    pub actuator: Box<dyn Actuator>,
    pub accounts: Box<dyn Accounts>,
}

/// One watchdog check.
pub struct Check<'a> {
    pub now: Instant,
    pub at: SystemTime,
    /// A: canaries there only report.
    pub allowed: &'a CpuSet,
    /// H: where IRQ floods are looked for and actions may happen.
    pub housekeeping: &'a CpuSet,
    /// Last stamp of each running canary.
    pub stamps: &'a BTreeMap<u32, Instant>,
    /// `stat` of every thread, as of `now`.
    pub threads: Vec<Sample>,
}

/// What an action was taken on, to report it once in report mode as enforce would act once.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Target {
    Thread(i32),
    Irq(u32),
}

pub struct Sentinel {
    settings: WatchdogSettings,
    env: SentinelEnv,
    previous: Option<(Instant, HashMap<i32, Sample>)>,
    /// CPUs in a starvation episode.
    starved: BTreeSet<u32>,
    /// IRQ threads (tids) in a flood episode.
    flooding: HashSet<i32>,
    last_action: HashMap<u32, Instant>,
    reported: HashMap<Target, Change>,
    staleness: BTreeMap<u32, Duration>,
    user_names: HashMap<u32, String>,
}

/// Per tid: the thread's sample and its CPU share since the previous one.
type Rates<'a> = Vec<(&'a Sample, f64)>;

impl Sentinel {
    pub fn new(settings: WatchdogSettings, env: SentinelEnv) -> Self {
        Self {
            settings,
            env,
            previous: None,
            starved: BTreeSet::new(),
            flooding: HashSet::new(),
            last_action: HashMap::new(),
            reported: HashMap::new(),
            staleness: BTreeMap::new(),
            user_names: HashMap::new(),
        }
    }

    /// Staleness of each running canary at the last check.
    pub fn staleness(&self) -> &BTreeMap<u32, Duration> {
        &self.staleness
    }

    /// Drops what is known of CPUs whose canary was stopped.
    pub fn forget(&mut self, cpus: &CpuSet) {
        self.staleness.retain(|cpu, _| !cpus.contains(*cpu));
        self.starved.retain(|cpu| !cpus.contains(*cpu));
    }

    pub fn check(&mut self, c: Check) -> Vec<WatchdogEvent> {
        let rates = self.rates(c.now, &c.threads);
        let mut out = Vec::new();
        self.staleness = c.stamps.iter().map(|(cpu, at)| (*cpu, c.now.saturating_duration_since(*at))).collect();
        self.starved.retain(|cpu| c.stamps.contains_key(cpu));
        for (cpu, stale) in self.staleness.clone() {
            self.check_cpu(cpu, stale, &c, &rates, &mut out);
        }
        self.check_irqs(&c, &rates, &mut out);

        let live: HashSet<i32> = c.threads.iter().map(|t| t.tid).collect();
        self.flooding.retain(|tid| live.contains(tid));
        self.reported.retain(|target, _| !matches!(target, Target::Thread(tid) if !live.contains(tid)));
        self.previous = Some((c.now, c.threads.into_iter().map(|t| (t.tid, t)).collect()));
        out
    }

    fn rates<'a>(&self, now: Instant, threads: &'a [Sample]) -> Rates<'a> {
        let Some((then, before)) = &self.previous else { return Vec::new() };
        let elapsed = now.saturating_duration_since(*then);
        threads
            .iter()
            .filter_map(|t| {
                let b = before.get(&t.tid).filter(|b| b.tgid == t.tgid)?;
                Some((t, cpu_percent(&b.stat, &t.stat, elapsed, self.settings.ticks_per_second)?))
            })
            .collect()
    }

    fn check_cpu(&mut self, cpu: u32, stale: Duration, c: &Check, rates: &Rates, out: &mut Vec<WatchdogEvent>) {
        let s = &self.settings;
        if stale < s.starvation_warn {
            if self.starved.remove(&cpu) {
                out.push(self.event(c, cpu, WatchdogKind::Recovered, stale, Vec::new(), None));
            }
            return;
        }
        let offenders = self.offenders(cpu, rates);
        if self.starved.insert(cpu) {
            out.push(self.event(c, cpu, WatchdogKind::Starvation, stale, offenders.clone(), None));
        }
        let s = &self.settings;
        if stale < s.starvation_act || !s.demote || c.allowed.contains(cpu) || self.cooling(cpu, c.now) {
            return;
        }
        let Some(top) = offenders.first().filter(|o| o.is_user_rt()) else { return };
        let change = Change::SetPolicy { tid: top.tid, from: (top.policy, top.priority), to: (Policy::Other, 0) };
        self.act(c, cpu, Target::Thread(top.tid), change, WatchdogKind::Demoted, stale, offenders, out);
    }

    fn check_irqs(&mut self, c: &Check, rates: &Rates, out: &mut Vec<WatchdogEvent>) {
        for (t, pct) in rates {
            let cpu = t.stat.processor;
            let Some((irq, _)) = irq_thread(&t.stat.comm) else { continue };
            if t.stat.flags & PF_KTHREAD == 0 || !c.housekeeping.contains(cpu) || c.allowed.contains(cpu) {
                continue;
            }
            if *pct <= self.settings.irq_warn_percent {
                self.flooding.remove(&t.tid);
                continue;
            }
            let stale = self.staleness.get(&cpu).copied().unwrap_or_default();
            let offenders = vec![self.offender(t, *pct)];
            if self.flooding.insert(t.tid) {
                out.push(self.event(c, cpu, WatchdogKind::IrqFlood, stale, offenders.clone(), None));
            }
            let s = &self.settings;
            if *pct <= s.irq_act_percent || !s.irq_move || self.cooling(cpu, c.now) {
                continue;
            }
            // Without a target nothing moves: the default target is not decided.
            let Some(target) = s.irq_target.filter(|t| *t != cpu && c.housekeeping.contains(*t)) else { continue };
            let Some(from) = self.env.lookup.irq_affinity(irq) else { continue };
            let to: CpuSet = [target].into_iter().collect();
            if from == to {
                continue;
            }
            let change = Change::SetIrqAffinity { irq, from, to };
            self.act(c, cpu, Target::Irq(irq), change, WatchdogKind::IrqMoved, stale, offenders, out);
        }
    }

    fn cooling(&self, cpu: u32, now: Instant) -> bool {
        self.last_action.get(&cpu).is_some_and(|at| now.saturating_duration_since(*at) < self.settings.cooldown)
    }

    #[allow(clippy::too_many_arguments)]
    fn act(
        &mut self,
        c: &Check,
        cpu: u32,
        target: Target,
        change: Change,
        kind: WatchdogKind,
        stale: Duration,
        offenders: Vec<Offender>,
        out: &mut Vec<WatchdogEvent>,
    ) {
        match self.settings.mode {
            Mode::Report => {
                if self.reported.get(&target) == Some(&change) {
                    return;
                }
                self.reported.insert(target, change.clone());
                self.last_action.insert(cpu, c.now);
                out.push(self.event(c, cpu, kind, stale, offenders, Some(change)));
            }
            Mode::Enforce => match self.env.actuator.apply(&change) {
                Ok(()) => {
                    self.last_action.insert(cpu, c.now);
                    out.push(self.event(c, cpu, kind, stale, offenders, Some(change)));
                }
                Err(SetError::Gone) => {}
                Err(SetError::Failed(e)) => {
                    log_warn!("watchdog {kind} on CPU {cpu}: {e}");
                    self.last_action.insert(cpu, c.now);
                    out.push(self.event(c, cpu, WatchdogKind::Failed, stale, offenders, Some(change)));
                }
            },
        }
    }

    /// The threads that ran on `cpu` since the previous sample: RT (and deadline) first, then by share.
    fn offenders(&mut self, cpu: u32, rates: &Rates) -> Vec<Offender> {
        let rt = |p: Policy| p.is_rt() || p == Policy::Deadline;
        let mut on: Vec<&(&Sample, f64)> =
            rates.iter().filter(|(t, pct)| t.stat.processor == cpu && *pct > 0.0).collect();
        on.sort_by(|(a, pa), (b, pb)| {
            rt(b.stat.policy).cmp(&rt(a.stat.policy)).then(pb.total_cmp(pa)).then(a.tid.cmp(&b.tid))
        });
        on.into_iter().take(OFFENDERS_MAX).map(|(t, pct)| self.offender(t, *pct)).collect()
    }

    fn offender(&mut self, t: &Sample, pct: f64) -> Offender {
        let kernel = t.stat.flags & PF_KTHREAD != 0;
        let owner = self.env.lookup.owner(t.tgid, t.tid);
        let exempt =
            owner.as_ref().is_some_and(|o| self.settings.exemptions.matches(o.uid, o.gid, &o.groups, &t.stat.comm));
        let user = owner.as_ref().map_or_else(|| "?".to_string(), |o| self.user_name(o.uid));
        let gids = owner.as_ref().map_or_else(Vec::new, |o| {
            let mut g: Vec<u32> = std::iter::once(o.gid).chain(o.groups.iter().copied()).collect();
            g.sort_unstable();
            g.dedup();
            g
        });
        Offender {
            tgid: t.tgid,
            tid: t.tid,
            comm: clean(&t.stat.comm, COMM_MAX),
            uid: owner.map(|o| o.uid),
            user,
            gids,
            policy: t.stat.policy,
            priority: u8::try_from(t.stat.rt_priority).unwrap_or(u8::MAX),
            cpu_percent: (pct * 10.0).round() / 10.0,
            exempt,
            kernel,
        }
    }

    fn user_name(&mut self, uid: u32) -> String {
        let accounts = &self.env.accounts;
        self.user_names
            .entry(uid)
            .or_insert_with(|| clean(&accounts.user_name(uid).unwrap_or_else(|| uid.to_string()), NAME_MAX))
            .clone()
    }

    /// An event, `enforced` as the mode says (a `Failed` only arises in enforce).
    fn event(
        &self,
        c: &Check,
        cpu: u32,
        kind: WatchdogKind,
        staleness: Duration,
        offenders: Vec<Offender>,
        change: Option<Change>,
    ) -> WatchdogEvent {
        let enforced = self.settings.mode == Mode::Enforce;
        let ev = WatchdogEvent {
            host: self.settings.host.clone(),
            at: c.at,
            cpu,
            kind,
            staleness,
            offenders,
            change,
            enforced,
        };
        log_info!("{}", describe_watchdog(&ev));
        ev
    }
}

/// The canary threads, one per CPU.
pub trait Canaries: Send {
    fn start(&mut self, cpu: u32) -> anyhow::Result<()>;
    /// Never waits for the thread: a canary on a starved CPU may not run again soon.
    fn stop(&mut self, cpu: u32);
    fn running(&self) -> CpuSet;
    /// Last stamp of each running canary.
    fn stamps(&self) -> BTreeMap<u32, Instant>;
}

/// The watched set, its canaries and the sentinel.
pub struct Watchdog {
    sentinel: Sentinel,
    canaries: Box<dyn Canaries>,
    watched: CpuSet,
    /// CPUs whose canary could not be started; logged once until one starts.
    start_failed: BTreeSet<u32>,
}

impl Watchdog {
    /// The watched set starts as `canary_cpus` resolved against the CPUs of now.
    pub fn new(
        sentinel: Sentinel,
        canaries: Box<dyn Canaries>,
        canary_cpus: &CpuChoice,
        online: &CpuSet,
        housekeeping: &CpuSet,
    ) -> Self {
        let watched = canary_cpus.resolve(online, housekeeping);
        Self { sentinel, canaries, watched, start_failed: BTreeSet::new() }
    }

    pub fn watched(&self) -> &CpuSet {
        &self.watched
    }

    pub fn running(&self) -> CpuSet {
        self.canaries.running()
    }

    pub fn staleness(&self) -> &BTreeMap<u32, Duration> {
        self.sentinel.staleness()
    }

    /// Canaries on exactly the watched CPUs that are online.
    pub fn reconcile(&mut self, online: &CpuSet) {
        let want = self.watched.intersection(online);
        let running = self.canaries.running();
        let gone = running.difference(&want);
        for cpu in gone.iter() {
            self.canaries.stop(cpu);
        }
        self.sentinel.forget(&gone);
        for cpu in want.difference(&running).iter() {
            match self.canaries.start(cpu) {
                Ok(()) => {
                    self.start_failed.remove(&cpu);
                }
                Err(e) => {
                    if self.start_failed.insert(cpu) {
                        log_warn!("canary on CPU {cpu}: {}", crate::text::clean_error(&e));
                    }
                }
            }
        }
    }

    pub fn check(&mut self, now: Instant, at: SystemTime, cpus: &Cpus, threads: Vec<Sample>) -> Vec<WatchdogEvent> {
        self.reconcile(&cpus.online);
        let stamps = self.canaries.stamps();
        self.sentinel.check(Check {
            now,
            at,
            allowed: &cpus.allowed,
            housekeeping: &cpus.housekeeping,
            stamps: &stamps,
            threads,
        })
    }

    /// A request from the control socket, by `uid`. Each change is logged with the caller.
    pub fn command(&mut self, req: &Request, uid: u32, cpus: &Cpus) -> Reply {
        let (verb, arg) = match req {
            Request::Status => return self.reply(),
            Request::Start { cpus } => ("start", cpus),
            Request::Stop { cpus } => ("stop", cpus),
        };
        let choice: CpuChoice = match arg.parse() {
            Ok(c) => c,
            Err(e) => return Reply::error(format!("{verb}: {e:#}")),
        };
        let set = choice.resolve(&cpus.online, &cpus.housekeeping);
        self.watched = if verb == "start" { self.watched.union(&set) } else { self.watched.difference(&set) };
        log_info!("canary {verb} {choice} by uid {uid}: watched CPUs now {}", self.watched);
        self.reconcile(&cpus.online);
        self.reply()
    }

    fn reply(&self) -> Reply {
        Reply::status(&self.watched, &self.canaries.running(), self.sentinel.staleness())
    }
}

/// The CPU sets a check runs against.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cpus {
    pub online: CpuSet,
    pub allowed: CpuSet,
    pub housekeeping: CpuSet,
}

/// What the watchdog says at start about where it cannot see.
pub fn start_warning(housekeeping: &CpuSet) -> Option<String> {
    (housekeeping.len() == 1).then(|| {
        format!(
            "only one housekeeping CPU ({housekeeping}): the sentinel runs there and cannot watch it while a \
             thread above [self] priority starves it"
        )
    })
}
