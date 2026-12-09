//! Tempo estimation from the onset detection function (ODF).
//!
//! 1. Take the last `tempo_window_s` seconds of the combined ODF, remove the
//!    mean, and compute the unbiased autocorrelation (ACF).
//! 2. For every candidate tempo on a 0.05 BPM grid inside the configured
//!    octave, sum the ACF at 1, 2, 3, 4 beat lags and at 2 and 4 bars-ish
//!    multiples (comb filter / "tempogram" summary). Summing harmonics makes
//!    the score robust to syncopation: a broken beat still repeats every bar.
//! 3. Apply a weak log-normal prior around `bpm_prior_center`.
//! 4. Refine the best candidate with parabolic interpolation.
//!
//! Because the search range is exactly one octave, half/double-tempo
//! ambiguity is resolved by construction: the metrical level inside the range
//! is the one reported (e.g. DnB at 174, not 87).
//!
//! The raw estimate is then passed through [`TempoSmoother`], which provides
//! hysteresis: small deviations are smoothed, large ones must persist for
//! `tempo_switch_hold` consecutive estimates before being accepted, which
//! prevents BPM jumps on fills, breaks and transitions.

use crate::config::AnalyzerConfig;
use crate::ring::FrameRing;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TempoEstimate {
    pub bpm: f64,
    pub confidence: f32,
}

pub struct TempoEstimator {
    fr: f64,
    len: usize,
    buf: Vec<f32>,
    acf: Vec<f32>,
    cand_bpm: Vec<f64>,
    score: Vec<f32>,
    prior: Vec<f32>,
    max_lag: usize,
}

/// (lag multiple of the beat period, weight). Lags of 4 and 8 beats (one and
/// two 4/4 bars) carry the most weight: every dance-music pattern repeats per
/// bar, while syncopated kick spacings (e.g. DnB's 1.5-beat gap) do not.
const HARMONICS: [(f64, f32); 6] = [
    (1.0, 1.0),
    (2.0, 0.8),
    (4.0, 1.2),
    (8.0, 0.8),
    (3.0, 0.3),
    (0.5, 0.3),
];

impl TempoEstimator {
    pub fn new(cfg: &AnalyzerConfig, frames_per_sec: f64) -> Self {
        let len = (cfg.tempo_window_s * frames_per_sec).round() as usize;
        let max_period = 60.0 * frames_per_sec / cfg.bpm_min;
        let max_lag = ((max_period * 8.0).ceil() as usize + 2).min(len - 1);
        let mut cand_bpm = Vec::new();
        let mut b = cfg.bpm_min;
        while b <= cfg.bpm_max + 1e-9 {
            cand_bpm.push(b);
            b += 0.05;
        }
        let prior = cand_bpm
            .iter()
            .map(|&b| {
                let x = (b / cfg.bpm_prior_center).log2();
                (-0.5 * (x / 0.6).powi(2)).exp() as f32
            })
            .collect();
        Self {
            fr: frames_per_sec,
            len,
            buf: vec![0.0; len],
            acf: vec![0.0; max_lag + 1],
            score: vec![0.0; cand_bpm.len()],
            cand_bpm,
            prior,
            max_lag,
        }
    }

    pub fn history_frames(&self) -> usize {
        self.len
    }

    /// Estimate tempo from the ODF history. Returns `None` until enough history
    /// exists or when the signal has no rhythmic activity.
    pub fn estimate(&mut self, odf: &FrameRing) -> Option<TempoEstimate> {
        let last = odf.last_index();
        // Start estimating once 4 s of history exist (fast first lock); the
        // window then grows to `tempo_window_s`.
        let n = ((last + 1).max(0) as usize).min(self.len);
        if (n as f64) < 4.0 * self.fr {
            return None;
        }
        odf.copy_range(last - n as i64 + 1, &mut self.buf[..n]);
        let mean = self.buf[..n].iter().sum::<f32>() / n as f32;
        let mut var = 0.0;
        for v in self.buf[..n].iter_mut() {
            *v -= mean;
            var += *v * *v;
        }
        if var / (n as f32) < 1e-4 || mean < 0.05 {
            return None; // silence or no rhythmic activity
        }
        // Unbiased autocorrelation, normalised by lag-0.
        let max_lag = self.max_lag.min(n * 2 / 3);
        self.acf.iter_mut().for_each(|v| *v = 0.0);
        for lag in 0..=max_lag {
            let mut s = 0.0f32;
            let m = n - lag;
            let (a, b) = (&self.buf[..m], &self.buf[lag..n]);
            for i in 0..m {
                s += a[i] * b[i];
            }
            self.acf[lag] = s / m as f32;
        }
        let r0 = self.acf[0].max(1e-12);
        for v in self.acf.iter_mut() {
            *v /= r0;
        }
        let acf_at = |acf: &[f32], lag: f64| -> f32 {
            let i = lag.floor() as usize;
            if i + 1 >= acf.len() {
                return 0.0;
            }
            let f = (lag - i as f64) as f32;
            acf[i] * (1.0 - f) + acf[i + 1] * f
        };
        let mut best = 0usize;
        let mut sum = 0.0f32;
        for (ci, &bpm) in self.cand_bpm.iter().enumerate() {
            let period = 60.0 * self.fr / bpm;
            let mut s = 0.0;
            let mut wsum = 0.0;
            for &(h, w) in &HARMONICS {
                let lag = period * h;
                if lag + 1.0 < max_lag as f64 {
                    s += w * acf_at(&self.acf, lag);
                    wsum += w;
                }
            }
            let s = (s / wsum.max(1e-6)) * (0.92 + 0.08 * self.prior[ci]);
            self.score[ci] = s;
            sum += s;
            if s > self.score[best] {
                best = ci;
            }
        }
        let mean_score = sum / self.score.len() as f32;
        let peak = self.score[best];
        if peak <= 0.0 {
            return None;
        }
        // Parabolic refinement on the 0.05 BPM grid.
        let mut bpm = self.cand_bpm[best];
        if best > 0 && best + 1 < self.score.len() {
            let (y0, y1, y2) = (self.score[best - 1], peak, self.score[best + 1]);
            let den = y0 - 2.0 * y1 + y2;
            if den.abs() > 1e-9 {
                bpm += 0.05 * (0.5 * (y0 - y2) / den).clamp(-0.5, 0.5) as f64;
            }
        }
        // Confidence: peak salience over the mean score, mapped to 0..1.
        let salience = ((peak - mean_score) / (peak.abs() + 1e-6)).clamp(0.0, 1.0);
        let confidence = (salience * (peak * 2.5).min(1.0)).clamp(0.0, 1.0);
        Some(TempoEstimate { bpm, confidence })
    }
}

/// Outcome of feeding a raw estimate into the smoother.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TempoUpdate {
    /// No tempo yet.
    None,
    /// First lock or hard tempo change (old, new).
    Switched { from: Option<f64>, to: f64 },
    /// Small, smoothed adjustment.
    Adjusted(f64),
    /// Estimate rejected (outlier, waiting for persistence).
    Held(f64),
}

pub struct TempoSmoother {
    pub bpm: Option<f64>,
    pub confidence: f32,
    candidate: Option<f64>,
    candidate_count: u32,
    switch_ratio: f64,
    hold: u32,
    /// Manual override (user set BPM) – estimates are ignored while active.
    pub manual: bool,
}

impl TempoSmoother {
    pub fn new(cfg: &AnalyzerConfig) -> Self {
        Self {
            bpm: None,
            confidence: 0.0,
            candidate: None,
            candidate_count: 0,
            switch_ratio: cfg.tempo_switch_ratio,
            hold: cfg.tempo_switch_hold,
            manual: false,
        }
    }

    pub fn reset(&mut self) {
        self.bpm = None;
        self.confidence = 0.0;
        self.candidate = None;
        self.candidate_count = 0;
    }

    pub fn update(&mut self, est: TempoEstimate) -> TempoUpdate {
        if self.manual {
            return self.bpm.map(TempoUpdate::Held).unwrap_or(TempoUpdate::None);
        }
        self.confidence += 0.3 * (est.confidence - self.confidence);
        let Some(cur) = self.bpm else {
            // Initial acquisition: require two agreeing estimates.
            return self.persist(est, None, 2);
        };
        let rel = (est.bpm - cur).abs() / cur;
        if rel <= self.switch_ratio {
            self.candidate = None;
            self.candidate_count = 0;
            // Weighted smoothing; confident estimates move faster.
            let k = 0.15 + 0.25 * est.confidence as f64;
            let nb = cur + k * (est.bpm - cur);
            self.bpm = Some(nb);
            TempoUpdate::Adjusted(nb)
        } else {
            self.persist(est, Some(cur), self.hold)
        }
    }

    fn persist(&mut self, est: TempoEstimate, cur: Option<f64>, need: u32) -> TempoUpdate {
        match self.candidate {
            Some(c) if (est.bpm - c).abs() / c <= 0.015 => {
                self.candidate_count += 1;
                self.candidate = Some(c + 0.3 * (est.bpm - c));
            }
            _ => {
                self.candidate = Some(est.bpm);
                self.candidate_count = 1;
            }
        }
        if self.candidate_count >= need && est.confidence > 0.12 {
            let to = self.candidate.unwrap();
            self.bpm = Some(to);
            self.candidate = None;
            self.candidate_count = 0;
            TempoUpdate::Switched { from: cur, to }
        } else {
            cur.map(TempoUpdate::Held).unwrap_or(TempoUpdate::None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn impulse_odf(bpm: f64, fr: f64, secs: f64, offbeat_level: f32) -> FrameRing {
        let n = (secs * fr) as usize;
        let mut r = FrameRing::new(n + 10);
        let period = 60.0 * fr / bpm;
        for i in 0..n {
            let ph = (i as f64 / period).fract();
            let v = if ph < 1.0 / period {
                5.0
            } else if (ph - 0.5).abs() < 0.5 / period {
                offbeat_level
            } else {
                0.2
            };
            r.push(v);
        }
        r
    }

    #[test]
    fn finds_tempo_of_pulse_train() {
        let cfg = AnalyzerConfig::default();
        let fr = 44_100.0 / 256.0;
        for &bpm in &[92.0, 100.0, 122.0, 128.0, 140.0, 150.0, 174.0] {
            let mut est = TempoEstimator::new(&cfg, fr);
            let odf = impulse_odf(bpm, fr, 14.0, 2.0);
            let e = est.estimate(&odf).expect("estimate");
            assert!((e.bpm - bpm).abs() < 0.6, "bpm {bpm} → {}", e.bpm);
            assert!(e.confidence > 0.2, "confidence {}", e.confidence);
        }
    }

    #[test]
    fn smoother_holds_outliers_and_switches_on_persistence() {
        let cfg = AnalyzerConfig::default();
        let mut s = TempoSmoother::new(&cfg);
        let e = |bpm| TempoEstimate {
            bpm,
            confidence: 0.8,
        };
        assert!(matches!(s.update(e(128.0)), TempoUpdate::None));
        assert!(matches!(s.update(e(128.0)), TempoUpdate::Switched { .. }));
        // one-off outlier is held
        assert!(matches!(s.update(e(150.0)), TempoUpdate::Held(_)));
        assert!(matches!(s.update(e(128.1)), TempoUpdate::Adjusted(_)));
        for _ in 0..(cfg.tempo_switch_hold - 1) {
            assert!(matches!(s.update(e(140.0)), TempoUpdate::Held(_)));
        }
        assert!(matches!(s.update(e(140.0)), TempoUpdate::Switched { .. }));
        assert!((s.bpm.unwrap() - 140.0).abs() < 0.5);
    }
}
