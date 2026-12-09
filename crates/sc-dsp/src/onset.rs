//! Multi-band onset detection functions and transient classification.
//!
//! Each STFT frame is converted to log magnitude and compared with the
//! previous frame using SuperFlux-style maximum filtering over neighbouring
//! bins (Böck & Widmer, 2013), which suppresses false onsets from vibrato
//! and slowly-moving pads. The positive flux is summed separately in four
//! bands that separate the main percussive instruments of dance music:
//!
//! | band | range        | dominated by                         |
//! |------|--------------|--------------------------------------|
//! | low  | 30–150 Hz    | kick drum, bass                      |
//! | mid  | 150–1 kHz    | snare body, toms, bass harmonics     |
//! | high | 1–6 kHz      | snare / clap noise, leads            |
//! | air  | 6–16 kHz     | hi-hats, cymbals                     |
//!
//! Each band's flux is normalised by a slow running mean so that detection is
//! independent of mix balance and input level. A kick is therefore not "any
//! loud peak": it is a peak of the *low band* relative to its own recent
//! history, and a snare/clap is a high-band peak without a matching low-band
//! peak, etc.

use crate::ring::FrameRing;
use sc_types::OnsetKind;

pub const NUM_BANDS: usize = 4;
pub const BAND_LOW: usize = 0;
pub const BAND_MID: usize = 1;
pub const BAND_HIGH: usize = 2;
pub const BAND_AIR: usize = 3;
const BAND_EDGES_HZ: [(f32, f32); NUM_BANDS] = [
    (30.0, 150.0),
    (150.0, 1000.0),
    (1000.0, 6000.0),
    (6000.0, 16000.0),
];

/// Frames of look-ahead used by the peak picker (adds this much latency to
/// onset events, ≈ 12 ms at 44.1 kHz / hop 256).
pub const PEAK_LOOKAHEAD: i64 = 2;

pub struct BandFlux {
    bins: Vec<(usize, usize)>,
    log_lambda: f32,
    prev: Vec<f32>,
    cur: Vec<f32>,
    /// Raw (un-normalised) flux of the last frame per band.
    pub raw: [f32; NUM_BANDS],
    /// Band energies (mean |X|²) of the last frame.
    pub energy: [f32; NUM_BANDS],
    ema: [f32; NUM_BANDS],
    ema_alpha: f32,
    first: bool,
}

impl BandFlux {
    pub fn new(sample_rate: f32, fft_size: usize, frames_per_sec: f32) -> Self {
        let nb = fft_size / 2 + 1;
        let hz_per_bin = sample_rate / fft_size as f32;
        let bins = BAND_EDGES_HZ
            .iter()
            .map(|&(lo, hi)| {
                let a = ((lo / hz_per_bin).round() as usize).max(1);
                let b = ((hi.min(sample_rate * 0.49) / hz_per_bin).round() as usize)
                    .clamp(a + 1, nb - 1);
                (a, b)
            })
            .collect();
        Self {
            bins,
            log_lambda: 1000.0,
            prev: vec![0.0; nb],
            cur: vec![0.0; nb],
            raw: [0.0; NUM_BANDS],
            energy: [0.0; NUM_BANDS],
            ema: [1e-3; NUM_BANDS],
            // ≈ 2 s time constant
            ema_alpha: 1.0 / (2.0 * frames_per_sec),
            first: true,
        }
    }

    /// Process a magnitude spectrum; writes normalised band flux into `out`.
    pub fn process(&mut self, mag: &[f32], out: &mut [f32; NUM_BANDS]) {
        for (c, &m) in self.cur.iter_mut().zip(mag) {
            *c = (1.0 + self.log_lambda * m).ln();
        }
        for (band, &(a, b)) in self.bins.iter().enumerate() {
            let mut flux = 0.0;
            let mut e = 0.0;
            for k in a..b {
                // SuperFlux: compare against the max of the 3 neighbouring previous bins.
                let p = self.prev[k - 1].max(self.prev[k]).max(self.prev[k + 1]);
                let d = self.cur[k] - p;
                if d > 0.0 {
                    flux += d;
                }
                e += mag[k] * mag[k];
            }
            let n = (b - a) as f32;
            self.raw[band] = if self.first { 0.0 } else { flux / n };
            self.energy[band] = e / n;
        }
        std::mem::swap(&mut self.prev, &mut self.cur);
        self.first = false;

        // Adaptive normalisation with a floor relative to the loudest band, so a
        // band that is nearly empty (e.g. no kick in a breakdown) is not blown up.
        let max_ema = self.ema.iter().cloned().fold(0.0f32, f32::max);
        let floor = (0.08 * max_ema).max(1e-4);
        for b in 0..NUM_BANDS {
            self.ema[b] += self.ema_alpha * (self.raw[b] - self.ema[b]);
            out[b] = self.raw[b] / self.ema[b].max(floor);
        }
    }
}

/// A detected transient, in absolute frame units (fractional).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Onset {
    pub frame: f64,
    pub kind: OnsetKind,
    pub strength: f32,
}

/// Per-band adaptive peak picker with classification.
pub struct OnsetPicker {
    last_onset: [i64; NUM_BANDS],
    min_gap: [i64; NUM_BANDS],
    pre: i64,
    delta: f32,
}

impl OnsetPicker {
    pub fn new(frames_per_sec: f32) -> Self {
        let f = |s: f32| (s * frames_per_sec).round() as i64;
        Self {
            last_onset: [i64::MIN / 2; NUM_BANDS],
            // Minimum spacing per band: kicks ≥ 90 ms apart, hats ≥ 40 ms.
            min_gap: [f(0.09), f(0.06), f(0.05), f(0.04)],
            pre: f(0.10).max(4),
            delta: 0.6,
        }
    }

    /// Evaluate frame `c = last - PEAK_LOOKAHEAD` in every band. Returns up to
    /// one classified onset (the most salient class), written into `out`.
    ///
    /// `low_energy_ok` tells whether the low band carries real energy at the
    /// candidate frame (relative to its long-term peak); without it a low-band
    /// flux peak is leakage, not a kick.
    pub fn pick(
        &mut self,
        rings: &[FrameRing; NUM_BANDS],
        low_energy_ok: bool,
        out: &mut Option<Onset>,
    ) {
        *out = None;
        let last = rings[0].last_index();
        let c = last - PEAK_LOOKAHEAD;
        if c < self.pre {
            return;
        }
        let mut is_peak = [false; NUM_BANDS];
        let mut height = [0.0f32; NUM_BANDS];
        for b in 0..NUM_BANDS {
            let r = &rings[b];
            let v = r.get(c);
            let mut local_max = true;
            for i in (c - 3)..=(c + PEAK_LOOKAHEAD) {
                if i != c && r.get(i) > v {
                    local_max = false;
                    break;
                }
            }
            if !local_max {
                continue;
            }
            let mean = r.mean(c - self.pre, c + PEAK_LOOKAHEAD);
            let thr = mean * 1.4 + self.delta;
            if v > thr && c - self.last_onset[b] >= self.min_gap[b] {
                is_peak[b] = true;
                height[b] = v - mean;
            }
        }
        // Classification.
        // A kick needs a broadband attack (beater click / pitch sweep through
        // the mid band). A low-band onset without it is a bass note → Other.
        let attack = |b: usize| {
            (c - 1..=c + 1)
                .map(|i| rings[b].get(i))
                .fold(0.0f32, f32::max)
        };
        let kick_attack = attack(BAND_MID) > 1.2 || attack(BAND_HIGH) > 1.5;
        let kind = if is_peak[BAND_LOW] && kick_attack && low_energy_ok {
            Some((OnsetKind::Kick, height[BAND_LOW]))
        } else if is_peak[BAND_LOW] && low_energy_ok && !is_peak[BAND_HIGH] && !is_peak[BAND_AIR] {
            Some((OnsetKind::Other, height[BAND_LOW]))
        } else if is_peak[BAND_HIGH] && (is_peak[BAND_MID] || rings[BAND_MID].get(c) > 1.0) {
            Some((OnsetKind::Snare, height[BAND_HIGH]))
        } else if is_peak[BAND_AIR] && !is_peak[BAND_HIGH] {
            Some((OnsetKind::HiHat, height[BAND_AIR]))
        } else if is_peak[BAND_HIGH] {
            Some((OnsetKind::Snare, height[BAND_HIGH]))
        } else if is_peak[BAND_MID] {
            Some((OnsetKind::Other, height[BAND_MID]))
        } else {
            None
        };
        for b in 0..NUM_BANDS {
            if is_peak[b] {
                self.last_onset[b] = c;
            }
        }
        if let Some((kind, h)) = kind {
            // Parabolic interpolation in the band that classified the onset.
            let band = match kind {
                OnsetKind::Kick => BAND_LOW,
                OnsetKind::Snare => BAND_HIGH,
                OnsetKind::HiHat => BAND_AIR,
                OnsetKind::Other if is_peak[BAND_LOW] => BAND_LOW,
                OnsetKind::Other => BAND_MID,
            };
            let r = &rings[band];
            let (y0, y1, y2) = (r.get(c - 1), r.get(c), r.get(c + 1));
            let den = y0 - 2.0 * y1 + y2;
            let off = if den.abs() > 1e-9 {
                (0.5 * (y0 - y2) / den).clamp(-0.5, 0.5)
            } else {
                0.0
            };
            *out = Some(Onset {
                frame: c as f64 + off as f64,
                kind,
                strength: (h / 8.0).min(1.0),
            });
        }
    }
}
