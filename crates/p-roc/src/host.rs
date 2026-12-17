//! Host-wide counters: load average, CPU time per CPU, RT throttling.

use crate::error::Error;
use crate::root::{Root, read};

/// `/proc/loadavg`.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
pub struct LoadAvg {
    /// Load average over one minute.
    pub one: f64,
    /// Over five minutes.
    pub five: f64,
    /// Over fifteen minutes.
    pub fifteen: f64,
    /// Scheduling entities runnable now: the run queue.
    pub runnable: u64,
    /// Scheduling entities that exist.
    pub total: u64,
}

/// Parses `/proc/loadavg` (`0.42 0.30 0.25 2/1234 5678`).
///
/// # Errors
/// When a field is missing or not a number.
pub fn parse_loadavg(s: &str) -> Result<LoadAvg, Error> {
    let bad = || Error::parse("loadavg", "expected three averages and runnable/total");
    let mut f = s.split_whitespace();
    let mut avg = || f.next().and_then(|v| v.parse::<f64>().ok()).ok_or_else(bad);
    let (one, five, fifteen) = (avg()?, avg()?, avg()?);
    let (runnable, total) = f.next().and_then(|v| v.split_once('/')).ok_or_else(bad)?;
    Ok(LoadAvg {
        one,
        five,
        fifteen,
        runnable: runnable.parse().map_err(|_| bad())?,
        total: total.parse().map_err(|_| bad())?,
    })
}

/// Reads `/proc/loadavg`.
///
/// # Errors
/// When it cannot be read or parsed.
pub fn loadavg(root: &Root) -> Result<LoadAvg, Error> {
    parse_loadavg(&read(&root.proc.join("loadavg"))?)
}

/// One `cpu<n>` line of `/proc/stat`, in clock ticks since boot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CpuTimes {
    /// The CPU number.
    pub cpu: u32,
    /// Ticks not idle: user, nice, system, irq, softirq, steal.
    pub busy: u64,
    /// Ticks idle or waiting for I/O.
    pub idle: u64,
}

/// Parses the per-CPU lines of `/proc/stat`; the summary line `cpu` is skipped.
///
/// # Errors
/// When a `cpu<n>` line has fewer than four counters or one is not a number.
pub fn parse_cpu_times(s: &str) -> Result<Vec<CpuTimes>, Error> {
    let mut out = Vec::new();
    for line in s.lines() {
        let mut f = line.split_whitespace();
        let Some(cpu) = f.next().and_then(|t| t.strip_prefix("cpu")).and_then(|n| n.parse().ok()) else { continue };
        let v: Vec<u64> = f.map(str::parse).collect::<Result<_, _>>().map_err(|e| Error::parse("stat: cpu", e))?;
        if v.len() < 4 {
            return Err(Error::parse("stat: cpu", "fewer than four counters"));
        }
        // user nice system idle iowait irq softirq steal; guest time is already inside user.
        let at = |i: usize| v.get(i).copied().unwrap_or(0);
        out.push(CpuTimes { cpu, busy: at(0) + at(1) + at(2) + at(5) + at(6) + at(7), idle: at(3) + at(4) });
    }
    Ok(out)
}

/// Reads the per-CPU lines of `/proc/stat`.
///
/// # Errors
/// When it cannot be read or parsed.
pub fn cpu_times(root: &Root) -> Result<Vec<CpuTimes>, Error> {
    parse_cpu_times(&read(&root.proc.join("stat"))?)
}

/// The share of time, in percent, a CPU was not idle between two readings. `None` when no time
/// passed or a counter went backwards.
#[must_use]
pub fn busy_percent(before: &CpuTimes, after: &CpuTimes) -> Option<f64> {
    let busy = after.busy.checked_sub(before.busy)?;
    let all = busy + after.idle.checked_sub(before.idle)?;
    (all > 0).then(|| busy as f64 * 100.0 / all as f64)
}

/// Parses the `btime` line of `/proc/stat`: the boot, in seconds since the epoch.
///
/// # Errors
/// When there is no `btime` line or it is not a number.
pub fn parse_boot_time(s: &str) -> Result<u64, Error> {
    let value =
        s.lines().find_map(|l| l.strip_prefix("btime ")).ok_or_else(|| Error::parse("stat: btime", "no btime line"))?;
    value.trim().parse().map_err(|e| Error::parse("stat: btime", e))
}

/// Reads when the host booted, in seconds since the epoch.
///
/// # Errors
/// When `/proc/stat` cannot be read or has no `btime`.
pub fn boot_time(root: &Root) -> Result<u64, Error> {
    parse_boot_time(&read(&root.proc.join("stat"))?)
}

/// RT throttling: `kernel.sched_rt_runtime_us` out of `kernel.sched_rt_period_us`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct RtThrottle {
    /// Microseconds per period RT tasks may run; -1 means no limit.
    pub runtime_us: i64,
    /// The period in microseconds.
    pub period_us: u64,
}

/// Reads `/proc/sys/kernel/sched_rt_{runtime,period}_us`.
///
/// # Errors
/// When either cannot be read or is not a number.
pub fn rt_throttle(root: &Root) -> Result<RtThrottle, Error> {
    let dir = root.proc.join("sys/kernel");
    let (runtime, period) = (dir.join("sched_rt_runtime_us"), dir.join("sched_rt_period_us"));
    Ok(RtThrottle {
        runtime_us: read(&runtime)?.trim().parse().map_err(|e| Error::parse("sched_rt_runtime_us", e))?,
        period_us: read(&period)?.trim().parse().map_err(|e| Error::parse("sched_rt_period_us", e))?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loadavg_and_cpu_times() {
        let l = parse_loadavg("0.42 0.30 0.25 2/1234 5678\n").unwrap();
        assert_eq!((l.one, l.fifteen, l.runnable, l.total), (0.42, 0.25, 2, 1234));
        assert!(parse_loadavg("0.42 0.30").is_err());
        let t =
            parse_cpu_times("cpu  9 9 9 9 9 9 9 9 9 9\ncpu0 10 1 5 80 4 0 0 0 3 0\ncpu1 1 0 0 9\nintr 5\n").unwrap();
        assert_eq!(t, [CpuTimes { cpu: 0, busy: 16, idle: 84 }, CpuTimes { cpu: 1, busy: 1, idle: 9 }]);
        let later = CpuTimes { cpu: 0, busy: 41, idle: 159 };
        assert_eq!(busy_percent(&t[0], &later), Some(25.0));
        assert_eq!(busy_percent(&later, &t[0]), None);
        assert_eq!(busy_percent(&later, &later), None);
    }
}
