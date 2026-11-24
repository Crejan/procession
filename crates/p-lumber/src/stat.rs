//! Arrival statistics of one subscription: rate, intervals, jitter against the nominal period, payload sizes, loss
//! from a sequence field and publisher-side latency from a `ts_ns` field.
//!
//! Times are when plumber received a sample (`CLOCK_MONOTONIC` nanoseconds), not when it was published. Jitter is
//! the absolute deviation of each interval from the nominal period: the one given, else the median interval.

use p_roc::stats::{Bucket, Log2Histogram, percentile};
use serde::Serialize;

/// One received sample as the statistics see it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Arrival {
    /// Receive time, `CLOCK_MONOTONIC` nanoseconds.
    pub t_ns: u64,
    /// Payload size in bytes.
    pub size: usize,
    /// The `seq` field, unsigned in its width.
    pub seq: Option<u64>,
    /// The `ts_ns` field.
    pub ts_ns: Option<u64>,
}

/// Where the nominal period came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PeriodSource {
    /// `--period`.
    Given,
    /// The median interval.
    Median,
}

/// Interval spread.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Intervals {
    /// Shortest interval.
    pub min_ns: u64,
    /// Mean interval.
    pub avg_ns: f64,
    /// Longest interval.
    pub max_ns: u64,
    /// Sample standard deviation (n - 1); 0 for a single interval.
    pub stddev_ns: f64,
}

/// Deviation of the intervals from the nominal period.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Jitter {
    /// The nominal period.
    pub period_ns: u64,
    /// Where it came from.
    pub period_source: PeriodSource,
    /// Median deviation.
    pub p50_ns: u64,
    /// 90th percentile.
    pub p90_ns: u64,
    /// 99th percentile.
    pub p99_ns: u64,
    /// Largest deviation.
    pub max_ns: u64,
    /// Deviations per power of two.
    pub histogram: Vec<Bucket>,
}

/// Payload sizes.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Sizes {
    /// Smallest.
    pub min: usize,
    /// Mean.
    pub avg: f64,
    /// Largest.
    pub max: usize,
}

/// Loss from the sequence field.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Loss {
    /// Sequence numbers skipped.
    pub lost: u64,
    /// Most sequence numbers skipped in one step.
    pub longest_gap: u64,
    /// Steps back or repeats; the count restarts from the number received.
    pub out_of_order: u64,
}

/// Receive time minus `ts_ns`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Latency {
    /// Shortest.
    pub min_ns: u64,
    /// Median.
    pub p50_ns: u64,
    /// 90th percentile.
    pub p90_ns: u64,
    /// 99th percentile.
    pub p99_ns: u64,
    /// Longest.
    pub max_ns: u64,
    /// Samples whose `ts_ns` lies after their receive time: the clocks are not shared.
    pub negative: u64,
}

/// The result.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ArrivalStats {
    /// Samples received.
    pub samples: u64,
    /// First to last receive time.
    pub span_ns: u64,
    /// Intervals per second over the span; `None` below two samples or for a zero span.
    pub rate_hz: Option<f64>,
    /// `None` below two samples.
    pub intervals: Option<Intervals>,
    /// `None` below two samples.
    pub jitter: Option<Jitter>,
    /// `None` without samples.
    pub sizes: Option<Sizes>,
    /// `None` without a sequence field.
    pub loss: Option<Loss>,
    /// `None` without a `ts_ns` field.
    pub latency: Option<Latency>,
}

/// Collects arrivals; the work per arrival is constant apart from pushing to vectors the caller can reserve.
#[derive(Clone, Debug)]
pub struct Accumulator {
    period_ns: Option<u64>,
    seq_mask: u64,
    first: Option<u64>,
    last: u64,
    samples: u64,
    intervals: Vec<u64>,
    size_min: usize,
    size_max: usize,
    size_sum: u128,
    prev_seq: Option<u64>,
    loss: Option<Loss>,
    latencies: Vec<u64>,
    negative: u64,
    seen_ts: bool,
}

impl Accumulator {
    /// `period_ns`: the nominal period, else the median interval is used. `seq_bits`: the width of the sequence
    /// field, where its numbers wrap. `capacity`: arrivals to reserve room for.
    #[must_use]
    pub fn new(period_ns: Option<u64>, seq_bits: u32, capacity: usize) -> Self {
        Self {
            period_ns,
            seq_mask: if seq_bits >= 64 { u64::MAX } else { (1u64 << seq_bits.max(1)) - 1 },
            first: None,
            last: 0,
            samples: 0,
            intervals: Vec::with_capacity(capacity),
            size_min: usize::MAX,
            size_max: 0,
            size_sum: 0,
            prev_seq: None,
            loss: None,
            latencies: Vec::new(),
            negative: 0,
            seen_ts: false,
        }
    }

    /// Adds one arrival. Receive times must not go backwards.
    pub fn push(&mut self, a: Arrival) {
        if self.first.is_none() {
            self.first = Some(a.t_ns);
        } else {
            self.intervals.push(a.t_ns.saturating_sub(self.last));
        }
        self.last = a.t_ns;
        self.samples += 1;
        self.size_min = self.size_min.min(a.size);
        self.size_max = self.size_max.max(a.size);
        self.size_sum += a.size as u128;
        if let Some(seq) = a.seq {
            let loss = self.loss.get_or_insert(Loss { lost: 0, longest_gap: 0, out_of_order: 0 });
            if let Some(prev) = self.prev_seq {
                let step = seq.wrapping_sub(prev) & self.seq_mask;
                if step == 0 || step > self.seq_mask >> 1 {
                    loss.out_of_order += 1;
                } else {
                    loss.lost += step - 1;
                    loss.longest_gap = loss.longest_gap.max(step - 1);
                }
            }
            self.prev_seq = Some(seq);
        }
        if let Some(ts) = a.ts_ns {
            self.seen_ts = true;
            match a.t_ns.checked_sub(ts) {
                Some(l) => self.latencies.push(l),
                None => self.negative += 1,
            }
        }
    }

    /// The statistics.
    #[must_use]
    pub fn finish(mut self) -> ArrivalStats {
        let span_ns = self.first.map_or(0, |f| self.last - f);
        #[allow(clippy::cast_precision_loss)]
        let rate_hz =
            (!self.intervals.is_empty() && span_ns > 0).then(|| self.intervals.len() as f64 * 1e9 / span_ns as f64);
        let intervals = intervals(&self.intervals);
        self.intervals.sort_unstable();
        let jitter = self.jitter();
        #[allow(clippy::cast_precision_loss)]
        let sizes = (self.samples > 0).then(|| Sizes {
            min: self.size_min,
            avg: self.size_sum as f64 / self.samples as f64,
            max: self.size_max,
        });
        self.latencies.sort_unstable();
        let l = &self.latencies;
        let latency = self.seen_ts.then(|| Latency {
            min_ns: l.first().copied().unwrap_or(0),
            p50_ns: percentile(l, 0.5).unwrap_or(0),
            p90_ns: percentile(l, 0.9).unwrap_or(0),
            p99_ns: percentile(l, 0.99).unwrap_or(0),
            max_ns: l.last().copied().unwrap_or(0),
            negative: self.negative,
        });
        ArrivalStats { samples: self.samples, span_ns, rate_hz, intervals, jitter, sizes, loss: self.loss, latency }
    }

    /// Needs the intervals sorted.
    fn jitter(&self) -> Option<Jitter> {
        let (period_ns, period_source) = match self.period_ns {
            Some(p) => (p, PeriodSource::Given),
            None => (percentile(&self.intervals, 0.5)?, PeriodSource::Median),
        };
        if self.intervals.is_empty() {
            return None;
        }
        let mut dev: Vec<u64> = self.intervals.iter().map(|i| i.abs_diff(period_ns)).collect();
        dev.sort_unstable();
        Some(Jitter {
            period_ns,
            period_source,
            p50_ns: percentile(&dev, 0.5)?,
            p90_ns: percentile(&dev, 0.9)?,
            p99_ns: percentile(&dev, 0.99)?,
            max_ns: *dev.last()?,
            histogram: dev.iter().copied().collect::<Log2Histogram>().buckets(),
        })
    }
}

#[allow(clippy::cast_precision_loss)]
fn intervals(v: &[u64]) -> Option<Intervals> {
    let (&first, rest) = v.split_first()?;
    let (mut min, mut max, mut mean, mut m2) = (first, first, first as f64, 0.0f64);
    for (k, &x) in rest.iter().enumerate() {
        min = min.min(x);
        max = max.max(x);
        let n = (k + 2) as f64;
        let d = x as f64 - mean;
        mean += d / n;
        m2 += d * (x as f64 - mean);
    }
    let stddev_ns = if v.len() > 1 { (m2 / (v.len() - 1) as f64).sqrt() } else { 0.0 };
    Some(Intervals { min_ns: min, avg_ns: mean, max_ns: max, stddev_ns })
}

/// Statistics of a finished stream.
#[must_use]
pub fn compute(arrivals: &[Arrival], period_ns: Option<u64>, seq_bits: u32) -> ArrivalStats {
    let mut acc = Accumulator::new(period_ns, seq_bits, arrivals.len());
    for a in arrivals {
        acc.push(*a);
    }
    acc.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    fn stream(times: impl IntoIterator<Item = u64>) -> Vec<Arrival> {
        times.into_iter().map(|t| Arrival { t_ns: t, size: 64, seq: None, ts_ns: None }).collect()
    }

    #[test]
    fn regular_stream_has_its_rate_and_no_jitter() {
        let s = compute(&stream((0..1001).map(|k| 1_000 * MS + k * MS)), None, 64);
        assert_eq!(s.samples, 1001);
        assert_eq!(s.span_ns, 1000 * MS);
        assert!((s.rate_hz.unwrap() - 1000.0).abs() < 1e-9);
        let i = s.intervals.unwrap();
        assert_eq!((i.min_ns, i.max_ns), (MS, MS));
        assert!(i.stddev_ns.abs() < 1e-9);
        let j = s.jitter.unwrap();
        assert_eq!((j.period_ns, j.period_source), (MS, PeriodSource::Median));
        assert_eq!((j.p50_ns, j.p99_ns, j.max_ns), (0, 0, 0));
        assert_eq!(j.histogram, vec![Bucket { lo: 0, hi: 0, count: 1000 }]);
        assert_eq!(s.sizes.unwrap(), Sizes { min: 64, avg: 64.0, max: 64 });
        assert!(s.loss.is_none() && s.latency.is_none());
    }

    #[test]
    fn jittery_stream_measures_deviation_from_the_given_period() {
        // Intervals alternate 0.9 ms and 1.1 ms around a 1 ms period; one late sample at 1.5 ms.
        let mut t = 0;
        let mut times = vec![0];
        for k in 0..199 {
            t += if k == 100 {
                1_500_000
            } else if k % 2 == 0 {
                900_000
            } else {
                1_100_000
            };
            times.push(t);
        }
        let s = compute(&stream(times), Some(MS), 64);
        let j = s.jitter.unwrap();
        assert_eq!((j.period_ns, j.period_source), (MS, PeriodSource::Given));
        assert_eq!((j.p50_ns, j.p90_ns, j.p99_ns, j.max_ns), (100_000, 100_000, 100_000, 500_000));
        let in_bucket = |v: u64| j.histogram.iter().find(|b| b.lo <= v && v <= b.hi).unwrap().count;
        assert_eq!(in_bucket(100_000), 198);
        assert_eq!(in_bucket(500_000), 1);
        let i = s.intervals.unwrap();
        assert_eq!((i.min_ns, i.max_ns), (900_000, 1_500_000));
        assert!(i.stddev_ns > 100_000.0 && i.stddev_ns < 110_000.0, "{}", i.stddev_ns);
    }

    #[test]
    fn bursty_stream_takes_the_median_as_period_and_shows_the_bursts_as_jitter() {
        // Bursts of 5 samples 10 us apart every 10 ms: the median interval is the in-burst one.
        let times: Vec<u64> = (0..100).flat_map(|b| (0..5).map(move |k| b * 10 * MS + k * 10_000)).collect();
        let s = compute(&stream(times), None, 64);
        let j = s.jitter.unwrap();
        assert_eq!(j.period_ns, 10_000);
        assert_eq!(j.p50_ns, 0);
        assert_eq!(j.max_ns, 10 * MS - 40_000 - 10_000);
        let i = s.intervals.unwrap();
        assert_eq!((i.min_ns, i.max_ns), (10_000, 10 * MS - 40_000));
        // 499 intervals over 990.04 ms.
        assert!((s.rate_hz.unwrap() - 499.0 / 0.990_04).abs() < 1e-6);
    }

    #[test]
    fn sequence_gaps_count_loss_and_the_longest_gap() {
        let seqs = [0u64, 1, 2, 5, 6, 7, 17, 18, 18, 3, 4];
        let a: Vec<Arrival> = seqs
            .iter()
            .enumerate()
            .map(|(k, &s)| Arrival { t_ns: k as u64 * MS, size: 16, seq: Some(s), ts_ns: None })
            .collect();
        let l = compute(&a, None, 64).loss.unwrap();
        // 3, 4 skipped; 8..=16 skipped; a repeat of 18; a step back to 3 restarts the count.
        assert_eq!(l, Loss { lost: 2 + 9, longest_gap: 9, out_of_order: 2 });
    }

    #[test]
    fn sequence_wrap_in_the_field_width_is_not_loss() {
        let a: Vec<Arrival> = [65_534u64, 65_535, 0, 1, 3]
            .iter()
            .enumerate()
            .map(|(k, &s)| Arrival { t_ns: k as u64 * MS, size: 16, seq: Some(s), ts_ns: None })
            .collect();
        assert_eq!(compute(&a, None, 16).loss.unwrap(), Loss { lost: 1, longest_gap: 1, out_of_order: 0 });
    }

    #[test]
    fn latency_from_ts_ns_counts_timestamps_from_the_future_apart() {
        let a = [
            Arrival { t_ns: 10_000, size: 8, seq: None, ts_ns: Some(9_000) },
            Arrival { t_ns: 20_000, size: 8, seq: None, ts_ns: Some(17_000) },
            Arrival { t_ns: 30_000, size: 8, seq: None, ts_ns: Some(31_000) },
        ];
        let l = compute(&a, None, 64).latency.unwrap();
        assert_eq!((l.min_ns, l.max_ns, l.negative), (1_000, 3_000, 1));
    }
}
