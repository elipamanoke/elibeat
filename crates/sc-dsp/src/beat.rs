//! Beat phase tracking: comb-filter acquisition + phase-locked loop.
//!
//! **Acquisition.** Given the beat period P (from the tempo estimator), every
//! candidate phase φ ∈ [0, P) is scored by summing the ODF at the last J
//! beat positions implied by φ (a comb). The best phase anchors the grid.
//!
//! **Tracking.** Once locked, the tracker *predicts* each beat (`next_beat`).
//! When the ODF around a predicted beat is final, it searches a ±`pll_window`
//! window for the strongest local peak and measures the error e. The grid is
//! then corrected like a second-order PLL:
//!
//! ```text
//!   corrected = predicted + α·e          (phase correction)
//!   period    = period    + β·e          (frequency correction)
//! ```
//!
//! Beats without a significant peak (breakdowns, syncopation) are not
//! corrected – the PLL free-wheels on its period, which is exactly what keeps
//! lights in time through a break. A kick that is *not* close to a predicted
//! beat never pulls the grid, so syncopated kicks can't create false beats.
//!
//! **Re-acquisition.** Every 4 beats the global comb phase is compared with
//! the PLL phase. If they disagree by more than 12% of a beat for two
//! consecutive checks while kicks are present, the grid is re-anchored (this
//! catches the rare off-beat lock and genuine phase jumps at DJ transitions).
//! The beat *index* stays continuous across re-anchoring.

use crate::ring::FrameRing;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BeatObs {
    pub index: i64,
    /// Corrected beat position (frames).
    pub frame: f64,
    /// Raw measured peak position, if a peak was found.
    pub raw_frame: Option<f64>,
    pub hit: bool,
    pub period: f64,
}

pub struct BeatTracker {
    pub period: f64,
    /// Period implied by the tempo estimator (frequency reference).
    target_period: f64,
    pub next_beat: f64,
    pub next_index: i64,
    pub locked: bool,
    /// EMA of the hit rate, 0..1.
    pub quality: f32,
    /// Last corrected beat (grid anchor).
    pub last_beat: f64,
    pub last_index: i64,
    alpha: f64,
    beta: f64,
    window: f64,
    disagree: u32,
    beats_since_check: u32,
}

const PEAK_GUARD: f64 = 2.0;

impl BeatTracker {
    pub fn new(alpha: f64, beta: f64, window: f64) -> Self {
        Self {
            period: 0.0,
            target_period: 0.0,
            next_beat: 0.0,
            next_index: 0,
            locked: false,
            quality: 0.0,
            last_beat: 0.0,
            last_index: -1,
            alpha,
            beta,
            window,
            disagree: 0,
            beats_since_check: 0,
        }
    }

    pub fn reset(&mut self) {
        let (a, b, w) = (self.alpha, self.beta, self.window);
        *self = Self::new(a, b, w);
    }

    /// Set the reference period. `hard` = tempo switch (period replaced).
    pub fn set_period(&mut self, period: f64, hard: bool) {
        self.target_period = period;
        if hard || self.period <= 0.0 {
            self.period = period;
        } else if (period - self.period).abs() / self.period > 0.01 {
            // gentle pull towards the estimator when they disagree by > 1%
            self.period += 0.1 * (period - self.period);
        }
    }

    /// Comb-filter phase search. Returns (last beat frame, salience 0..1).
    pub fn comb_phase(&self, odf: &FrameRing, now: i64, beats: usize) -> Option<(f64, f32)> {
        let p = self.period;
        if p < 4.0 {
            return None;
        }
        let reference = now as f64 - PEAK_GUARD;
        if (reference - beats as f64 * p) < odf.oldest_index() as f64 {
            return None;
        }
        let steps = (p * 4.0).ceil() as usize;
        let mut best = (0.0f64, f32::MIN);
        let mut sum = 0.0f32;
        for s in 0..steps {
            let phi = s as f64 * 0.25;
            let mut score = 0.0f32;
            let mut w = 1.0f32;
            for j in 0..beats {
                score += w * odf.interp(reference - phi - j as f64 * p);
                w *= 0.9;
            }
            sum += score;
            if score > best.1 {
                best = (phi, score);
            }
        }
        let mean = sum / steps as f32;
        let salience = ((best.1 - mean) / (best.1.abs() + 1e-6)).clamp(0.0, 1.0);
        Some((reference - best.0, salience))
    }

    /// Anchor the grid at `beat_frame`, keeping index continuity if locked before.
    pub fn anchor(&mut self, beat_frame: f64, now: i64) {
        let index = if self.last_index >= 0 && self.period > 0.0 {
            self.last_index + ((beat_frame - self.last_beat) / self.period).round() as i64
        } else {
            0
        };
        self.last_beat = beat_frame;
        self.last_index = index;
        self.next_beat = beat_frame + self.period;
        self.next_index = index + 1;
        // Skip predicted beats whose evaluation window has already passed.
        while self.next_beat + self.window * self.period + PEAK_GUARD < now as f64 - self.period {
            self.next_beat += self.period;
            self.next_index += 1;
        }
        self.locked = true;
        self.disagree = 0;
        self.beats_since_check = 0;
    }

    /// Try to acquire a lock from scratch.
    pub fn acquire(&mut self, odf: &FrameRing, now: i64) -> bool {
        if let Some((beat, sal)) = self.comb_phase(odf, now, 8)
            && sal > 0.05
        {
            self.anchor(beat, now);
            self.quality = 0.5;
            return true;
        }
        false
    }

    /// Shift the whole grid by `frames` (manual nudge).
    pub fn shift(&mut self, frames: f64) {
        self.next_beat += frames;
        self.last_beat += frames;
    }

    /// Advance the tracker to frame `now`. Returns a beat observation when a
    /// predicted beat's evaluation window has completed.
    pub fn update(&mut self, odf: &FrameRing, now: i64, allow_reacquire: bool) -> Option<BeatObs> {
        if !self.locked || self.period <= 0.0 {
            return None;
        }
        let p = self.period;
        let w = self.window * p;
        if (now as f64) < self.next_beat + w + PEAK_GUARD {
            return None;
        }
        let pred = self.next_beat;
        // Search the window for the best local maximum, weighting by proximity.
        let lo = (pred - w).ceil() as i64;
        let hi = (pred + w).floor() as i64;
        let mut best: Option<(i64, f32)> = None;
        let sigma = 0.12 * p;
        for i in lo..=hi {
            let v = odf.get(i);
            if v <= odf.get(i - 1) || v < odf.get(i + 1) {
                continue;
            }
            let d = (i as f64 - pred) / sigma;
            let s = v * (-0.5 * d * d).exp() as f32;
            if best.is_none_or(|(_, bs)| s > bs) {
                best = Some((i, s));
            }
        }
        // Significance against the local ODF level over the last two beats.
        let mean = odf.mean((pred - 2.0 * p) as i64, pred as i64);
        let mut raw = None;
        if let Some((i, _)) = best {
            let v = odf.get(i);
            if v > mean * 1.5 + 0.3 {
                let (y0, y1, y2) = (odf.get(i - 1), v, odf.get(i + 1));
                let den = y0 - 2.0 * y1 + y2;
                let off = if den.abs() > 1e-9 {
                    (0.5 * (y0 - y2) / den).clamp(-0.5, 0.5)
                } else {
                    0.0
                };
                raw = Some(i as f64 + off as f64);
            }
        }
        let corrected = if let Some(r) = raw {
            let e = r - pred;
            self.period += self.beta * e;
            if self.target_period > 0.0 {
                let (mn, mx) = (self.target_period * 0.94, self.target_period * 1.06);
                self.period = self.period.clamp(mn, mx);
            }
            self.quality += 0.1 * (1.0 - self.quality);
            pred + self.alpha * e
        } else {
            self.quality += 0.1 * (0.0 - self.quality);
            pred
        };
        let obs = BeatObs {
            index: self.next_index,
            frame: corrected,
            raw_frame: raw,
            hit: raw.is_some(),
            period: self.period,
        };
        self.last_beat = corrected;
        self.last_index = self.next_index;
        self.next_beat = corrected + self.period;
        self.next_index += 1;

        // Periodic consistency check against the global comb phase.
        self.beats_since_check += 1;
        if allow_reacquire && self.beats_since_check >= 4 {
            self.beats_since_check = 0;
            if let Some((comb_beat, sal)) = self.comb_phase(odf, now, 8) {
                let mut d = (comb_beat - self.last_beat) % self.period;
                if d > self.period / 2.0 {
                    d -= self.period;
                } else if d < -self.period / 2.0 {
                    d += self.period;
                }
                if d.abs() > 0.12 * self.period && sal > 0.15 {
                    self.disagree += 1;
                    if self.disagree >= 2 {
                        let target = self.last_beat + d;
                        self.anchor(target, now);
                    }
                } else {
                    self.disagree = 0;
                }
            }
        }
        Some(obs)
    }
}
