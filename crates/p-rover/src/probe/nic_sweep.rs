//! `probe nic-sweep`: a loopback harness on the configured cabled pair. The peer sends cyclic bursts
//! of synthetic frames, the receiver `<if>` takes them, under a matrix of ring size, rx coalescing,
//! IRQ core and an RT hog; per cell the receiver's drop counters and the frames lost between the
//! two sockets. Every knob it changes (ring, coalescing, IRQ affinity, admin state) goes through the
//! probe ledger, which holds it on disk before it is written and puts it back on every way out.
//!
//! The load itself (frames, sink, hog) is a [`Rig`]: [`super::sweep_load`] on the live host, a
//! stand-in in tests. The load runs as threads of this process, so it ends with the process and
//! leaves no child to restore.

use std::collections::BTreeMap;
use std::io;
use std::str::FromStr;
use std::time::{Duration, Instant};

use p_roc::change::{Applied, Change};
use p_roc::ledger::Ledger;
use p_roc::net;
use p_roc::sys::{Knobs, SystemKnobs};
use p_roc::{CpuSet, irq};
use serde::Serialize;

use crate::config::NicSweepConfig;
use crate::env::Env;
use crate::error::Error;
use crate::observe::{self, nic};
use crate::probe::session::{self, Hands};
use crate::probe::{signals, store, sweep_load};
use crate::report::{Cost, Mode, Report};

/// Frames of the pre-flight.
pub const PREFLIGHT_FRAMES: u32 = 50;

/// What a cell costs besides its load: the settle after the knobs and the drain of the sink.
pub const CELL_OVERHEAD: Duration = Duration::from_secs(2);

/// How long the link and the driver get after a knob changed, before frames are counted.
const SETTLE: Duration = Duration::from_secs(1);

/// Setup before the first cell: link, settle, pre-flight.
const SETUP: Duration = Duration::from_secs(6);

/// The cells run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Matrix {
    /// The fault cell plus one knob flipped at a time: 5 cells.
    Quick,
    /// All 16 cells.
    Full,
}

impl FromStr for Matrix {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "quick" => Ok(Self::Quick),
            "full" => Ok(Self::Full),
            other => Err(format!("{other:?} is not quick or full")),
        }
    }
}

/// Arguments of `probe nic-sweep`.
#[derive(Clone, Debug)]
pub struct Args {
    /// `--arm`: without it the probe refuses.
    pub arm: bool,
    /// `<if>`, the measured receiver.
    pub iface: String,
    /// `--matrix`; the configured one when absent.
    pub matrix: Option<Matrix>,
    /// `--cell`; the configured one when absent.
    pub cell: Option<Duration>,
}

/// One cell of the matrix: every axis at its fault value or at its good value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Cell {
    /// The small ring (`ring_small`), else the ring the receiver had.
    pub small_ring: bool,
    /// rx coalescing at `coalesce_us`, else 0.
    pub coalescing: bool,
    /// The receiver's IRQ on the dirty CPU (the one the hog runs on), else on the clean one.
    pub irq_on_dirty: bool,
    /// An RT hog on the dirty CPU.
    pub hog: bool,
}

impl Cell {
    /// Every axis at its fault value.
    pub const FAULT: Self = Self { small_ring: true, coalescing: true, irq_on_dirty: true, hog: true };
}

/// The cells of `matrix`, the fault cell first.
#[must_use]
pub fn cells(matrix: Matrix) -> Vec<Cell> {
    let f = Cell::FAULT;
    match matrix {
        Matrix::Quick => vec![
            f,
            Cell { small_ring: false, ..f },
            Cell { coalescing: false, ..f },
            Cell { irq_on_dirty: false, ..f },
            Cell { hog: false, ..f },
        ],
        Matrix::Full => (0..16u8)
            .rev()
            .map(|n| Cell { small_ring: n & 8 != 0, coalescing: n & 4 != 0, irq_on_dirty: n & 2 != 0, hog: n & 1 != 0 })
            .collect(),
    }
}

/// `[probe.nic_sweep]` and the arguments, checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The sender, the first of the pair.
    pub sender: String,
    /// The receiver, the second of the pair, which `<if>` names.
    pub receiver: String,
    /// The cells.
    pub matrix: Matrix,
    /// The load of one cell.
    pub cell: Duration,
    /// The whole sweep may not run longer than this.
    pub max_duration: Duration,
    /// The small ring.
    pub ring_small: u32,
    /// The coalescing under test.
    pub coalesce_us: u32,
    /// Bursts per second.
    pub freq_hz: u32,
    /// Frames per burst.
    pub burst: u32,
    /// Bytes per frame.
    pub frame_bytes: u32,
    /// FIFO priority of the hog.
    pub hog_priority: u8,
}

impl Limits {
    /// What the sweep is expected to take.
    #[must_use]
    pub fn estimate(&self) -> Duration {
        let n = u32::try_from(cells(self.matrix).len()).unwrap_or(u32::MAX);
        SETUP + (self.cell + CELL_OVERHEAD) * n
    }
}

fn valid_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 15 && n.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// The limits of the configuration, checked against the arguments.
///
/// # Errors
/// Every reason the configuration or the arguments refuse the probe.
pub fn limits(cfg: &NicSweepConfig, args: &Args) -> Result<Limits, Vec<String>> {
    let mut why = Vec::new();
    let mut dur = |what: &str, s: &str| match humantime::parse_duration(s) {
        Ok(d) => Some(d),
        Err(e) => {
            why.push(format!("[probe.nic_sweep] {what} {s:?}: {e}"));
            None
        }
    };
    let max_duration = dur("max_duration", &cfg.max_duration);
    let cell_max = dur("cell_max_duration", &cfg.cell_max_duration);
    let cell_cfg = dur("cell_duration", &cfg.cell_duration);
    for (what, d) in [("max_duration", max_duration), ("cell_max_duration", cell_max)] {
        if let Some(d) = d.filter(|d| *d > super::LONGEST_MAX_DURATION) {
            why.push(format!(
                "[probe.nic_sweep] {what} {} is above the longest allowed, {}",
                humantime::format_duration(d),
                humantime::format_duration(super::LONGEST_MAX_DURATION)
            ));
        }
    }
    let matrix = match args.matrix {
        Some(m) => Some(m),
        None => cfg.matrix.parse().map_err(|e| why.push(format!("[probe.nic_sweep] matrix: {e}"))).ok(),
    };
    let cell = args.cell.or(cell_cfg);
    let (sender, receiver) = match cfg.pair.as_slice() {
        [s, r] if valid_name(s) && valid_name(r) && s != r => (Some(s.clone()), Some(r.clone())),
        _ => {
            why.push("[probe.nic_sweep] pair must be two different interface names, [sender, receiver]".into());
            (None, None)
        }
    };
    if receiver.as_deref().is_some_and(|r| r != args.iface) {
        why.push(format!("{} is not the receiver of the configured pair ({})", args.iface, cfg.pair.join(", ")));
    }
    if cell.is_some_and(|c| c < Duration::from_secs(1)) {
        why.push("the cell must be at least 1s".into());
    }
    if let (Some(c), Some(max)) = (cell, cell_max)
        && c > max
    {
        why.push(format!(
            "the cell {} exceeds cell_max_duration {}",
            humantime::format_duration(c),
            humantime::format_duration(max)
        ));
    }
    if !(1..=99).contains(&cfg.hog_priority) {
        why.push("[probe.nic_sweep] hog_priority must be 1 to 99".into());
    }
    if cfg.ring_small == 0 {
        why.push("[probe.nic_sweep] ring_small must be above 0".into());
    }
    if cfg.coalesce_us == 0 {
        why.push("[probe.nic_sweep] coalesce_us must be above 0".into());
    }
    if !(1..=100_000).contains(&cfg.freq_hz) {
        why.push("[probe.nic_sweep] freq_hz must be 1 to 100000".into());
    }
    if !(1..=1024).contains(&cfg.burst) || u64::from(cfg.freq_hz) * u64::from(cfg.burst) > 1_000_000 {
        why.push("[probe.nic_sweep] burst must be 1 to 1024, and freq_hz × burst at most 1000000 frames/s".into());
    }
    if !(60..=1514).contains(&cfg.frame_bytes) {
        why.push("[probe.nic_sweep] frame_bytes must be 60 to 1514".into());
    }
    let limits = match (sender, receiver, matrix, cell, max_duration) {
        (Some(sender), Some(receiver), Some(matrix), Some(cell), Some(max_duration)) if why.is_empty() => {
            Some(Limits {
                sender,
                receiver,
                matrix,
                cell,
                max_duration,
                ring_small: cfg.ring_small,
                coalesce_us: cfg.coalesce_us,
                freq_hz: cfg.freq_hz,
                burst: cfg.burst,
                frame_bytes: cfg.frame_bytes,
                hog_priority: cfg.hog_priority,
            })
        }
        _ => None,
    };
    if let Some(l) = limits.as_ref().filter(|l| l.estimate() > l.max_duration) {
        why.push(format!(
            "the sweep takes about {} ({} cells), more than max_duration {}",
            humantime::format_duration(l.estimate()),
            cells(l.matrix).len(),
            humantime::format_duration(l.max_duration)
        ));
        return Err(why);
    }
    limits.ok_or(why)
}

/// What the rig is asked to do for one cell, or for the pre-flight.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Load {
    /// How long the sender runs.
    pub duration: Duration,
    /// Bursts per second.
    pub freq_hz: u32,
    /// Frames per burst.
    pub burst: u32,
    /// Bytes per frame.
    pub frame_bytes: u32,
    /// The sender stops after this many frames, when set.
    pub max_frames: Option<u64>,
    /// The CPU of the sender: a housekeeping one.
    pub sender_cpu: u32,
    /// The CPU of the sink: the clean one.
    pub sink_cpu: u32,
    /// The hog: the dirty CPU and its FIFO priority.
    pub hog: Option<(u32, u8)>,
}

/// What one load did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Exchange {
    /// Frames the sender put on the wire.
    pub sent: u64,
    /// Frames the sink took.
    pub received: u64,
}

/// The load: frames from the sender's interface to the receiver's, a sink, a hog. A stand-in in
/// tests; [`sweep_load::PacketRig`] on the host.
pub trait Rig {
    /// Runs `load` and returns when it ended or `stop` held; the hog and the sink end with it.
    ///
    /// # Errors
    /// What stopped the load: a send that failed for good, a hog that could not get its priority.
    fn exchange(&mut self, load: &Load, stop: &dyn Fn() -> bool) -> io::Result<Exchange>;
}

/// The receiver's drop counters, by the names the drivers use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
struct Drops {
    rx_missed: Option<u64>,
    rx_fifo: Option<u64>,
    rx_no_buffer: Option<u64>,
}

impl Drops {
    fn read(env: &Env, iface: &str) -> Self {
        let mut all = net::statistics(&env.root, iface).unwrap_or_default();
        all.extend(env.ethtool.query(iface).0.stats);
        let get = |names: [&str; 2]| names.iter().find_map(|n| all.get(*n).copied());
        Self {
            rx_missed: get(["rx_missed", "rx_missed_errors"]),
            rx_fifo: get(["rx_fifo", "rx_fifo_errors"]),
            rx_no_buffer: get(["rx_no_buffer", "rx_no_buffer_count"]),
        }
    }

    fn since(self, before: Self) -> Self {
        let d = |a: Option<u64>, b: Option<u64>| Some(a?.saturating_sub(b?));
        Self {
            rx_missed: d(self.rx_missed, before.rx_missed),
            rx_fifo: d(self.rx_fifo, before.rx_fifo),
            rx_no_buffer: d(self.rx_no_buffer, before.rx_no_buffer),
        }
    }
}

#[derive(Serialize)]
#[serde(tag = "type")]
enum Rec<'a> {
    #[serde(rename = "nic_sweep_plan")]
    Plan {
        sender: &'a str,
        receiver: &'a str,
        matrix: Matrix,
        cells: usize,
        cell_s: u64,
        estimate_s: u64,
        sender_cpu: u32,
        dirty_cpu: u32,
        clean_cpu: u32,
        irqs: &'a [u32],
        ring: (u32, u32),
        ring_small: u32,
        coalesce_us: u32,
    },
    #[serde(rename = "nic_sweep_preflight")]
    Preflight { sent: u64, received: u64 },
    #[serde(rename = "nic_sweep_cell")]
    Cell {
        cell: usize,
        #[serde(flatten)]
        knobs: Cell,
        /// The values the knobs read back after they were written.
        ring: String,
        rx_usecs: String,
        irq_affinity: &'a BTreeMap<u32, String>,
        #[serde(flatten)]
        drops: Drops,
        sent: u64,
        received: u64,
        application_lost: u64,
    },
    #[serde(rename = "nic_sweep_run")]
    Run { ledger: &'a str, ended: String, cells_done: usize, restored_clean: bool },
}

/// What the live host looked like before anything was changed.
struct Start {
    sender_index: u32,
    receiver_index: u32,
    sender_up: bool,
    receiver_up: bool,
    ring: (u32, u32),
    usecs: u32,
    irqs: Vec<u32>,
}

/// Everything the sweep needs, found without a write.
struct Prepared {
    limits: Limits,
    sender_cpu: u32,
    dirty: u32,
    clean: u32,
    start: Start,
}

fn knob<T>(what: &str, r: io::Result<T>, reasons: &mut Vec<String>) -> Option<T> {
    r.map_err(|e| reasons.push(format!("cannot read {what}: {e}"))).ok()
}

/// The limits, the CPUs and the live values: reasons to refuse where one is missing.
fn prepare(env: &Env, args: &Args, cpus: &observe::Cpus, k: &mut dyn Knobs) -> Result<Prepared, Vec<String>> {
    let limits = limits(&env.config.probe.nic_sweep, args)?;
    let mut reasons = Vec::new();
    let isolated: Vec<u32> = cpus.isolated.iter().collect();
    let sender_cpu = cpus.housekeeping.iter().next();
    if isolated.len() < 2 {
        reasons.push("fewer than two isolated CPUs (the dirty one: IRQ and hog, the clean one: IRQ and sink)".into());
    }
    if sender_cpu.is_none() {
        reasons.push("no housekeeping CPU for the sender".into());
    }
    let mut irqs = Vec::new();
    for name in [&limits.sender, &limits.receiver] {
        if net::interface(&env.root, name).is_err() {
            reasons.push(format!("no interface {name}"));
        }
    }
    if let Ok(interface) = net::interface(&env.root, &limits.receiver) {
        irqs = nic::irq_numbers(&interface, &irq::read_interrupts(&env.root));
        if irqs.is_empty() {
            reasons.push(format!("no IRQ of {} found", limits.receiver));
        }
    }
    let (rx, tx) = (limits.receiver.as_str(), limits.sender.as_str());
    let start = (
        knob("the index of the receiver", k.if_index(rx), &mut reasons),
        knob("the index of the sender", k.if_index(tx), &mut reasons),
        knob("the admin state of the sender", k.link_up(tx), &mut reasons),
        knob("the admin state of the receiver", k.link_up(rx), &mut reasons),
        knob("the ring of the receiver", k.ring(rx), &mut reasons),
        knob("rx-usecs of the receiver", k.rx_usecs(rx), &mut reasons),
    );
    if let (
        Some(_),
        (Some(receiver_index), Some(sender_index), Some(sender_up), Some(receiver_up), Some(ring), Some(usecs)),
    ) = (sender_cpu, start)
    {
        if ring.0 <= limits.ring_small {
            reasons.push(format!("the receiver's ring {} is not above ring_small {}", ring.0, limits.ring_small));
        }
        if usecs != 0 {
            reasons.push(format!("the receiver's rx-usecs is {usecs}, the sweep compares against 0"));
        }
        if let ([dirty, clean, ..], true, Some(sender_cpu)) = (isolated.as_slice(), reasons.is_empty(), sender_cpu) {
            return Ok(Prepared {
                limits,
                sender_cpu,
                dirty: *dirty,
                clean: *clean,
                start: Start { sender_index, receiver_index, sender_up, receiver_up, ring, usecs, irqs },
            });
        }
    }
    Err(reasons)
}

/// How the sweep ended, when it did not complete.
#[derive(Debug, PartialEq, Eq)]
enum Halt {
    Signal(i32),
    Cap,
    /// A refusal found after a knob was touched (the loop is not closed).
    Refused(String),
    Failed(String),
}

fn io_halt(what: &str, e: io::Error) -> Halt {
    Halt::Failed(format!("{what}: {e}"))
}

fn errno_text(errno: i32) -> String {
    io::Error::from_raw_os_error(errno).to_string()
}

/// Writes `change` through the ledger; anything but a write that read back is a halt.
fn write(ledger: &mut Ledger<'_>, change: &Change, k: &mut dyn Knobs, what: &str) -> Result<String, Halt> {
    match ledger.apply(change, k) {
        Ok(Applied::Done { read_back }) => Ok(read_back),
        Ok(Applied::Skipped { live }) => {
            Err(Halt::Failed(format!("{what}: the live value is {live}, not the one read")))
        }
        Ok(Applied::Gone) => Err(Halt::Failed(format!("{what}: the interface or IRQ is gone"))),
        Ok(Applied::Refused { errno }) => Err(Halt::Failed(format!("{what}: refused: {}", errno_text(errno)))),
        Ok(Applied::Failed { errno }) => Err(Halt::Failed(format!("{what}: {}", errno_text(errno)))),
        Err(e) => Err(Halt::Failed(format!("{what}: the ledger: {e}"))),
    }
}

/// The sweep proper, under the ledger.
struct Sweep<'a> {
    env: &'a Env,
    p: &'a Prepared,
    rig: &'a mut dyn Rig,
    deadline: Instant,
}

impl Sweep<'_> {
    fn check(&self, hands: &Hands<'_>) -> Result<(), Halt> {
        if let Some(sig) = (hands.signal)() {
            return Err(Halt::Signal(sig));
        }
        if Instant::now() >= self.deadline { Err(Halt::Cap) } else { Ok(()) }
    }

    fn load(&self, duration: Duration, hog: bool) -> Load {
        let l = &self.p.limits;
        Load {
            duration,
            freq_hz: l.freq_hz,
            burst: l.burst,
            frame_bytes: l.frame_bytes,
            max_frames: None,
            sender_cpu: self.p.sender_cpu,
            sink_cpu: self.p.clean,
            hog: hog.then_some((self.p.dirty, l.hog_priority)),
        }
    }

    fn exchange(&mut self, hands: &Hands<'_>, load: &Load) -> Result<Exchange, Halt> {
        let (deadline, signal) = (self.deadline, hands.signal);
        let stop = move || signal().is_some() || Instant::now() >= deadline;
        let r = self.rig.exchange(load, &stop);
        self.check(hands)?;
        r.map_err(|e| Halt::Failed(format!("load: {e}")))
    }

    /// Brings the pair up when it is down, then proves the loop is closed.
    fn setup(&mut self, ledger: &mut Ledger<'_>, hands: &mut Hands<'_>, report: &mut Report) -> Result<(), Halt> {
        let (l, s) = (&self.p.limits, &self.p.start);
        for (name, index, up) in
            [(&l.sender, s.sender_index, s.sender_up), (&l.receiver, s.receiver_index, s.receiver_up)]
        {
            if !up {
                let c = Change::SetLinkUp { ifname: name.clone(), ifindex: index, from: false, to: true };
                write(ledger, &c, hands.knobs, &format!("bringing {name} up"))?;
            }
        }
        self.env.clock.pause(SETTLE);
        self.check(hands)?;
        let load = Load {
            max_frames: Some(u64::from(PREFLIGHT_FRAMES)),
            freq_hz: 1000,
            burst: 1,
            ..self.load(Duration::from_secs(1), false)
        };
        let x = self.exchange(hands, &load)?;
        report.push(&Rec::Preflight { sent: x.sent, received: x.received });
        if x.received == 0 {
            return Err(Halt::Refused(format!(
                "pre-flight: none of {PREFLIGHT_FRAMES} frames from {} arrived on {} ({} sent): the loop is not closed",
                l.sender, l.receiver, x.sent
            )));
        }
        Ok(())
    }

    /// One cell: ring, then the IRQs read again, then their affinity and the coalescing; the
    /// settle; the counters around the load.
    fn cell(
        &mut self,
        n: usize,
        cell: Cell,
        ledger: &mut Ledger<'_>,
        hands: &mut Hands<'_>,
        report: &mut Report,
    ) -> Result<(), Halt> {
        let (l, s) = (&self.p.limits, &self.p.start);
        let rx = l.receiver.as_str();

        let live = hands.knobs.ring(rx).map_err(|e| io_halt("reading the ring", e))?;
        let ring_to = (if cell.small_ring { l.ring_small } else { s.ring.0 }, s.ring.1);
        let mut ring = format!("rx {} tx {}", live.0, live.1);
        if live != ring_to {
            let c = Change::SetRing { ifname: rx.into(), ifindex: s.receiver_index, from: live, to: ring_to };
            ring = write(ledger, &c, hands.knobs, "ring")?;
        }

        // A ring change may have reset the device: its IRQs are read again, not taken from before.
        let interface = net::interface(&self.env.root, rx).map_err(|e| Halt::Failed(format!("reading {rx}: {e}")))?;
        let irqs = nic::irq_numbers(&interface, &irq::read_interrupts(&self.env.root));
        if irqs.is_empty() {
            return Err(Halt::Failed(format!("no IRQ of {rx} found after the ring change")));
        }
        let target: CpuSet = [if cell.irq_on_dirty { self.p.dirty } else { self.p.clean }].into_iter().collect();
        let mut affinity = BTreeMap::new();
        for irq in irqs {
            let from = hands.knobs.irq_affinity(irq).map_err(|e| io_halt("reading an IRQ's affinity", e))?;
            let now = if from == target {
                from.to_string()
            } else {
                let c = Change::SetIrqAffinity { irq, from, to: target.clone() };
                write(ledger, &c, hands.knobs, &format!("IRQ {irq}"))?
            };
            affinity.insert(irq, now);
        }

        let usecs_to = if cell.coalescing { l.coalesce_us } else { s.usecs };
        let usecs = hands.knobs.rx_usecs(rx).map_err(|e| io_halt("reading rx-usecs", e))?;
        let mut rx_usecs = usecs.to_string();
        if usecs != usecs_to {
            let c = Change::SetCoalesce { ifname: rx.into(), ifindex: s.receiver_index, from: usecs, to: usecs_to };
            rx_usecs = write(ledger, &c, hands.knobs, "rx-usecs")?;
        }

        self.env.clock.pause(SETTLE);
        self.check(hands)?;
        let before = Drops::read(self.env, rx);
        let load = self.load(l.cell, cell.hog);
        let x = self.exchange(hands, &load)?;
        let drops = Drops::read(self.env, rx).since(before);
        report.push(&Rec::Cell {
            cell: n,
            knobs: cell,
            ring,
            rx_usecs,
            irq_affinity: &affinity,
            drops,
            sent: x.sent,
            received: x.received,
            application_lost: x.sent.saturating_sub(x.received),
        });
        Ok(())
    }

    fn run(
        &mut self,
        ledger: &mut Ledger<'_>,
        hands: &mut Hands<'_>,
        report: &mut Report,
        done: &mut usize,
    ) -> Result<(), Halt> {
        self.setup(ledger, hands, report)?;
        for (n, cell) in cells(self.p.limits.matrix).into_iter().enumerate() {
            self.check(hands)?;
            self.cell(n, cell, ledger, hands, report)?;
            *done += 1;
        }
        Ok(())
    }
}

/// Runs `probe nic-sweep`: limits and guards first; refused unless every one passes and `--arm` is
/// given, otherwise the sweep runs under a ledger.
///
/// # Errors
/// When the configuration holds an invalid glob or regex.
pub fn run(env: &Env, args: &Args) -> Result<Report, Error> {
    run_with(env, args, None, None)
}

/// [`run`] with the hands and the rig a test brings; `None` is the live host.
///
/// # Errors
/// As [`run`].
pub fn run_with(
    env: &Env,
    args: &Args,
    hands: Option<&mut Hands<'_>>,
    rig: Option<Box<dyn Rig>>,
) -> Result<Report, Error> {
    let mut report = Report::new(env, "probe nic-sweep", Cost::Heavy);
    report.mode = Mode::Probe;
    // Reads only, so the live host's knobs serve also when the probe is not armed.
    let mut reader = SystemKnobs { root: env.root.clone() };
    let cpus = observe::cpus(env, &mut report);
    let prepared = match hands {
        Some(h) => prepare(env, args, &cpus, h.knobs).map(|p| (p, Some(h))),
        None => prepare(env, args, &cpus, &mut reader).map(|p| (p, None)),
    };
    let mut reasons = Vec::new();
    let (prepared, hands) = match prepared {
        Ok((p, h)) => (Some(p), h),
        Err(why) => {
            reasons.extend(why);
            (None, None)
        }
    };
    let targets =
        prepared.as_ref().map_or_else(|| cpus.isolated.clone(), |p| [p.dirty, p.clean].into_iter().collect::<CpuSet>());
    if let Some(p) = &prepared {
        report.push(&Rec::Plan {
            sender: &p.limits.sender,
            receiver: &p.limits.receiver,
            matrix: p.limits.matrix,
            cells: cells(p.limits.matrix).len(),
            cell_s: p.limits.cell.as_secs(),
            estimate_s: p.limits.estimate().as_secs(),
            sender_cpu: p.sender_cpu,
            dirty_cpu: p.dirty,
            clean_cpu: p.clean,
            irqs: &p.start.irqs,
            ring: p.start.ring,
            ring_small: p.limits.ring_small,
            coalesce_us: p.limits.coalesce_us,
        });
    }
    let guards = super::guards(env, &cpus.isolated, &targets)?;
    reasons.extend(super::push_guards(&mut report, &guards));
    if !args.arm {
        reasons.push("missing --arm".into());
    }
    let Some(prepared) = prepared.filter(|_| reasons.is_empty()) else {
        return Ok(super::conclude(env, report, &reasons));
    };
    // The packet sockets before the ledger: a host without CAP_NET_RAW refuses with nothing touched.
    let mut rig = match rig {
        Some(r) => r,
        None => match sweep_load::open(&prepared.limits.sender, &prepared.limits.receiver) {
            Ok(r) => Box::new(r),
            Err(e) => {
                let hint =
                    if e.kind() == io::ErrorKind::Unsupported { "" } else { " (a raw socket needs CAP_NET_RAW)" };
                let why = format!("packet sockets on the pair: {e}{hint}");
                return Ok(super::conclude(env, report, &[why]));
            }
        },
    };
    let outcome = match hands {
        Some(h) => armed(env, h, &prepared, rig.as_mut(), &mut report),
        None => session::with_system(env, |h| armed(env, h, &prepared, rig.as_mut(), &mut report)),
    };
    let (halt, done, held) = match outcome {
        Ok(x) => x,
        Err(why) => return Ok(super::conclude(env, report, &[why])),
    };
    let mut ended = None;
    match halt {
        None => {}
        Some(Halt::Refused(why)) => {
            report.push(&Rec::Run {
                ledger: &held.id,
                ended: why.clone(),
                cells_done: done,
                restored_clean: held.clean,
            });
            if !held.clean {
                report.findings.push(store::incomplete(&held.id));
            }
            return Ok(super::conclude(env, report, &[why]));
        }
        Some(Halt::Signal(sig)) => ended = Some(format!("stopped by {}", signals::name(sig))),
        Some(Halt::Cap) => ended = Some("stopped at the wall-clock cap".into()),
        Some(Halt::Failed(why)) => ended = Some(why),
    }
    if let Some(why) = &held.error {
        ended = Some(ended.map_or_else(|| why.clone(), |e| format!("{e}; {why}")));
    }
    report.push(&Rec::Run {
        ledger: &held.id,
        ended: ended.clone().unwrap_or_else(|| "completed".into()),
        cells_done: done,
        restored_clean: held.clean,
    });
    if !held.clean {
        report.findings.push(store::incomplete(&held.id));
    }
    report.failed = ended.is_some();
    observe::finish(env, &mut report);
    Ok(report)
}

/// The sweep under its ledger: what stopped it, how many cells were done, how the restore went.
fn armed(
    env: &Env,
    hands: &mut Hands<'_>,
    p: &Prepared,
    rig: &mut dyn Rig,
    report: &mut Report,
) -> Result<(Option<Halt>, usize, session::Held), String> {
    let deadline = Instant::now() + p.limits.max_duration.saturating_add(hands.cap_grace);
    let mut sweep = Sweep { env, p, rig, deadline };
    let ((halt, done), held) =
        session::under_ledger(env, hands, "probe nic-sweep", report, |ledger, hands, report| {
            let mut done = 0;
            (sweep.run(ledger, hands, report, &mut done).err(), done)
        })?;
    Ok((halt, done, held))
}
