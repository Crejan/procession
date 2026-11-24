//! `plumber`: lists iceoryx2 services, decodes their samples, measures their timing.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use clap::{Parser, Subcommand, ValueEnum};
use p_lumber::config::Paths;
use p_lumber::{Config, Error, Pattern, rt};

#[derive(Copy, Clone, Debug, ValueEnum)]
enum Format {
    Text,
    Json,
}

/// A plumber for zero-copy IPC. Exit codes: 0 ok, 3 failed, 4 refused (a usage error, an option this host or build
/// does not allow).
#[derive(Parser)]
#[command(name = "plumber", version)]
struct Cli {
    /// Output format.
    #[arg(long, value_enum, default_value = "text", global = true)]
    format: Format,
    /// Settings file (default /etc/p-lumber.toml).
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    /// Patterns per service glob (default ~/.config/p-lumber/types.toml).
    #[arg(long, global = true)]
    types: Option<PathBuf>,
    #[command(subcommand)]
    command: Cmd,
}

fn duration_arg(s: &str) -> Result<Duration, String> {
    humantime::parse_duration(s)
        .ok()
        .filter(|d| !d.is_zero())
        .ok_or_else(|| "not a positive duration such as 10s".to_owned())
}

#[derive(Subcommand)]
enum Cmd {
    /// Services: name, messaging pattern, payload type, size and alignment, publishers and subscribers.
    List {
        /// Only services whose name matches this glob.
        glob: Option<String>,
    },
    /// Nodes with name, pid, comm and state.
    Nodes,
    /// The static configuration of one service.
    Inspect {
        /// The service.
        service: String,
    },
    /// Samples as they arrive, decoded by a pattern or as hex.
    Echo {
        /// The service.
        service: String,
        /// Payload pattern, such as "<seq:Q ts_ns:Q 6d"; default: the first matching [[type]].
        #[arg(long)]
        pattern: Option<String>,
        /// Stop after this many samples.
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
        count: Option<u64>,
    },
    /// Arrival statistics: rate, intervals, jitter, payload sizes, loss.
    Stat {
        /// The service.
        service: String,
        /// Payload pattern; a field named seq gives loss. Default: the first matching [[type]].
        #[arg(long)]
        pattern: Option<String>,
        /// Measuring window (default [stat] duration, else 10s).
        #[arg(long, value_parser = duration_arg)]
        duration: Option<Duration>,
        /// Nominal period in microseconds; default: the median interval.
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..))]
        period: Option<u64>,
        /// CPU of the measuring thread (Linux only).
        #[arg(long)]
        cpu: Option<u32>,
        /// SCHED_FIFO priority of the measuring thread, 1 to 99 (Linux only).
        #[arg(long, value_parser = clap::value_parser!(u8).range(1..=99))]
        priority: Option<u8>,
    },
    /// Benchmark of a pub/sub path; refused: this version does not have it.
    Bench {
        /// Ignored.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, hide = true)]
        rest: Vec<String>,
    },
    /// Live view; refused: this version does not have it.
    Tui,
}

fn no_transport() -> Error {
    Error::Refused("this build has no iceoryx2 transport".into())
}

/// A `--pattern` that does not parse is a usage error.
fn pattern_arg(pattern: Option<&str>) -> Result<(), Error> {
    if let Some(p) = pattern {
        Pattern::parse(p).map_err(|e| Error::Refused(format!("--pattern: {e}")))?;
    }
    Ok(())
}

fn run(cli: &Cli) -> Result<(), Error> {
    let cfg = Config::load(&Paths { system: cli.config.clone(), types: cli.types.clone() })?;
    // No subcommand produces output in this build.
    let _ = cli.format;
    match &cli.command {
        Cmd::List { glob } => {
            if let Some(g) = glob {
                globset::Glob::new(g).map_err(|_| Error::Refused("the glob is not valid".into()))?;
            }
            Err(no_transport())
        }
        Cmd::Nodes | Cmd::Inspect { .. } => Err(no_transport()),
        Cmd::Echo { pattern, .. } => {
            pattern_arg(pattern.as_deref())?;
            Err(no_transport())
        }
        Cmd::Stat { pattern, cpu, priority, .. } => {
            pattern_arg(pattern.as_deref())?;
            rt::check(cpu.or(cfg.stat.cpu), priority.or(cfg.stat.priority))?;
            Err(no_transport())
        }
        Cmd::Bench { .. } => Err(Error::Refused("bench is not built in this version".into())),
        Cmd::Tui => Err(Error::Refused("tui is not built in this version".into())),
    }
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
    match run(&cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("plumber: {e}");
            ExitCode::from(e.exit_code())
        }
    }
}
