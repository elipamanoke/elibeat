//! Mapping between input sample positions and monotonic time.
//!
//! Callback timestamps are noisy: the OS schedules the callback late by a
//! variable amount, but (almost) never early. The best estimate of the true
//! sample timeline is therefore the **lower envelope** of the timestamps.
//! In addition, the audio interface's sample clock drifts against the system
//! clock (typically 10–100 ppm), so the samples-per-second rate is estimated
//! too.
//!
//! Algorithm: predict the stamp from the current model; negative errors
//! (stamp earlier than the model) pull the model down immediately, positive
//! errors only creep it up slowly; a slow integrator estimates the rate.

use sc_types::MonoNs;

const MAX_POINTS: usize = 32;

/// Robust sample-position → monotonic-time mapping.
///
/// Every stamp is reduced to a residual `r = t − s·T₀` (T₀ = nominal ns per
/// sample). Per window (≈ 1 s) only the **minimum** residual is kept – the
/// stamp with the least scheduling delay. A least-squares line through the
/// last 32 window minima yields offset *and* drift. Until two windows exist
/// the running minimum is used.
#[derive(Debug, Clone)]
pub struct SampleClock {
    nominal: f64,
    window: u64,
    origin_ns: f64,
    initialised: bool,
    win_start: u64,
    win_min: Option<(f64, f64)>,
    points: [(f64, f64); MAX_POINTS],
    n_points: usize,
    head: usize,
    running_min: f64,
    /// Fitted model r(s) = a + b·s.
    a: f64,
    b: f64,
    fitted: bool,
    /// Smoothed jitter (stamp delay above the envelope) in ns, for diagnostics.
    pub jitter_ns: f64,
}

impl SampleClock {
    pub fn new(sample_rate: f64) -> Self {
        Self {
            nominal: 1e9 / sample_rate,
            window: sample_rate as u64,
            origin_ns: 0.0,
            initialised: false,
            win_start: 0,
            win_min: None,
            points: [(0.0, 0.0); MAX_POINTS],
            n_points: 0,
            head: 0,
            running_min: f64::MAX,
            a: 0.0,
            b: 0.0,
            fitted: false,
            jitter_ns: 0.0,
        }
    }

    /// Estimated sample rate of the device relative to the system clock.
    pub fn effective_rate(&self) -> f64 {
        1e9 / (self.nominal + self.b)
    }

    /// Device clock drift against the system clock, ppm (positive = device fast).
    pub fn drift_ppm(&self) -> f64 {
        (self.nominal / (self.nominal + self.b) - 1.0) * 1e6
    }

    fn model_r(&self, s: f64) -> f64 {
        if self.fitted {
            self.a + self.b * s
        } else {
            self.running_min
        }
    }

    pub fn observe(&mut self, sample: u64, at_ns: MonoNs) {
        if !self.initialised {
            self.origin_ns = at_ns as f64;
            self.initialised = true;
            self.win_start = sample;
        }
        let s = sample as f64;
        let r = at_ns as f64 - self.origin_ns - s * self.nominal;
        // Discontinuity (device restarted, clock jump): start over.
        if self.running_min != f64::MAX && (r - self.model_r(s)).abs() > 100e6 {
            *self = Self::new(1e9 / self.nominal);
            self.observe(sample, at_ns);
            return;
        }
        self.running_min = self.running_min.min(r);
        self.jitter_ns += 0.01 * ((r - self.model_r(s)).max(0.0) - self.jitter_ns);
        if self.win_min.is_none_or(|(_, m)| r < m) {
            self.win_min = Some((s, r));
        }
        if sample - self.win_start >= self.window {
            if let Some(p) = self.win_min.take() {
                self.points[self.head] = p;
                self.head = (self.head + 1) % MAX_POINTS;
                self.n_points = (self.n_points + 1).min(MAX_POINTS);
                self.fit();
            }
            self.win_start = sample;
        }
    }

    fn fit(&mut self) {
        let n = self.n_points;
        if n < 2 {
            return;
        }
        let pts = &self.points[..n];
        let mx = pts.iter().map(|p| p.0).sum::<f64>() / n as f64;
        let my = pts.iter().map(|p| p.1).sum::<f64>() / n as f64;
        let (mut sxx, mut sxy) = (0.0, 0.0);
        for &(x, y) in pts {
            sxx += (x - mx) * (x - mx);
            sxy += (x - mx) * (y - my);
        }
        if sxx <= 0.0 {
            return;
        }
        // Clamp drift to ±500 ppm (anything larger is a broken clock).
        let lim = self.nominal * 5e-4;
        self.b = (sxy / sxx).clamp(-lim, lim);
        self.a = my - self.b * mx;
        self.fitted = true;
    }

    /// Monotonic time of fractional sample position `pos`.
    pub fn to_ns(&self, pos: f64) -> MonoNs {
        if !self.initialised {
            return 0;
        }
        (self.origin_ns + pos * self.nominal + self.model_r(pos)).round() as MonoNs
    }

    pub fn is_initialised(&self) -> bool {
        self.initialised
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sc_testgen::Rng;

    #[test]
    fn follows_lower_envelope_with_drift_and_jitter() {
        let sr = 48_000.0;
        let drift = 80e-6; // device runs 80 ppm fast
        let mut c = SampleClock::new(sr);
        let mut rng = Rng::new(3);
        let block = 256u64;
        let mut worst = 0.0f64;
        for i in 0..40_000u64 {
            // ≈ 213 s of audio
            let s = i * block;
            let true_t = s as f64 / (sr * (1.0 + drift)) * 1e9 + 5e9;
            // scheduling delay: mostly 0.1–1 ms, sometimes 4 ms
            let mut delay = 100_000.0 + rng.unit() as f64 * 900_000.0;
            if rng.unit() < 0.02 {
                delay += 4_000_000.0;
            }
            c.observe(s, (true_t + delay) as i64);
            if i > 2_000 {
                let est = c.to_ns(s as f64 + 100.0) as f64;
                let truth = (s as f64 + 100.0) / (sr * (1.0 + drift)) * 1e9 + 5e9;
                worst = worst.max((est - truth).abs());
            }
        }
        // Bias ≤ min scheduling delay + estimation noise.
        assert!(worst < 200_000.0, "worst error {:.0} µs", worst / 1000.0);
        assert!(
            (c.drift_ppm() - 80.0).abs() < 2.0,
            "drift estimate {:.1} ppm",
            c.drift_ppm()
        );
        println!(
            "worst mapping error {:.0} µs, drift {:.2} ppm",
            worst / 1000.0,
            c.drift_ppm()
        );
    }
}
