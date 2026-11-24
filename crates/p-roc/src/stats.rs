//! Percentiles and log2 histograms over integer samples (nanoseconds, bytes, counts).

use serde::Serialize;

/// The value at fraction `p` (0.0 to 1.0) of `sorted`, which must be sorted ascending: the element at index
/// `round((n - 1) * p)`. `None` for an empty slice.
#[must_use]
pub fn percentile(sorted: &[u64], p: f64) -> Option<u64> {
    let last = sorted.len().checked_sub(1)?;
    let idx = ((last as f64) * p.clamp(0.0, 1.0)).round() as usize;
    sorted.get(idx.min(last)).copied()
}

/// One bucket of a [`Log2Histogram`]: the values `lo..=hi` and how many fell there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Bucket {
    /// Smallest value of the bucket.
    pub lo: u64,
    /// Largest value of the bucket.
    pub hi: u64,
    /// Samples in the bucket.
    pub count: u64,
}

/// Counts per power of two: bucket 0 holds 0, bucket `k` holds `2^(k-1)..=2^k - 1`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Log2Histogram {
    counts: Vec<u64>,
}

impl Log2Histogram {
    /// An empty histogram.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Counts `v`.
    pub fn add(&mut self, v: u64) {
        let k = (u64::BITS - v.leading_zeros()) as usize;
        if self.counts.len() <= k {
            self.counts.resize(k + 1, 0);
        }
        self.counts[k] += 1;
    }

    /// Samples counted.
    #[must_use]
    pub fn total(&self) -> u64 {
        self.counts.iter().sum()
    }

    /// The buckets from 0 up to the highest one that holds a sample, empty ones included.
    #[must_use]
    pub fn buckets(&self) -> Vec<Bucket> {
        self.counts
            .iter()
            .enumerate()
            .map(|(k, &count)| {
                let (lo, hi) = if k == 0 { (0, 0) } else { (1u64 << (k - 1), u64::MAX >> (64 - k)) };
                Bucket { lo, hi, count }
            })
            .collect()
    }
}

impl FromIterator<u64> for Log2Histogram {
    fn from_iter<I: IntoIterator<Item = u64>>(iter: I) -> Self {
        let mut h = Self::new();
        for v in iter {
            h.add(v);
        }
        h
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentile_is_round_of_n_minus_one_times_p() {
        let v: Vec<u64> = (1..=100).collect();
        assert_eq!(percentile(&v, 0.5), Some(51));
        assert_eq!(percentile(&v, 0.9), Some(90));
        assert_eq!(percentile(&v, 0.99), Some(99));
        assert_eq!(percentile(&v, 1.0), Some(100));
        assert_eq!(percentile(&[], 0.5), None);
    }

    #[test]
    fn log2_buckets_cover_zero_powers_and_u64_max() {
        let h: Log2Histogram = [0, 1, 2, 3, 4, 7, 8, u64::MAX].into_iter().collect();
        let b = h.buckets();
        assert_eq!(b[0], Bucket { lo: 0, hi: 0, count: 1 });
        assert_eq!(b[1], Bucket { lo: 1, hi: 1, count: 1 });
        assert_eq!(b[2], Bucket { lo: 2, hi: 3, count: 2 });
        assert_eq!(b[3], Bucket { lo: 4, hi: 7, count: 2 });
        assert_eq!(b[4], Bucket { lo: 8, hi: 15, count: 1 });
        assert_eq!(b[64], Bucket { lo: 1 << 63, hi: u64::MAX, count: 1 });
        assert_eq!(h.total(), 8);
    }
}
