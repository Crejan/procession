//! `probe jitter`: cyclictest on the isolated set, one thread per isolated
//! CPU at the configured priority and interval, its main thread pinned to
//! the housekeeping CPUs; min/avg/max per thread and the count at or over
//! the threshold, read from cyclictest's histogram summary.

use std::time::Duration;

use p_roc::CpuSet;
use serde::Serialize;

use crate::config::JitterConfig;
use crate::env::Env;
use crate::error::Error;
use crate::observe;
use crate::report::{Cost, Mode, Report};

/// `--duration` when none is given.
pub const DEFAULT_DURATION: Duration = Duration::from_secs(60);

/// The program run as the child.
pub const PROGRAM: &str = "cyclictest";

/// Arguments of `probe jitter`.
#[derive(Clone, Debug)]
pub struct Args {
    /// `--arm`: without it the probe refuses.
    pub arm: bool,
    /// How long cyclictest runs.
    pub duration: Duration,
}

/// `[probe.jitter]` with every key present and in range.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Longest run accepted.
    pub max_duration: Duration,
    /// SCHED_FIFO priority of the measuring threads.
    pub priority: u8,
    /// Wake-up interval.
    pub interval_us: u32,
    /// Latencies at or over this are counted.
    pub threshold_us: u32,
}

/// The limits of the configuration, checked against `duration`.
///
/// # Errors
/// Every reason the configuration or the duration refuses the probe.
pub fn limits(cfg: &JitterConfig, duration: Duration) -> Result<Limits, Vec<String>> {
    let mut why = Vec::new();
    let mut need = |key: &str, set: bool| {
        if !set {
            why.push(format!("[probe.jitter] {key} is not set"));
        }
    };
    need("max_duration", cfg.max_duration.is_some());
    need("priority", cfg.priority.is_some());
    need("interval_us", cfg.interval_us.is_some());
    need("threshold_us", cfg.threshold_us.is_some());
    let max_duration = cfg.max_duration.as_deref().and_then(|s| match humantime::parse_duration(s) {
        Ok(d) => Some(d),
        Err(e) => {
            why.push(format!("[probe.jitter] max_duration {s:?}: {e}"));
            None
        }
    });
    if cfg.priority.is_some_and(|p| !(1..=99).contains(&p)) {
        why.push("[probe.jitter] priority must be 1 to 99".into());
    }
    if cfg.interval_us == Some(0) {
        why.push("[probe.jitter] interval_us must be above 0".into());
    }
    if cfg.threshold_us == Some(0) {
        why.push("[probe.jitter] threshold_us must be above 0".into());
    }
    if duration < Duration::from_secs(1) {
        why.push("--duration must be at least 1s".into());
    }
    if let Some(max) = max_duration.filter(|m| duration > *m) {
        why.push(format!(
            "--duration {} exceeds max_duration {}",
            humantime::format_duration(duration),
            humantime::format_duration(max)
        ));
    }
    match (max_duration, cfg.priority, cfg.interval_us, cfg.threshold_us) {
        (Some(max_duration), Some(priority), Some(interval_us), Some(threshold_us)) if why.is_empty() => {
            Ok(Limits { max_duration, priority, interval_us, threshold_us })
        }
        _ => Err(why),
    }
}

/// cyclictest's arguments (rt-tests 2.x): one FIFO thread per CPU of
/// `cpus`, the main thread on `main_cpus`, a histogram as wide as the
/// threshold so its overflow count is the count at or over it.
#[must_use]
pub fn cyclictest_args(l: &Limits, cpus: &CpuSet, main_cpus: &CpuSet, duration: Duration) -> Vec<String> {
    vec![
        "--quiet".into(),
        "--mlockall".into(),
        "--policy=fifo".into(),
        format!("--priority={}", l.priority),
        format!("--interval={}", l.interval_us),
        "--distance=0".into(),
        format!("--threads={}", cpus.len()),
        format!("--affinity={cpus}"),
        format!("--mainaffinity={main_cpus}"),
        format!("--duration={}s", duration.as_secs()),
        format!("--histogram={}", l.threshold_us),
    ]
}

/// One measuring thread's result.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ThreadLatency {
    /// cyclictest's thread number.
    pub thread: usize,
    /// `# Total:` as cyclictest prints it.
    pub samples: u64,
    /// Lowest latency.
    pub min_us: u64,
    /// Mean latency.
    pub avg_us: u64,
    /// Highest latency.
    pub max_us: u64,
    /// Samples at or over the threshold (the histogram's overflows).
    pub at_or_over_threshold: u64,
}

/// Reads the summary lines cyclictest prints after its histogram
/// (`# Total:`, `# Min Latencies:`, `# Avg Latencies:`, `# Max Latencies:`,
/// `# Histogram Overflows:`, one column per thread).
///
/// # Errors
/// When a line is missing, a value is not a number, or the lines disagree on the thread count.
pub fn parse_histogram(text: &str) -> Result<Vec<ThreadLatency>, String> {
    let row = |key: &str| -> Result<Vec<u64>, String> {
        let line = text
            .lines()
            .find_map(|l| l.strip_prefix(key))
            .ok_or_else(|| format!("cyclictest output: no {key:?} line"))?;
        line.split_whitespace().map(|v| v.parse().map_err(|e| format!("cyclictest output: {key} {v:?}: {e}"))).collect()
    };
    let [total, min, avg, max, over] =
        ["# Total:", "# Min Latencies:", "# Avg Latencies:", "# Max Latencies:", "# Histogram Overflows:"].map(row);
    let (total, min, avg, max, over) = (total?, min?, avg?, max?, over?);
    let n = total.len();
    if n == 0 || [&min, &avg, &max, &over].iter().any(|r| r.len() != n) {
        return Err("cyclictest output: the summary lines disagree on the thread count".into());
    }
    Ok((0..n)
        .map(|i| ThreadLatency {
            thread: i,
            samples: total[i],
            min_us: min[i],
            avg_us: avg[i],
            max_us: max[i],
            at_or_over_threshold: over[i],
        })
        .collect())
}

#[derive(Serialize)]
#[serde(tag = "type", rename = "jitter_plan")]
struct Plan<'a> {
    program: &'static str,
    args: &'a [String],
    cpus: &'a CpuSet,
    main_cpus: &'a CpuSet,
    priority: u8,
    interval_us: u32,
    threshold_us: u32,
    duration_s: u64,
}

/// Runs `probe jitter`: limits and guards first; refused unless every one
/// passes and `--arm` is given.
///
/// # Errors
/// When the configuration holds an invalid glob or regex.
pub fn run(env: &Env, args: &Args) -> Result<Report, Error> {
    let mut report = Report::new(env, "probe jitter", Cost::Heavy);
    report.mode = Mode::Probe;
    let cpus = observe::cpus(env, &mut report);
    let mut reasons = Vec::new();
    if cpus.isolated.is_empty() {
        reasons.push("no isolated CPU to measure on".into());
    }
    if cpus.housekeeping.is_empty() {
        reasons.push("no housekeeping CPU for cyclictest's main thread".into());
    }
    match limits(&env.config.probe.jitter, args.duration) {
        Ok(l) if reasons.is_empty() => {
            let argv = cyclictest_args(&l, &cpus.isolated, &cpus.housekeeping, args.duration);
            report.push(&Plan {
                program: PROGRAM,
                args: &argv,
                cpus: &cpus.isolated,
                main_cpus: &cpus.housekeeping,
                priority: l.priority,
                interval_us: l.interval_us,
                threshold_us: l.threshold_us,
                duration_s: args.duration.as_secs(),
            });
        }
        Ok(_) => {}
        Err(why) => reasons.extend(why),
    }
    let guards = super::guards(env, &cpus.isolated, &cpus.isolated)?;
    Ok(super::conclude(env, report, args.arm, reasons, &guards))
}
