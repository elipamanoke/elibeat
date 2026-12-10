//! Scheduling-accuracy statistics (actual send time − due time).

use serde::Serialize;

const BUCKETS_US: [i64; 10] = [
    50,
    100,
    250,
    500,
    1_000,
    2_000,
    5_000,
    10_000,
    50_000,
    i64::MAX,
];

#[derive(Debug, Clone, Default, Serialize)]
pub struct LatencyStats {
    pub count: u64,
    pub sum_us: i64,
    pub max_us: i64,
    pub min_us: i64,
    /// Histogram of |error| in µs with upper bounds [`BUCKETS_US`].
    pub hist: [u64; 10],
}

impl LatencyStats {
    pub fn record(&mut self, err_ns: i64) {
        let us = err_ns / 1000;
        if self.count == 0 {
            self.min_us = us;
            self.max_us = us;
        }
        self.count += 1;
        self.sum_us += us;
        self.max_us = self.max_us.max(us);
        self.min_us = self.min_us.min(us);
        let a = us.abs();
        let i = BUCKETS_US.iter().position(|&b| a <= b).unwrap_or(9);
        self.hist[i] += 1;
    }
    pub fn mean_us(&self) -> f64 {
        if self.count == 0 {
            0.0
        } else {
            self.sum_us as f64 / self.count as f64
        }
    }
    /// Upper bound (µs) below which `q` of the samples fall.
    pub fn quantile_bound_us(&self, q: f64) -> i64 {
        let target = (self.count as f64 * q).ceil() as u64;
        let mut acc = 0;
        for (i, &h) in self.hist.iter().enumerate() {
            acc += h;
            if acc >= target {
                return BUCKETS_US[i];
            }
        }
        i64::MAX
    }
}
