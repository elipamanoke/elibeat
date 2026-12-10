//! # sc-clock – the master musical clock
//!
//! The clock is a piecewise-linear model of musical time:
//!
//! ```text
//!   B(t) = base_beat + (t − base_ns) · rate,     rate = bpm_eff / 60 s
//! ```
//!
//! `B` is a continuous beat position. Every query (`snapshot`, beat
//! prediction) evaluates this model, so its resolution is the monotonic clock
//! resolution, independent of UI or analysis rates.
//!
//! ## Corrections without jumps
//!
//! A source observation states "a beat line of *my* grid is at time Tₛ, it is
//! beat k of the bar, tempo is X". The clock only uses the **phase**:
//!
//! * `err = B(Tₛ) − round(B(Tₛ))` (in beats, −0.5…0.5)
//! * the effective tempo is offset by `−err / correction_beats`, clamped to
//!   ±`max_slew` (default 4 %), i.e. phase errors are *slewed out* like a PLL,
//!   so the beat position stays continuous and monotonic;
//! * only if `|err|` exceeds `snap_threshold_beats` on two consecutive
//!   observations is the model re-based (a visible "snap"); the integer beat
//!   counter still stays continuous (nearest-beat alignment).
//!
//! Bar alignment (`beat_in_bar`) is corrected separately by moving the bar
//! offset — beat phase is unaffected — after two agreeing observations.
//!
//! When observations stop, the clock **free-wheels** on its last tempo with
//! a decaying confidence, so outputs keep running through short dropouts.

use sc_types::{ClockSnapshot, MonoNs, SCHEMA_VERSION, SourceKind, SourceObservation, SyncStatus};
use serde::{Deserialize, Serialize};

const NS: f64 = 1e9;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClockConfig {
    /// Maximum relative tempo offset used to slew out phase errors (0.04 = ±4 %).
    pub max_slew: f64,
    /// Number of beats over which a phase error is corrected.
    pub correction_beats: f64,
    /// Phase error (beats) above which the clock snaps instead of slewing.
    pub snap_threshold_beats: f64,
    /// Relative tempo change applied immediately (above: treated as a jump).
    pub tempo_jump_ratio: f64,
    /// Max tempo slew rate for small tempo changes, BPM per second.
    pub tempo_slew_bpm_per_s: f64,
    /// After this long without observations the status becomes Freewheel.
    pub freewheel_after_ms: f64,
    /// Confidence half-life while free-wheeling.
    pub confidence_half_life_ms: f64,
    pub beats_per_bar: u8,
}

impl Default for ClockConfig {
    fn default() -> Self {
        Self {
            max_slew: 0.04,
            correction_beats: 2.0,
            snap_threshold_beats: 0.3,
            tempo_jump_ratio: 0.08,
            tempo_slew_bpm_per_s: 8.0,
            freewheel_after_ms: 1500.0,
            confidence_half_life_ms: 8000.0,
            beats_per_bar: 4,
        }
    }
}

/// Events produced by the clock itself (for logging / the UI).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub enum ClockEvent {
    Started {
        bpm: f64,
    },
    Snapped {
        error_beats: f64,
    },
    BarRealigned {
        from_beat_in_bar: u8,
        to_beat_in_bar: u8,
    },
    TempoJump {
        from: f64,
        to: f64,
    },
}

#[derive(Debug, Clone)]
pub struct MasterClock {
    cfg: ClockConfig,
    base_ns: MonoNs,
    base_beat: f64,
    /// Nominal tempo (what is displayed / sent as BPM).
    bpm: f64,
    /// Tempo the nominal tempo is slewing towards.
    target_bpm: f64,
    /// Relative phase-correction offset currently applied to the rate.
    correction: f64,
    /// Beat position (mod bpb) where bars start.
    bar_offset: i64,
    status: SyncStatus,
    active_source: Option<SourceKind>,
    confidence: f32,
    last_obs_ns: MonoNs,
    last_error: f64,
    snap_votes: u32,
    /// (implied bar offset, consecutive votes)
    bar_votes: (u8, u32),
    running: bool,
    frozen_beat: f64,
}

impl Default for MasterClock {
    fn default() -> Self {
        Self::new(ClockConfig::default())
    }
}

impl MasterClock {
    pub fn new(cfg: ClockConfig) -> Self {
        Self {
            cfg,
            base_ns: 0,
            base_beat: 0.0,
            bpm: 0.0,
            target_bpm: 0.0,
            correction: 0.0,
            bar_offset: 0,
            status: SyncStatus::Idle,
            active_source: None,
            confidence: 0.0,
            last_obs_ns: 0,
            last_error: 0.0,
            snap_votes: 0,
            bar_votes: (0, 0),
            running: false,
            frozen_beat: 0.0,
        }
    }

    pub fn config(&self) -> &ClockConfig {
        &self.cfg
    }
    pub fn set_config(&mut self, cfg: ClockConfig) {
        self.cfg = cfg;
    }
    pub fn bpm(&self) -> f64 {
        self.bpm
    }
    pub fn is_running(&self) -> bool {
        self.running
    }
    pub fn status(&self) -> SyncStatus {
        self.status
    }
    pub fn active_source(&self) -> Option<SourceKind> {
        self.active_source
    }
    pub fn set_active_source(&mut self, s: Option<SourceKind>) {
        self.active_source = s;
    }

    #[inline]
    fn rate_per_ns(&self) -> f64 {
        self.bpm * (1.0 + self.correction) / 60.0 / NS
    }

    /// Continuous beat position at monotonic time `t`.
    #[inline]
    pub fn beat_at(&self, t: MonoNs) -> f64 {
        if !self.running {
            return self.frozen_beat;
        }
        self.base_beat + (t - self.base_ns) as f64 * self.rate_per_ns()
    }

    /// Predicted monotonic time at which the clock reaches beat position `beat`
    /// (assuming the current tempo and correction persist).
    pub fn time_of_beat(&self, beat: f64) -> Option<MonoNs> {
        let r = self.rate_per_ns();
        if !self.running || r <= 0.0 {
            return None;
        }
        Some(self.base_ns + ((beat - self.base_beat) / r).round() as MonoNs)
    }

    /// Re-base the linear model at `t` (keeps B continuous) before changing the rate.
    fn rebase(&mut self, t: MonoNs) {
        self.base_beat = self.beat_at(t);
        self.base_ns = t;
    }

    /// Advance slewed tempo state to `t` (called on observations and snapshots).
    fn advance(&mut self, t: MonoNs) {
        if !self.running || self.bpm == self.target_bpm || t <= self.base_ns {
            return;
        }
        let dt = (t - self.base_ns) as f64 / NS;
        let max_step = self.cfg.tempo_slew_bpm_per_s * dt;
        let d = (self.target_bpm - self.bpm).clamp(-max_step, max_step);
        self.rebase(t);
        self.bpm += d;
    }

    fn bpb(&self) -> i64 {
        self.cfg.beats_per_bar.max(1) as i64
    }

    /// Start the clock at `t` with beat 0 on a downbeat.
    pub fn start(&mut self, t: MonoNs, bpm: f64) -> ClockEvent {
        self.base_ns = t;
        self.base_beat = 0.0;
        self.bpm = bpm;
        self.target_bpm = bpm;
        self.correction = 0.0;
        self.bar_offset = 0;
        self.running = true;
        self.status = SyncStatus::Acquiring;
        self.last_obs_ns = t;
        ClockEvent::Started { bpm }
    }

    /// Stop (freeze) the clock; outputs see a constant position.
    pub fn stop(&mut self, t: MonoNs) {
        if self.running {
            self.frozen_beat = self.beat_at(t);
            self.running = false;
        }
        self.status = SyncStatus::Stopped;
    }

    /// Resume after `stop`, continuing from the frozen position.
    pub fn resume(&mut self, t: MonoNs) {
        if !self.running && self.bpm > 0.0 {
            self.base_beat = self.frozen_beat;
            self.base_ns = t;
            self.running = true;
            self.status = SyncStatus::Freewheel;
        }
    }

    /// Feed an observation from the *active* source.
    pub fn observe(&mut self, obs: &SourceObservation, now: MonoNs, out: &mut Vec<ClockEvent>) {
        if obs.bpm <= 0.0 || !obs.bpm.is_finite() {
            return;
        }
        self.active_source = Some(obs.source);
        self.last_obs_ns = obs.observed_at_ns.max(self.last_obs_ns);
        self.confidence = obs.confidence;
        if !self.running {
            if self.bpm > 0.0 && self.status == SyncStatus::Stopped {
                self.resume(now);
            } else {
                out.push(self.start(obs.beat_time_ns, obs.bpm));
                // Align bar so that the observed beat has the observed position.
                if let Some(k) = obs.beat_in_bar {
                    self.bar_offset = (-(k as i64)).rem_euclid(self.bpb());
                }
            }
        }
        self.advance(now);

        // ---- tempo ----
        let rel = (obs.bpm - self.bpm).abs() / self.bpm;
        if rel > self.cfg.tempo_jump_ratio {
            out.push(ClockEvent::TempoJump {
                from: self.bpm,
                to: obs.bpm,
            });
            self.rebase(now);
            self.bpm = obs.bpm;
        }
        self.target_bpm = obs.bpm;

        // ---- phase ----
        let b = self.beat_at(obs.beat_time_ns);
        let nearest = b.round();
        let err = b - nearest; // >0: clock is ahead of the source
        self.last_error = err;
        if err.abs() > self.cfg.snap_threshold_beats {
            self.snap_votes += 1;
        } else {
            self.snap_votes = 0;
        }
        self.rebase(now);
        if self.snap_votes >= 2 {
            // Snap: shift position by −err, keeps integer beat counter continuous.
            self.base_beat -= err;
            self.correction = 0.0;
            self.snap_votes = 0;
            out.push(ClockEvent::Snapped { error_beats: err });
        } else {
            let c = (-err / self.cfg.correction_beats).clamp(-self.cfg.max_slew, self.cfg.max_slew);
            self.correction = c;
        }

        // ---- bar ----
        if let Some(k) = obs.beat_in_bar {
            let n = nearest as i64;
            let cur = (n - self.bar_offset).rem_euclid(self.bpb()) as u8;
            if cur != k {
                // Vote on the implied bar offset (stable across beats).
                let implied = (n - k as i64).rem_euclid(self.bpb()) as u8;
                let votes = if self.bar_votes.0 == implied {
                    self.bar_votes.1 + 1
                } else {
                    1
                };
                self.bar_votes = (implied, votes);
                if votes >= 2 {
                    self.bar_offset = implied as i64;
                    self.bar_votes = (0, 0);
                    out.push(ClockEvent::BarRealigned {
                        from_beat_in_bar: cur,
                        to_beat_in_bar: k,
                    });
                }
            } else {
                self.bar_votes = (0, 0);
            }
        }

        self.status = if self.last_error.abs() < 0.05 {
            SyncStatus::Locked
        } else {
            SyncStatus::Acquiring
        };
    }

    /// Manual tempo (no phase information): starts the clock if needed.
    pub fn set_tempo(&mut self, t: MonoNs, bpm: f64) {
        if bpm <= 0.0 {
            return;
        }
        if !self.running {
            self.start(t, bpm);
            self.status = SyncStatus::Freewheel;
            return;
        }
        self.rebase(t);
        self.bpm = bpm;
        self.target_bpm = bpm;
        self.correction = 0.0;
    }

    /// Declare that a beat happens *now* (manual "sync" button): snaps the phase
    /// to the nearest beat, keeping the beat counter continuous.
    pub fn align_beat(&mut self, t: MonoNs) {
        if !self.running {
            return;
        }
        let b = self.beat_at(t);
        self.rebase(t);
        self.base_beat = b.round();
        self.correction = 0.0;
    }

    /// Declare that the current (nearest) beat is beat 1 of the bar.
    pub fn align_downbeat(&mut self, t: MonoNs) {
        let n = self.beat_at(t).round() as i64;
        self.bar_offset = n.rem_euclid(self.bpb());
    }

    /// Shift the phase by `ms` (positive = later beats).
    pub fn nudge_ms(&mut self, t: MonoNs, ms: f64) {
        if !self.running {
            return;
        }
        self.rebase(t);
        self.base_beat -= ms / 1000.0 * self.bpm / 60.0;
    }

    pub fn snapshot(&mut self, t: MonoNs) -> ClockSnapshot {
        self.advance(t);
        if !self.running && self.bpm <= 0.0 {
            return ClockSnapshot::idle(t);
        }
        let since = (t - self.last_obs_ns) as f64 / 1e6;
        let mut status = self.status;
        let mut confidence = self.confidence;
        if self.running && since > self.cfg.freewheel_after_ms {
            status = SyncStatus::Freewheel;
            self.status = status;
            // While free-wheeling, the phase correction must not keep pulling.
            if self.correction != 0.0 {
                self.rebase(t);
                self.correction = 0.0;
            }
        }
        if status == SyncStatus::Freewheel {
            let over = (since - self.cfg.freewheel_after_ms).max(0.0);
            confidence *= 0.5f64.powf(over / self.cfg.confidence_half_life_ms) as f32;
        }
        let beat = self.beat_at(t);
        let bpb = self.bpb();
        let beat_number = beat.floor() as i64;
        let beat_phase = beat - beat.floor();
        let rel_bar_beat = beat - self.bar_offset as f64;
        let bar_pos = rel_bar_beat / bpb as f64;
        let bar_number = bar_pos.floor() as i64;
        let bar_phase = bar_pos - bar_pos.floor();
        let beat_in_bar = (beat_number - self.bar_offset).rem_euclid(bpb) as u8;
        let next_beat_ns = self.time_of_beat(beat.floor() + 1.0).unwrap_or(t);
        let next_bar_beat = (bar_number + 1) as f64 * bpb as f64 + self.bar_offset as f64;
        let next_bar_ns = self.time_of_beat(next_bar_beat).unwrap_or(t);
        ClockSnapshot {
            schema: SCHEMA_VERSION,
            at_ns: t,
            bpm: self.bpm,
            beat_position: beat,
            beat_number,
            bar_number,
            beat_in_bar,
            beats_per_bar: bpb as u8,
            beat_phase,
            bar_phase,
            is_downbeat: beat_in_bar == 0 && beat_phase < 0.1,
            quarter_position: beat,
            eighth_position: beat * 2.0,
            sixteenth_position: beat * 4.0,
            next_beat_ns,
            next_bar_ns,
            confidence,
            active_source: self.active_source,
            status,
            phase_error_beats: self.last_error,
        }
    }

    /// Beat index (integer) at which bar `bar` starts.
    pub fn bar_start_beat(&self, bar: i64) -> i64 {
        bar * self.bpb() + self.bar_offset
    }

    /// Bar offset (beat index mod beats-per-bar that starts a bar).
    pub fn bar_offset(&self) -> i64 {
        self.bar_offset
    }
}

/// Tap-tempo helper: average of the last taps, reset after a pause.
#[derive(Debug, Default, Clone)]
pub struct TapTempo {
    taps: Vec<MonoNs>,
}

impl TapTempo {
    /// Register a tap; returns the tempo once ≥ 3 taps are available.
    pub fn tap(&mut self, t: MonoNs) -> Option<f64> {
        if let Some(&last) = self.taps.last()
            && (t - last) as f64 > 2.0 * NS
        {
            self.taps.clear();
        }
        self.taps.push(t);
        if self.taps.len() > 8 {
            self.taps.remove(0);
        }
        if self.taps.len() < 3 {
            return None;
        }
        // Least-squares slope through (i, t_i) is robust to single sloppy taps.
        let n = self.taps.len() as f64;
        let t0 = self.taps[0];
        let (mut sx, mut sy, mut sxx, mut sxy) = (0.0, 0.0, 0.0, 0.0);
        for (i, &ti) in self.taps.iter().enumerate() {
            let x = i as f64;
            let y = (ti - t0) as f64 / NS;
            sx += x;
            sy += y;
            sxx += x * x;
            sxy += x * y;
        }
        let period = (n * sxy - sx * sy) / (n * sxx - sx * sx);
        (period > 0.0).then(|| 60.0 / period)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: i64 = 1_000_000;

    fn obs(source: SourceKind, t: MonoNs, beat_in_bar: u8, bpm: f64) -> SourceObservation {
        SourceObservation {
            source,
            channel: 0,
            observed_at_ns: t,
            beat_time_ns: t,
            beat_in_bar: Some(beat_in_bar),
            beats_per_bar: 4,
            bpm,
            confidence: 0.9,
            playing: true,
        }
    }

    /// Generates observations of a perfect grid: beat k at t0 + k·period.
    fn grid(
        c: &mut MasterClock,
        t0: MonoNs,
        bpm: f64,
        from: i64,
        to: i64,
        offset_ns: i64,
    ) -> Vec<ClockEvent> {
        let p = (60.0 / bpm * 1e9) as i64;
        let mut ev = Vec::new();
        for k in from..to {
            let t = t0 + k * p + offset_ns;
            c.observe(
                &obs(SourceKind::DjLink, t, (k.rem_euclid(4)) as u8, bpm),
                t,
                &mut ev,
            );
        }
        ev
    }

    #[test]
    fn locks_to_constant_grid() {
        let mut c = MasterClock::default();
        let ev = grid(&mut c, 1_000 * MS, 128.0, 0, 32, 0);
        assert!(matches!(ev[0], ClockEvent::Started { .. }));
        let p = (60.0 / 128.0 * 1e9) as i64;
        let s = c.snapshot(1_000 * MS + 32 * p + p / 2);
        assert_eq!(s.status, SyncStatus::Locked);
        assert!((s.beat_phase - 0.5).abs() < 1e-3, "phase {}", s.beat_phase);
        assert_eq!(s.beat_in_bar, 0); // beat 32 ≡ 0 mod 4
        assert!((s.bpm - 128.0).abs() < 1e-9);
    }

    #[test]
    fn phase_error_is_slewed_without_discontinuity() {
        let mut c = MasterClock::default();
        grid(&mut c, 0, 120.0, 0, 8, 0);
        // Source grid shifts by +60 ms (0.12 beat at 120 BPM): must be slewed, not snapped.
        let p = 500 * MS;
        let mut prev = f64::MIN;
        let mut max_step = 0.0f64;
        let mut ev = Vec::new();
        for k in 8..40 {
            let t_obs = k * p + 60 * MS;
            // evaluate the model every millisecond between observations
            let mut t = (k - 1) * p + 60 * MS;
            while t < t_obs {
                let b = c.beat_at(t);
                if prev > f64::MIN {
                    max_step = max_step.max(b - prev);
                }
                assert!(b >= prev, "beat position went backwards");
                prev = b;
                t += MS;
            }
            c.observe(
                &obs(SourceKind::Audio, t_obs, (k % 4) as u8, 120.0),
                t_obs,
                &mut ev,
            );
        }
        assert!(
            ev.iter().all(|e| !matches!(e, ClockEvent::Snapped { .. })),
            "{ev:?}"
        );
        // 1 ms at 120 BPM = 0.002 beats; with ≤4 % slew a step can't exceed 0.00208.
        assert!(max_step < 0.0021, "max step {max_step}");
        let s = c.snapshot(40 * p + 60 * MS);
        assert!(
            s.phase_error_beats.abs() < 0.002,
            "residual {}",
            s.phase_error_beats
        );
    }

    #[test]
    fn large_error_snaps_after_two_votes_and_keeps_counter() {
        let mut c = MasterClock::default();
        grid(&mut c, 0, 120.0, 0, 8, 0);
        let before = c.beat_at(8 * 500 * MS).round();
        let ev = grid(&mut c, 0, 120.0, 8, 12, 200 * MS); // 0.4 beat shift
        assert!(ev.iter().any(|e| matches!(e, ClockEvent::Snapped { .. })));
        let after = c.beat_at(12 * 500 * MS + 200 * MS).round();
        assert_eq!(after - before, 4.0, "beat counter must stay continuous");
    }

    #[test]
    fn bar_realigns_after_two_observations() {
        let mut c = MasterClock::default();
        grid(&mut c, 0, 128.0, 0, 8, 0);
        let p = (60.0 / 128.0 * 1e9) as i64;
        let mut ev = Vec::new();
        for k in 8..12 {
            // source now says the bar starts one beat later
            c.observe(
                &obs(
                    SourceKind::DjLink,
                    k * p,
                    ((k - 1).rem_euclid(4)) as u8,
                    128.0,
                ),
                k * p,
                &mut ev,
            );
        }
        assert!(
            ev.iter()
                .any(|e| matches!(e, ClockEvent::BarRealigned { .. }))
        );
        let s = c.snapshot(13 * p);
        assert_eq!(s.beat_in_bar, 0);
    }

    #[test]
    fn freewheels_and_decays_confidence() {
        let mut c = MasterClock::default();
        grid(&mut c, 0, 125.0, 0, 16, 0);
        let p = (60.0 / 125.0 * 1e9) as i64;
        let s1 = c.snapshot(16 * p);
        let s2 = c.snapshot(16 * p + 20_000 * MS);
        assert_eq!(s2.status, SyncStatus::Freewheel);
        assert!(s2.confidence < s1.confidence * 0.3);
        // Phase keeps running at the last tempo: beat 16 + 20 s·125/60.
        let expected = 16.0 + 20.0 * 125.0 / 60.0;
        assert!((s2.beat_position - expected).abs() < 0.01);
    }

    #[test]
    fn tracks_drifting_source_clock() {
        // Source runs 100 ppm fast relative to our monotonic clock (e.g. audio
        // interface crystal); the source reports its nominal 128 BPM.
        let mut c = MasterClock::default();
        let p_true = 60.0 / 128.0 * 1e9 / (1.0 + 100e-6);
        let mut ev = Vec::new();
        let mut worst = 0.0f64;
        for k in 0..2000i64 {
            let t = (k as f64 * p_true) as i64;
            if k > 16 {
                let b = c.beat_at(t);
                worst = worst.max((b - b.round()).abs());
            }
            c.observe(&obs(SourceKind::Audio, t, (k % 4) as u8, 128.0), t, &mut ev);
        }
        // Residual phase error stays tiny (≈ drift·correction_beats), no snaps.
        assert!(worst < 0.002, "worst phase error {worst} beats");
        assert!(ev.iter().all(|e| !matches!(e, ClockEvent::Snapped { .. })));
    }

    #[test]
    fn tempo_slews_and_jumps() {
        let mut c = MasterClock::default();
        grid(&mut c, 0, 128.0, 0, 8, 0);
        let mut ev = Vec::new();
        let t = 8 * (60.0 / 128.0 * 1e9) as i64;
        c.observe(&obs(SourceKind::DjLink, t, 0, 129.0), t, &mut ev);
        // small change slews at ≤ 8 BPM/s
        let s = c.snapshot(t + 50 * MS);
        assert!(s.bpm > 128.0 && s.bpm < 129.0, "{}", s.bpm);
        let s = c.snapshot(t + 500 * MS);
        assert!((s.bpm - 129.0).abs() < 1e-9);
        // big change jumps
        c.observe(
            &obs(SourceKind::DjLink, t + 600 * MS, 1, 140.0),
            t + 600 * MS,
            &mut ev,
        );
        assert!(ev.iter().any(|e| matches!(e, ClockEvent::TempoJump { .. })));
        assert_eq!(c.bpm(), 140.0);
    }

    #[test]
    fn manual_controls() {
        let mut c = MasterClock::default();
        c.set_tempo(0, 120.0);
        assert_eq!(c.snapshot(250 * MS).beat_phase, 0.5);
        c.align_beat(260 * MS); // user hits sync slightly after the half-beat
        let s = c.snapshot(260 * MS);
        assert!(s.beat_phase.abs() < 1e-9 || (1.0 - s.beat_phase) < 1e-9);
        c.align_downbeat(260 * MS);
        assert_eq!(c.snapshot(270 * MS).beat_in_bar, 0);
        c.nudge_ms(300 * MS, 10.0);
        let s = c.snapshot(300 * MS);
        assert!(
            (s.beat_position - (1.0 + 40.0 / 500.0 - 0.02)).abs() < 1e-6,
            "{}",
            s.beat_position
        );
        c.stop(400 * MS);
        let frozen = c.snapshot(900 * MS).beat_position;
        assert_eq!(frozen, c.snapshot(2_000 * MS).beat_position);
    }

    #[test]
    fn tap_tempo() {
        let mut t = TapTempo::default();
        let mut r = None;
        for i in 0..6 {
            let jitter = if i % 2 == 0 { 3 * MS } else { -3 * MS };
            r = t.tap(i * 500 * MS + jitter);
        }
        assert!((r.unwrap() - 120.0).abs() < 1.5);
        assert!(t.tap(10_000 * MS).is_none(), "pause resets");
    }
}
