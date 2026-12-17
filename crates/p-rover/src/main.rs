//! `prover`: one command per question about a realtime host.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use clap::{Args, Parser, Subcommand, ValueEnum};
use p_roc::{CpuSet, Root};
use p_rover::observe::{clock, cmdline, hung, irq, lastboot, nic, procs, sched, serial};
use p_rover::probe::jitter;
use p_rover::probe::nic_sweep;
use p_rover::probe::session;
use p_rover::probe::store::{self, Which};
use p_rover::{Config, Env, Error, Report, render};
use p_rover::{analyze, apply};

#[derive(Copy, Clone, Debug, ValueEnum)]
enum Format {
    Text,
    Json,
}

/// Diagnoses realtime behaviour of a Linux host. Exit codes: 0 nothing above
/// info, 1 warnings, 2 critical findings, 3 the diagnostic failed, 4 refused
/// (bad arguments, a limit, a guard, a missing --arm).
#[derive(Parser)]
#[command(name = "prover", version)]
struct Cli {
    /// Output format.
    #[arg(long, value_enum, default_value = "text", global = true)]
    format: Format,
    /// Write the output to a file instead of stdout.
    #[arg(long, global = true)]
    output: Option<PathBuf>,
    /// Configuration file (default /etc/p-rover.toml).
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    /// Read from a copy of the system's files instead: the /proc, /sys, /dev, /etc and /boot trees.
    #[command(flatten)]
    roots: Roots,
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Args)]
struct Roots {
    /// Alternative /proc.
    #[arg(long, global = true, hide = true)]
    proc_root: Option<PathBuf>,
    /// Alternative /sys.
    #[arg(long, global = true, hide = true)]
    sys_root: Option<PathBuf>,
    /// Alternative /dev.
    #[arg(long, global = true, hide = true)]
    dev_root: Option<PathBuf>,
    /// Alternative /etc.
    #[arg(long, global = true, hide = true)]
    etc_root: Option<PathBuf>,
    /// Alternative /boot.
    #[arg(long, global = true, hide = true)]
    boot_root: Option<PathBuf>,
}

#[derive(Subcommand)]
enum Cmd {
    /// RT threads and every thread on an isolated CPU (cost: light).
    Procs {
        /// At most this many thread records.
        #[arg(long, default_value_t = procs::DEFAULT_MAX)]
        max: usize,
    },
    /// Two samples of the RT threads and those on or allowed onto the chosen CPUs: run, wait and switch rates (cost: light).
    Sched {
        /// CPUs to watch (a list such as 2-3); default: the isolated set.
        #[arg(long)]
        cpus: Option<CpuSet>,
        /// Sampling window, 1s to 60s.
        #[arg(long, default_value = "5s", value_parser = humantime::parse_duration)]
        duration: Duration,
        /// At most this many thread records.
        #[arg(long, default_value_t = sched::DEFAULT_MAX)]
        max: usize,
    },
    /// Link, driver, counters, rings, coalescing, queues and their IRQs of one interface (cost: light; heavy with --delta).
    Nic {
        /// The interface.
        iface: String,
        /// Report only the counters that moved over this window (1s to 300s).
        #[arg(long, value_parser = humantime::parse_duration)]
        delta: Option<Duration>,
        /// List every counter, not only errors and drops.
        #[arg(long)]
        all_stats: bool,
    },
    /// Serial ports: the console, IRQ, counters, modem lines, getty (cost: light).
    Serial,
    /// Who disciplines CLOCK_REALTIME: chrony, ptp4l, phc2sys, PTP clocks (cost: light).
    Clock,
    /// Freeze post-mortem: the previous boot's kernel log, filtered (cost: light).
    Lastboot {
        /// Boot offset: -1 the previous boot, 0 the current one.
        #[arg(long, default_value = "-1", allow_hyphen_values = true)]
        boot: String,
    },
    /// Live hang triage: tasks in D state across two samples, with wait class and kernel stack (cost: light).
    Hung {
        /// Also list tasks in S whose wait is NFS or RPC.
        #[arg(long)]
        all: bool,
        /// Time between the two samples, 1s to 60s.
        #[arg(long, default_value = "2s", value_parser = humantime::parse_duration)]
        duration: Duration,
        /// Kernel stack lines per task.
        #[arg(long, default_value_t = hung::DEFAULT_STACK_LINES)]
        stack_lines: usize,
        /// At most this many tasks.
        #[arg(long, default_value_t = hung::DEFAULT_MAX)]
        max: usize,
    },
    /// Explore one process: placement, memory, endpoints, interfaces, kernel bypass, host settings.
    Analyze {
        /// The process.
        #[arg(long)]
        pid: i32,
        /// Threads declared critical (repeatable): always listed.
        #[arg(long = "tid")]
        tids: Vec<i32>,
        /// Procfs and sysfs only, no tracing (the only mode in this version).
        #[arg(long = "static")]
        static_only: bool,
    },
    /// Live kernel command line against the declared one, kernel flavour, sysctls (cost: light).
    Cmdline,
    /// IRQ affinity, /proc/interrupts delta, timer ticks (cost: light).
    Irq {
        /// Sampling window, 1s to 60s.
        #[arg(long, default_value = "5s", value_parser = humantime::parse_duration)]
        duration: Duration,
        /// How many unflagged IRQs to show.
        #[arg(long, default_value_t = irq::DEFAULT_TOP)]
        top: usize,
    },
    /// Writes the changes a report's findings recommend, through a ledger that is the revert file (needs the privilege the knobs need).
    Apply {
        /// A report written with `--format json`.
        report: PathBuf,
        /// Only the findings with this id (repeatable).
        #[arg(long = "only")]
        only: Vec<String>,
        /// Check every change against the live value and say what would be written; write nothing.
        #[arg(long)]
        dry_run: bool,
    },
    /// Puts back what `apply` changed: the ledger directory it named, or its plan.json.
    Revert {
        /// The revert file.
        file: PathBuf,
        /// Write a knob back also where it holds another value than `apply` left.
        #[arg(long)]
        force: bool,
    },
    /// Probes load the host or change knobs; each refuses without --arm, outside the configured limits, or when a guard matches.
    Probe {
        #[command(subcommand)]
        probe: ProbeCmd,
    },
}

#[derive(Subcommand)]
enum ProbeCmd {
    /// cyclictest on the isolated CPUs: latency per CPU and the count over the threshold (cost: heavy).
    Jitter {
        /// Run it; without this the probe only reports its guards and refuses.
        #[arg(long)]
        arm: bool,
        /// How long cyclictest runs, at most `[probe.jitter] max_duration`.
        #[arg(long, default_value = "60s", value_parser = humantime::parse_duration)]
        duration: Duration,
    },
    /// Every probe ledger and where it stands: restored, running, stale (a probe died), kept (an apply's revert file).
    Status,
    /// Puts back what a probe left: one ledger by id, or every stale one.
    Restore {
        /// Write a knob back also where it holds another value than the probe left.
        #[arg(long)]
        force: bool,
        /// Restore every stale ledger.
        #[arg(long, conflicts_with = "id")]
        all: bool,
        /// The ledger's id, as `probe status` lists it.
        id: Option<String>,
    },
    /// Loopback harness on the configured cabled pair: frames from the sender to the measured receiver under a matrix of ring size, rx coalescing, IRQ core and an RT hog (cost: heavy).
    NicSweep {
        /// The measured receiver: the second interface of `[probe.nic_sweep] pair`.
        iface: String,
        /// Run it; without this the probe only reports its guards and refuses.
        #[arg(long)]
        arm: bool,
        /// `quick`: the fault cell and one knob flipped at a time; `full`: all 16 cells. Default: the configured one.
        #[arg(long)]
        matrix: Option<nic_sweep::Matrix>,
        /// The load of one cell, at most `[probe.nic_sweep] cell_max_duration`. Default: the configured one.
        #[arg(long, value_parser = humantime::parse_duration)]
        cell: Option<Duration>,
    },
}

fn run(cli: &Cli) -> Result<Report, Error> {
    let mut env = Env::system(Config::load(cli.config.as_deref())?);
    let r = &cli.roots;
    let sys = Root::system();
    env.root = Root::new(
        r.proc_root.clone().unwrap_or(sys.proc),
        r.sys_root.clone().unwrap_or(sys.sys),
        r.dev_root.clone().unwrap_or(sys.dev),
    );
    if let Some(p) = &r.etc_root {
        env.etc = p.clone();
    }
    if let Some(p) = &r.boot_root {
        env.boot = p.clone();
    }
    match &cli.command {
        Cmd::Procs { max } => procs::run(&env, &procs::Args { max: *max }),
        Cmd::Sched { cpus, duration, max } => {
            sched::run(&env, &sched::Args { cpus: cpus.clone(), duration: *duration, max: *max })
        }
        Cmd::Nic { iface, delta, all_stats } => {
            nic::run(&env, &nic::Args { iface: iface.clone(), delta: *delta, all_stats: *all_stats })
        }
        Cmd::Serial => serial::run(&env),
        Cmd::Clock => clock::run(&env),
        Cmd::Lastboot { boot } => lastboot::run(&env, &lastboot::Args { boot: boot.clone() }),
        Cmd::Hung { all, duration, stack_lines, max } => {
            hung::run(&env, &hung::Args { all: *all, duration: *duration, stack_lines: *stack_lines, max: *max })
        }
        Cmd::Analyze { pid, tids, static_only } => {
            analyze::run(&env, &analyze::Args { pid: *pid, tids: tids.clone(), static_only: *static_only })
        }
        Cmd::Cmdline => cmdline::run(&env),
        Cmd::Irq { duration, top } => irq::run(&env, &irq::Args { duration: *duration, top: *top }),
        Cmd::Probe { probe: ProbeCmd::Jitter { arm, duration } } => {
            // An armed probe changes the live host: never with the files of another one.
            if *arm {
                live_only(&env, "probe jitter --arm")?;
            }
            jitter::run(&env, &jitter::Args { arm: *arm, duration: *duration })
        }
        Cmd::Probe { probe: ProbeCmd::Status } => {
            let mut knobs = p_roc::sys::SystemKnobs { root: env.root.clone() };
            store::status(&env, &mut knobs)
        }
        Cmd::Probe { probe: ProbeCmd::Restore { force, all, id } } => {
            let which = match (id, all) {
                (Some(id), false) => Which::Id(id.clone()),
                (None, true) => Which::All,
                _ => return Err(Error::Refused("probe restore needs a ledger id or --all".into())),
            };
            live_only(&env, "probe restore")?;
            session::with_system(&env, |h| store::restore(&env, h.knobs, &which, *force))
        }
        Cmd::Apply { report, only, dry_run } => {
            if !*dry_run {
                live_only(&env, "apply")?;
            }
            apply::run(&env, &apply::Args { report: report.clone(), only: only.clone(), dry_run: *dry_run }, None)
        }
        Cmd::Revert { file, force } => {
            live_only(&env, "revert")?;
            apply::revert(&env, file, *force, None)
        }
        Cmd::Probe { probe: ProbeCmd::NicSweep { iface, arm, matrix, cell } } => {
            if *arm {
                live_only(&env, "probe nic-sweep --arm")?;
            }
            nic_sweep::run(&env, &nic_sweep::Args { arm: *arm, iface: iface.clone(), matrix: *matrix, cell: *cell })
        }
    }
}

/// What writes knobs reads the host's own files: not a copy under `--proc-root` and the others.
fn live_only(env: &Env, what: &str) -> Result<(), Error> {
    let sys = Root::system();
    if env.root.proc != sys.proc
        || env.root.sys != sys.sys
        || env.root.dev != sys.dev
        || env.etc != Path::new("/etc")
        || env.boot != Path::new("/boot")
    {
        return Err(Error::Refused(format!(
            "{what} works on the live host: --proc-root, --sys-root, --dev-root, --etc-root and --boot-root are for reading"
        )));
    }
    Ok(())
}

fn emit(cli: &Cli, report: &Report) -> Result<(), Error> {
    let body = match cli.format {
        Format::Text => render::text(report),
        Format::Json => {
            let mut s = serde_json::to_string_pretty(report).map_err(std::io::Error::other)?;
            s.push('\n');
            s
        }
    };
    match &cli.output {
        Some(p) => std::fs::write(p, body)?,
        None => std::io::stdout().write_all(body.as_bytes())?,
    }
    Ok(())
}

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(c) => c,
        Err(e) => {
            let help = !e.use_stderr();
            let _ = e.print();
            return ExitCode::from(if help { 0 } else { 4 });
        }
    };
    match run(&cli).and_then(|r| emit(&cli, &r).map(|()| r.exit_code())) {
        Ok(code) => ExitCode::from(code as u8),
        Err(e) => {
            eprintln!("prover: {e}");
            ExitCode::from(e.exit_code() as u8)
        }
    }
}
