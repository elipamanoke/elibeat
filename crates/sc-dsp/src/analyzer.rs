//! Top-level real-time analyser.

use crate::beat::BeatTracker;
use crate::config::AnalyzerConfig;
use crate::downbeat::DownbeatTracker;
use crate::onset::{
    BAND_AIR, BAND_HIGH, BAND_LOW, BandFlux, NUM_BANDS, Onset, OnsetPicker, PEAK_LOOKAHEAD,
};
use crate::ring::FrameRing;
use crate::sections::SectionDetector;
use crate::stft::Stft;
use crate::tempo::{TempoEstimator, TempoSmoother, TempoUpdate};
use sc_types::{MusicalEvent, OnsetKind, SectionState};

/// Number of log-spaced spectrum bands published for visualisation.
pub const VIS_BANDS: usize = 64;

#[derive(Debug, Clone, PartialEq)]
pub enum AnalysisEventKind {
    Onset {
        kind: OnsetKind,
        strength: f32,
    },
    /// A tracked beat (corrected position). `hit` = a matching onset was found.
    Beat {
        index: i64,
        beat_in_bar: u8,
        bpm: f64,
        confidence: f32,
        hit: bool,
    },
    TempoChanged {
        from: Option<f64>,
        to: f64,
    },
    Section(MusicalEvent),
}

/// An analysis event, timestamped in input sample positions.
#[derive(Debug, Clone, PartialEq)]
pub struct AnalysisEvent {
    pub sample_pos: f64,
    pub kind: AnalysisEventKind,
}

/// The current beat grid: beat `anchor_index` occurs at `anchor_sample`, and
/// beats repeat every `period_samples`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BeatGrid {
    pub anchor_sample: f64,
    pub anchor_index: i64,
    pub period_samples: f64,
    pub bpm: f64,
    pub beats_per_bar: u8,
    /// Beat index (mod `beats_per_bar`) that starts a bar.
    pub downbeat_offset: u8,
    pub downbeat_confidence: f32,
    pub confidence: f32,
}

impl BeatGrid {
    pub fn beat_in_bar(&self, index: i64) -> u8 {
        (index - self.downbeat_offset as i64).rem_euclid(self.beats_per_bar.max(1) as i64) as u8
    }
    /// Continuous beat position at a sample position.
    pub fn beat_at(&self, sample: f64) -> f64 {
        self.anchor_index as f64 + (sample - self.anchor_sample) / self.period_samples
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnalyzerState {
    pub samples_processed: u64,
    pub bpm: Option<f64>,
    pub tempo_confidence: f32,
    pub grid: Option<BeatGrid>,
    pub locked: bool,
    pub section: SectionState,
    pub rms_db: f32,
    pub manual_tempo: bool,
}

/// Data for real-time visualisation (copied out at UI rate by the engine).
#[derive(Debug, Clone)]
pub struct Visuals {
    /// dB, log-spaced 30 Hz – 16 kHz.
    pub spectrum_db: [f32; VIS_BANDS],
    /// Normalised onset functions per band (low, mid, high, air).
    pub band_odf: [f32; NUM_BANDS],
    pub odf: f32,
    pub rms_db: f32,
    /// Min/max of the samples in the last hop (waveform display).
    pub wave_min: f32,
    pub wave_max: f32,
    pub frame: i64,
}

pub struct Analyzer {
    cfg: AnalyzerConfig,
    sr: f64,
    hop: usize,
    n: usize,
    fr: f64,
    stft: Stft,
    /// Long-window STFT (4× size) for pitch resolution in the chroma.
    chroma_stft: Stft,
    chroma_delay: i64,
    flux: BandFlux,
    picker: OnsetPicker,
    bands: [FrameRing; NUM_BANDS],
    odf: FrameRing,
    low_energy: FrameRing,
    chroma: Vec<[f32; 12]>,
    pc_of_bin: Vec<i8>,
    vis_bins: Vec<(usize, usize)>,
    tempo: TempoEstimator,
    smoother: TempoSmoother,
    tracker: BeatTracker,
    downbeat: DownbeatTracker,
    sections: SectionDetector,
    frame: i64,
    samples: u64,
    hop_sq: f32,
    hop_min: f32,
    hop_max: f32,
    /// Slow peak follower of the low-band energy (kick gate reference).
    low_ref: f32,
    low_ref_decay: f32,
    /// Timing calibration in samples.
    calib: f64,
    frames_to_tempo: i64,
    tempo_interval: i64,
    prev_beat_frame: Option<f64>,
    vis: Visuals,
    state: AnalyzerState,
}

impl Analyzer {
    pub fn new(sample_rate: u32, cfg: AnalyzerConfig) -> Self {
        let sr = sample_rate as f64;
        // ≈ 23 ms analysis window, 4× overlap.
        let n = if sample_rate <= 50_000 {
            1024
        } else if sample_rate <= 100_000 {
            2048
        } else {
            4096
        };
        let hop = n / 4;
        let fr = sr / hop as f64;
        let stft = Stft::new(n, hop);
        let hz_per_bin = sr / n as f64;
        // Chroma needs ≤ ~1 semitone resolution: the short FFT's 43 Hz bins are
        // wider than a semitone below ~700 Hz, so use a 4× longer window.
        let cn = 4 * n;
        let chroma_hz = sr / cn as f64;
        let pc_of_bin = (0..=cn / 2)
            .map(|k| {
                let f = k as f64 * chroma_hz;
                if (200.0..=2500.0).contains(&f) {
                    let midi = 69.0 + 12.0 * (f / 440.0).log2();
                    (midi.round() as i64).rem_euclid(12) as i8
                } else {
                    -1
                }
            })
            .collect();
        let vis_bins = (0..VIS_BANDS)
            .map(|i| {
                let lo = 30.0 * (16000.0f64 / 30.0).powf(i as f64 / VIS_BANDS as f64);
                let hi = 30.0 * (16000.0f64 / 30.0).powf((i + 1) as f64 / VIS_BANDS as f64);
                let a = ((lo / hz_per_bin) as usize).max(1);
                let b = ((hi / hz_per_bin) as usize).max(a + 1).min(n / 2);
                (a, b)
            })
            .collect();
        let tempo = TempoEstimator::new(&cfg, fr);
        let hist = tempo.history_frames() + (fr * 2.0) as usize;
        let tempo_interval = (cfg.tempo_interval_s * fr).round().max(1.0) as i64;
        Self {
            sr,
            hop,
            n,
            fr,
            stft,
            chroma_stft: Stft::new(cn, n),
            // centre of the long window lags the short window's centre by (cn − n)/2 samples
            chroma_delay: ((cn - n) / 2 / hop) as i64,
            flux: BandFlux::new(sr as f32, n, fr as f32),
            picker: OnsetPicker::new(fr as f32),
            bands: std::array::from_fn(|_| FrameRing::new(hist)),
            odf: FrameRing::new(hist),
            low_energy: FrameRing::new(hist),
            chroma: vec![[0.0; 12]; (fr * 4.0) as usize],
            pc_of_bin,
            vis_bins,
            tempo,
            smoother: TempoSmoother::new(&cfg),
            tracker: BeatTracker::new(cfg.pll_phase_gain, cfg.pll_period_gain, cfg.pll_window),
            downbeat: DownbeatTracker::new(cfg.beats_per_bar),
            sections: SectionDetector::new(
                fr,
                cfg.silence_db,
                cfg.silence_hold_s,
                cfg.break_min_bars,
            ),
            frame: -1,
            samples: 0,
            hop_sq: 0.0,
            hop_min: 0.0,
            hop_max: 0.0,
            low_ref: 1e-9,
            calib: cfg.latency_calibration_ms * sr / 1000.0,
            // 20 s half-life
            low_ref_decay: 0.5f32.powf(1.0 / (20.0 * fr as f32)),
            frames_to_tempo: tempo_interval,
            tempo_interval,
            prev_beat_frame: None,
            vis: Visuals {
                spectrum_db: [-120.0; VIS_BANDS],
                band_odf: [0.0; NUM_BANDS],
                odf: 0.0,
                rms_db: -120.0,
                wave_min: 0.0,
                wave_max: 0.0,
                frame: 0,
            },
            state: AnalyzerState {
                samples_processed: 0,
                bpm: None,
                tempo_confidence: 0.0,
                grid: None,
                locked: false,
                section: SectionState::Silence,
                rms_db: -120.0,
                manual_tempo: false,
            },
            cfg,
        }
    }

    pub fn config(&self) -> &AnalyzerConfig {
        &self.cfg
    }
    pub fn sample_rate(&self) -> f64 {
        self.sr
    }
    pub fn frames_per_second(&self) -> f64 {
        self.fr
    }
    pub fn state(&self) -> &AnalyzerState {
        &self.state
    }
    pub fn visuals(&self) -> &Visuals {
        &self.vis
    }

    /// Analysis latency in samples between a sound and its onset event
    /// (window centre + peak-picking look-ahead). Beat events are produced
    /// later still, but are *predicted* by the grid, so trigger latency is
    /// governed by the clock's prediction, not by this value.
    pub fn onset_latency_samples(&self) -> f64 {
        (self.n / 2 + (PEAK_LOOKAHEAD as usize + 1) * self.hop) as f64
    }

    /// Sample position of (fractional) frame `f`. Frame `f` is the STFT whose
    /// last input sample is `(f+1)·hop − 1`; its centre is `n/2` earlier.
    #[inline]
    fn frame_to_sample(&self, f: f64) -> f64 {
        (f + 1.0) * self.hop as f64 - self.n as f64 / 2.0 + self.calib
    }
    #[inline]
    fn sample_to_frame(&self, s: f64) -> f64 {
        (s - self.calib + self.n as f64 / 2.0) / self.hop as f64 - 1.0
    }

    /// Process a block of mono samples. Events are appended to `events` (the
    /// caller should keep a pre-reserved Vec and clear it; no allocation
    /// happens here as long as its capacity suffices).
    pub fn process(&mut self, input: &[f32], events: &mut Vec<AnalysisEvent>) {
        for &x in input {
            self.samples += 1;
            self.hop_sq += x * x;
            self.hop_min = self.hop_min.min(x);
            self.hop_max = self.hop_max.max(x);
            let chroma_ready = self.chroma_stft.push(x);
            if self.stft.push(x) {
                self.on_frame(chroma_ready, events);
            }
        }
        self.state.samples_processed = self.samples;
    }

    fn on_frame(&mut self, chroma_ready: bool, events: &mut Vec<AnalysisEvent>) {
        self.frame += 1;
        let f = self.frame;
        let rms = (self.hop_sq / self.hop as f32).sqrt();
        let rms_db = 20.0 * rms.max(1e-7).log10();
        self.vis.wave_min = self.hop_min;
        self.vis.wave_max = self.hop_max;
        self.hop_sq = 0.0;
        self.hop_min = 0.0;
        self.hop_max = 0.0;

        self.stft.compute();
        let mag = self.stft.mag();
        let mut band = [0.0f32; NUM_BANDS];
        self.flux.process(mag, &mut band);

        // Chroma for downbeat features (every 4th frame, from the long STFT),
        // stored at the frame index matching the long window's centre.
        let cl = self.chroma.len();
        self.chroma[(f as usize) % cl] = [0.0; 12];
        if chroma_ready {
            let cm = self.chroma_stft.compute();
            let mut chroma = [0.0f32; 12];
            for (k, &pc) in self.pc_of_bin.iter().enumerate() {
                if pc >= 0 {
                    // log compression: harmony is quiet next to drums
                    chroma[pc as usize] += (1.0 + 100.0 * cm[k]).ln();
                }
            }
            let at = (f - self.chroma_delay).max(0) as usize;
            self.chroma[at % cl] = chroma;
        }
        // Visual spectrum.
        for (i, &(a, b)) in self.vis_bins.iter().enumerate() {
            let mut m = 0.0f32;
            for &v in &mag[a..b] {
                m = m.max(v);
            }
            self.vis.spectrum_db[i] = 20.0 * m.max(1e-7).log10();
        }

        // Combined ODF: kick-weighted, used for tempo and phase.
        let combined = 1.0 * band[0] + 0.45 * band[1] + 0.8 * band[2] + 0.2 * band[3];
        for b in 0..NUM_BANDS {
            self.bands[b].push(band[b]);
        }
        self.odf.push(combined);
        self.low_energy.push(self.flux.energy[BAND_LOW]);
        self.vis.band_odf = band;
        self.vis.odf = combined;
        self.vis.rms_db = rms_db;
        self.vis.frame = f;
        self.state.rms_db = rms_db;

        // Onsets.
        let le = self.flux.energy[BAND_LOW];
        self.low_ref = (self.low_ref * self.low_ref_decay).max(le);
        let c = f - PEAK_LOOKAHEAD;
        let low_now = self
            .low_energy
            .get(c)
            .max(self.low_energy.get(c + 1))
            .max(self.low_energy.get(c + 2));
        let low_energy_ok = low_now > 0.12 * self.low_ref;
        let mut onset: Option<Onset> = None;
        self.picker.pick(&self.bands, low_energy_ok, &mut onset);
        let mut kick = false;
        if let Some(o) = onset {
            kick = o.kind == OnsetKind::Kick;
            events.push(AnalysisEvent {
                sample_pos: self.frame_to_sample(o.frame),
                kind: AnalysisEventKind::Onset {
                    kind: o.kind,
                    strength: o.strength,
                },
            });
        }

        // Sections.
        let bar_frames = self
            .state
            .bpm
            .map(|b| 60.0 * self.fr / b * self.cfg.beats_per_bar as f64);
        if let Some(ev) = self.sections.on_frame(rms_db, kick, bar_frames) {
            if matches!(ev, MusicalEvent::SilenceStart) {
                // Long silence: tempo may change when music resumes; free the PLL.
                self.tracker.locked = false;
            }
            events.push(AnalysisEvent {
                sample_pos: self.frame_to_sample(f as f64),
                kind: AnalysisEventKind::Section(ev),
            });
        }
        self.state.section = self.sections.state;

        // Tempo.
        self.frames_to_tempo -= 1;
        if self.frames_to_tempo <= 0 && self.sections.state != SectionState::Silence {
            self.frames_to_tempo = self.tempo_interval;
            if let Some(est) = self.tempo.estimate(&self.odf) {
                match self.smoother.update(est) {
                    TempoUpdate::Switched { from, to } => {
                        self.tracker.set_period(60.0 * self.fr / to, true);
                        if !self.tracker.locked || from.is_some() {
                            self.tracker.acquire(&self.odf, f);
                        }
                        events.push(AnalysisEvent {
                            sample_pos: self.frame_to_sample(f as f64),
                            kind: AnalysisEventKind::TempoChanged { from, to },
                        });
                    }
                    TempoUpdate::Adjusted(bpm) => {
                        self.tracker.set_period(60.0 * self.fr / bpm, false);
                        if !self.tracker.locked {
                            self.tracker.acquire(&self.odf, f);
                        }
                    }
                    _ => {}
                }
            }
        }
        self.state.tempo_confidence = self.smoother.confidence;

        // Beat tracking.
        let allow_reacquire = self.sections.state == SectionState::Groove && !self.smoother.manual;
        if let Some(obs) = self.tracker.update(&self.odf, f, allow_reacquire) {
            // Features for the beat *before* this one (its interval just completed).
            if let Some(pb) = self.prev_beat_frame {
                let mut c = [0.0f32; 12];
                let (a, b) = (pb.round() as i64, obs.frame.round() as i64);
                let span = (b - a).clamp(0, self.chroma.len() as i64 - 1);
                for i in (b - span)..b {
                    let cv = &self.chroma[(i.max(0) as usize) % self.chroma.len()];
                    for k in 0..12 {
                        c[k] += cv[k];
                    }
                }
                // Remove the pitch-class-uniform part (noise, claps, hats) so
                // only harmonic content drives the novelty.
                let mean = c.iter().sum::<f32>() / 12.0;
                for v in c.iter_mut() {
                    *v = (*v - mean).max(0.0);
                }
                let w = (0.08 * obs.period).max(1.0) as i64;
                let pk = |r: &FrameRing| {
                    let mut m = 0.0f32;
                    for i in (a - w)..=(a + w) {
                        m = m.max(r.get(i));
                    }
                    m
                };
                let snare = pk(&self.bands[BAND_HIGH]);
                let air = pk(&self.bands[BAND_AIR]);
                let kick = pk(&self.bands[BAND_LOW]);
                if self.cfg.auto_downbeat || self.downbeat.manual {
                    self.downbeat.on_beat(obs.index - 1, &c, snare, air, kick);
                }
            }
            self.prev_beat_frame = Some(obs.frame);
            let bpm = 60.0 * self.fr / obs.period;
            let conf = self
                .smoother
                .confidence
                .max(if self.smoother.manual { 1.0 } else { 0.0 })
                * (0.3 + 0.7 * self.tracker.quality);
            events.push(AnalysisEvent {
                sample_pos: self.frame_to_sample(obs.frame),
                kind: AnalysisEventKind::Beat {
                    index: obs.index,
                    beat_in_bar: self.downbeat.beat_in_bar(obs.index),
                    bpm,
                    confidence: conf,
                    hit: obs.hit,
                },
            });
        }

        // Publish grid.
        self.state.locked = self.tracker.locked;
        self.state.bpm = self.smoother.bpm;
        self.state.manual_tempo = self.smoother.manual;
        self.state.grid = if self.tracker.locked && self.tracker.last_index >= 0 {
            let period_samples = self.tracker.period * self.hop as f64;
            Some(BeatGrid {
                anchor_sample: self.frame_to_sample(self.tracker.last_beat),
                anchor_index: self.tracker.last_index,
                period_samples,
                bpm: 60.0 * self.sr / period_samples,
                beats_per_bar: self.downbeat.beats_per_bar() as u8,
                downbeat_offset: self.downbeat.offset as u8,
                downbeat_confidence: if self.downbeat.manual {
                    1.0
                } else {
                    self.downbeat.confidence
                },
                confidence: self.smoother.confidence.max(if self.smoother.manual {
                    1.0
                } else {
                    0.0
                }) * (0.3 + 0.7 * self.tracker.quality),
            })
        } else {
            None
        };
    }

    // ------------------------------------------------------------------
    // Manual corrections (called from the control thread via the engine)
    // ------------------------------------------------------------------

    /// Force a tempo (`Some`) or return to automatic detection (`None`).
    pub fn set_manual_bpm(&mut self, bpm: Option<f64>) {
        match bpm {
            Some(b) if b > 0.0 => {
                self.smoother.manual = true;
                self.smoother.bpm = Some(b);
                self.smoother.confidence = 1.0;
                self.tracker.set_period(60.0 * self.fr / b, true);
                if !self.tracker.locked {
                    self.tracker.acquire(&self.odf, self.frame.max(0));
                }
            }
            _ => {
                self.smoother.manual = false;
                self.smoother.reset();
            }
        }
    }

    /// Declare that a beat happens at `sample_pos` (e.g. the user hit "sync"
    /// on the kick). The grid is re-anchored, keeping the tempo.
    pub fn align_beat_at(&mut self, sample_pos: f64) {
        if self.tracker.period <= 0.0 {
            return;
        }
        let f = self.sample_to_frame(sample_pos);
        self.tracker.anchor(f, self.frame.max(0));
    }

    /// Declare that the beat nearest to `sample_pos` is a downbeat; locks the
    /// bar offset until [`Analyzer::release_downbeat`] is called.
    pub fn set_downbeat_at(&mut self, sample_pos: f64) {
        if let Some(g) = self.state.grid {
            let idx = g.beat_at(sample_pos).round() as i64;
            self.downbeat.set_downbeat(idx, true);
        }
    }

    pub fn release_downbeat(&mut self) {
        self.downbeat.manual = false;
    }

    /// Shift the beat grid by `ms` milliseconds (positive = later).
    pub fn nudge_ms(&mut self, ms: f64) {
        self.tracker.shift(ms / 1000.0 * self.fr);
    }

    /// Double / halve the tracked tempo (manual metrical-level correction).
    pub fn scale_tempo(&mut self, factor: f64) {
        if let Some(b) = self.smoother.bpm {
            self.set_manual_bpm(Some(b * factor));
        }
    }

    pub fn reset(&mut self) {
        self.smoother.reset();
        self.smoother.manual = false;
        self.tracker.reset();
        self.downbeat.reset();
        self.prev_beat_frame = None;
    }
}
