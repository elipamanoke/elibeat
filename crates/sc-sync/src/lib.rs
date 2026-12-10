//! # sc-sync – source arbitration
//!
//! Every timing source (audio analysis, Pro DJ Link, ShowKontrol/TCNet, MIDI
//! clock, manual) pushes [`SourceObservation`]s into the [`SyncEngine`]. The
//! engine keeps per-source health, elects one **active** source, and forwards
//! only that source's observations to the [`MasterClock`].
//!
//! * **Priority** mode: the first healthy source in the user's priority list.
//! * **Auto** mode: highest `confidence × priority weight`, with hysteresis.
//! * **Fixed** mode: exactly one source; if it fails the clock free-wheels.
//!
//! A source is healthy when it is enabled, its last observation is younger
//! than its timeout, its confidence is above its minimum, and (optionally) it
//! reports "playing". Failing over away from an unhealthy source is immediate;
//! switching *up* to a better source requires it to stay healthy for
//! `switch_dwell_ms`, so a flapping source can't cause oscillation.
//!
//! Hand-over is jump-free by construction: the clock never adopts a source's
//! beat counter, only its phase, which is slewed (see `sc-clock`).

use sc_clock::{ClockConfig, ClockEvent, MasterClock};
use sc_types::{ClockSnapshot, MonoNs, MusicalEvent, SourceKind, SourceObservation, TimedEvent};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SourceSettings {
    pub enabled: bool,
    /// Observation age after which the source is considered lost.
    pub timeout_ms: f64,
    pub min_confidence: f32,
    /// Latency compensation added to the source's beat times (positive =
    /// the source reports beats too early, e.g. network/analysis latency).
    pub offset_ms: f64,
    /// Treat "not playing" (e.g. paused CDJ) as unhealthy.
    pub require_playing: bool,
}

impl Default for SourceSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            timeout_ms: 1500.0,
            min_confidence: 0.3,
            offset_ms: 0.0,
            require_playing: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", content = "source", rename_all = "snake_case")]
pub enum ArbitrationMode {
    Priority,
    Auto,
    Fixed(SourceKind),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncConfig {
    pub mode: ArbitrationMode,
    /// Highest priority first.
    pub priority: Vec<SourceKind>,
    pub sources: BTreeMap<SourceKind, SourceSettings>,
    pub switch_dwell_ms: f64,
    pub clock: ClockConfig,
}

impl Default for SyncConfig {
    fn default() -> Self {
        let mut sources = BTreeMap::new();
        for k in SourceKind::ALL {
            let mut s = SourceSettings::default();
            match k {
                // Audio beats arrive once per beat; allow a full bar of misses.
                SourceKind::Audio => {
                    s.timeout_ms = 2500.0;
                    s.min_confidence = 0.35;
                    s.require_playing = false;
                }
                SourceKind::DjLink | SourceKind::ShowKontrol => s.timeout_ms = 1200.0,
                SourceKind::MidiClock => s.timeout_ms = 500.0,
                // Session state is sampled every few ms; "playing" only exists
                // with start/stop sync, so it is not required.
                SourceKind::AbletonLink => {
                    s.timeout_ms = 1000.0;
                    s.require_playing = false;
                }
                _ => {}
            }
            sources.insert(k, s);
        }
        Self {
            mode: ArbitrationMode::Priority,
            priority: vec![
                SourceKind::DjLink,
                SourceKind::ShowKontrol,
                SourceKind::Audio,
                SourceKind::MidiClock,
                SourceKind::Mtc,
                SourceKind::AbletonLink,
                SourceKind::Manual,
            ],
            sources,
            switch_dwell_ms: 1000.0,
            clock: ClockConfig::default(),
        }
    }
}

impl SyncConfig {
    /// Configs saved by older versions do not know newer sources: insert them
    /// into the priority list just above `Manual` (or at the end) and give them
    /// default settings.
    pub fn add_missing_sources(&mut self) {
        let defaults = SyncConfig::default();
        for k in SourceKind::ALL {
            if !self.priority.contains(&k) {
                let at = self
                    .priority
                    .iter()
                    .position(|&p| p == SourceKind::Manual)
                    .unwrap_or(self.priority.len());
                self.priority.insert(at, k);
            }
            self.sources
                .entry(k)
                .or_insert_with(|| defaults.sources.get(&k).cloned().unwrap_or_default());
        }
    }
}

#[derive(Debug, Clone, Default)]
struct Slot {
    last: Option<SourceObservation>,
    healthy_since: Option<MonoNs>,
}

/// Health summary for the UI / device view.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SourceHealth {
    pub source: SourceKind,
    pub enabled: bool,
    pub healthy: bool,
    pub age_ms: Option<f64>,
    pub bpm: Option<f64>,
    pub confidence: f32,
    pub active: bool,
}

pub struct SyncEngine {
    cfg: SyncConfig,
    clock: MasterClock,
    slots: BTreeMap<SourceKind, Slot>,
    active: Option<SourceKind>,
    manual_bpm: Option<f64>,
    events: Vec<TimedEvent>,
    clock_events: Vec<ClockEvent>,
}

impl SyncEngine {
    pub fn new(mut cfg: SyncConfig) -> Self {
        cfg.add_missing_sources();
        Self {
            clock: MasterClock::new(cfg.clock.clone()),
            cfg,
            slots: BTreeMap::new(),
            active: None,
            manual_bpm: None,
            events: Vec::new(),
            clock_events: Vec::new(),
        }
    }

    pub fn config(&self) -> &SyncConfig {
        &self.cfg
    }
    pub fn set_config(&mut self, mut cfg: SyncConfig) {
        cfg.add_missing_sources();
        self.clock.set_config(cfg.clock.clone());
        self.cfg = cfg;
    }
    pub fn clock(&self) -> &MasterClock {
        &self.clock
    }
    pub fn clock_mut(&mut self) -> &mut MasterClock {
        &mut self.clock
    }
    pub fn active(&self) -> Option<SourceKind> {
        self.active
    }

    fn settings(&self, k: SourceKind) -> SourceSettings {
        self.cfg.sources.get(&k).cloned().unwrap_or_default()
    }

    pub fn is_healthy(&self, k: SourceKind, now: MonoNs) -> bool {
        let s = self.settings(k);
        if !s.enabled {
            return false;
        }
        if k == SourceKind::Manual {
            return self.manual_bpm.is_some();
        }
        let Some(o) = self.slots.get(&k).and_then(|sl| sl.last) else {
            return false;
        };
        let age = (now - o.observed_at_ns) as f64 / 1e6;
        age <= s.timeout_ms && o.confidence >= s.min_confidence && (o.playing || !s.require_playing)
    }

    /// Feed an observation. Applies the per-source latency offset.
    pub fn observe(&mut self, mut obs: SourceObservation, now: MonoNs) {
        let s = self.settings(obs.source);
        if !s.enabled {
            return;
        }
        obs.beat_time_ns += (s.offset_ms * 1e6) as MonoNs;
        let slot = self.slots.entry(obs.source).or_default();
        slot.last = Some(obs);
        if self.active.is_none() {
            self.elect(now);
        }
        if self.active == Some(obs.source) && obs.playing {
            self.clock.observe(&obs, now, &mut self.clock_events);
        }
    }

    /// Manual tempo source (typed BPM / tap). `None` disables it.
    pub fn set_manual_bpm(&mut self, bpm: Option<f64>, now: MonoNs) {
        self.manual_bpm = bpm;
        if self.active == Some(SourceKind::Manual)
            && let Some(b) = bpm
        {
            self.clock.set_tempo(now, b);
        }
        self.elect(now);
    }

    fn score(&self, k: SourceKind, rank: usize) -> f32 {
        let conf = if k == SourceKind::Manual {
            0.5
        } else {
            self.slots
                .get(&k)
                .and_then(|s| s.last)
                .map(|o| o.confidence)
                .unwrap_or(0.0)
        };
        conf * (1.0 - 0.12 * rank as f32)
    }

    /// Periodic housekeeping: health tracking and source election.
    pub fn tick(&mut self, now: MonoNs) {
        let kinds: Vec<SourceKind> = self.cfg.priority.clone();
        for k in kinds {
            let h = self.is_healthy(k, now);
            let slot = self.slots.entry(k).or_default();
            match (h, slot.healthy_since) {
                (true, None) => slot.healthy_since = Some(now),
                (false, Some(_)) => slot.healthy_since = None,
                _ => {}
            }
        }
        self.elect(now);
    }

    fn elect(&mut self, now: MonoNs) {
        let current_ok = self.active.is_some_and(|a| self.is_healthy(a, now));
        let dwell = (self.cfg.switch_dwell_ms * 1e6) as MonoNs;
        let stable = |e: &Self, k: SourceKind| {
            e.slots
                .get(&k)
                .and_then(|s| s.healthy_since)
                .is_some_and(|t| now - t >= dwell)
                || k == SourceKind::Manual
        };
        let candidate = match self.cfg.mode {
            ArbitrationMode::Fixed(k) => self.is_healthy(k, now).then_some(k),
            ArbitrationMode::Priority => {
                let mut c = None;
                for &k in &self.cfg.priority {
                    if Some(k) == self.active && current_ok {
                        c = Some(k);
                        break;
                    }
                    if self.is_healthy(k, now) && (!current_ok || stable(self, k)) {
                        c = Some(k);
                        break;
                    }
                }
                c
            }
            ArbitrationMode::Auto => {
                let mut best: Option<(SourceKind, f32)> = None;
                for (rank, &k) in self.cfg.priority.iter().enumerate() {
                    if !self.is_healthy(k, now) {
                        continue;
                    }
                    let mut sc = self.score(k, rank);
                    if Some(k) == self.active {
                        sc += 0.1; // hysteresis
                    } else if current_ok && !stable(self, k) {
                        continue;
                    }
                    if best.is_none_or(|(_, b)| sc > b) {
                        best = Some((k, sc));
                    }
                }
                best.map(|b| b.0)
            }
        };
        if candidate != self.active {
            let from = self.active;
            self.active = candidate;
            self.clock.set_active_source(candidate);
            if candidate == Some(SourceKind::Manual)
                && let Some(b) = self.manual_bpm
            {
                self.clock.set_tempo(now, b);
            }
            self.events.push(TimedEvent {
                at_ns: now,
                event: MusicalEvent::SourceChanged {
                    from,
                    to: candidate,
                },
            });
        }
    }

    pub fn snapshot(&mut self, now: MonoNs) -> ClockSnapshot {
        self.clock.snapshot(now)
    }

    /// Drain source-change events.
    pub fn drain_events(&mut self, out: &mut Vec<TimedEvent>) {
        out.append(&mut self.events);
    }
    pub fn drain_clock_events(&mut self, out: &mut Vec<ClockEvent>) {
        out.append(&mut self.clock_events);
    }

    pub fn health(&self, now: MonoNs) -> Vec<SourceHealth> {
        SourceKind::ALL
            .iter()
            .map(|&k| {
                let last = self.slots.get(&k).and_then(|s| s.last);
                SourceHealth {
                    source: k,
                    enabled: self.settings(k).enabled,
                    healthy: self.is_healthy(k, now),
                    age_ms: last.map(|o| (now - o.observed_at_ns) as f64 / 1e6),
                    bpm: if k == SourceKind::Manual {
                        self.manual_bpm
                    } else {
                        last.map(|o| o.bpm)
                    },
                    confidence: last.map(|o| o.confidence).unwrap_or(0.0),
                    active: self.active == Some(k),
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sc_types::SyncStatus;
    const MS: i64 = 1_000_000;

    fn o(
        source: SourceKind,
        beat_time: MonoNs,
        k: i64,
        bpm: f64,
        conf: f32,
        playing: bool,
    ) -> SourceObservation {
        SourceObservation {
            source,
            channel: 1,
            observed_at_ns: beat_time,
            beat_time_ns: beat_time,
            beat_in_bar: Some(k.rem_euclid(4) as u8),
            beats_per_bar: 4,
            bpm,
            confidence: conf,
            playing,
        }
    }

    /// Simulates a DJ-Link + audio scenario, sampling the clock every 1 ms.
    /// Returns (max per-ms beat step, min per-ms step, events).
    fn simulate(
        e: &mut SyncEngine,
        from_ms: i64,
        to_ms: i64,
        bpm: f64,
        djlink_until_ms: i64,
        audio_offset_ms: i64,
    ) -> (f64, f64) {
        let p = 60_000.0 / bpm; // ms per beat
        let mut prev: Option<f64> = None;
        let (mut maxs, mut mins) = (0.0f64, f64::MAX);
        for t_ms in from_ms..to_ms {
            let t = t_ms * MS;
            let k = (t_ms as f64 / p).floor() as i64;
            let on_beat = ((t_ms as f64) % p) < 1.0;
            if on_beat {
                let bt = (k as f64 * p * 1e6) as MonoNs;
                if t_ms < djlink_until_ms {
                    e.observe(o(SourceKind::DjLink, bt, k, bpm, 0.95, true), t);
                }
                // audio sees the same music, `audio_offset_ms` late, ±2 ms jitter
                let jitter = ((k * 7919) % 5 - 2) * MS;
                e.observe(
                    o(
                        SourceKind::Audio,
                        bt + audio_offset_ms * MS + jitter,
                        k,
                        bpm,
                        0.8,
                        true,
                    ),
                    t,
                );
            }
            if t_ms % 10 == 0 {
                e.tick(t);
            }
            let b = e.snapshot(t).beat_position;
            if let Some(pb) = prev {
                maxs = maxs.max(b - pb);
                mins = mins.min(b - pb);
            }
            prev = Some(b);
        }
        (maxs, mins)
    }

    #[test]
    fn failover_from_djlink_to_audio_is_jump_free() {
        let mut e = SyncEngine::new(SyncConfig::default());
        let (_, _) = simulate(&mut e, 0, 10_000, 128.0, 10_000, 15);
        assert_eq!(e.active(), Some(SourceKind::DjLink));
        let before = e.snapshot(10_000 * MS);
        // DJ Link disappears at t = 10 s; audio (15 ms late) must take over smoothly.
        let (maxs, mins) = simulate(&mut e, 10_000, 30_000, 128.0, 0, 15);
        assert_eq!(e.active(), Some(SourceKind::Audio));
        let after = e.snapshot(30_000 * MS);
        // beat counter continuity: 20 s at 128 BPM = 42.67 beats
        let advanced = after.beat_position - before.beat_position;
        assert!(
            (advanced - 20.0 * 128.0 / 60.0).abs() < 0.05,
            "advanced {advanced}"
        );
        // per-ms step bounded by nominal ± 4 % slew → no visible jump
        let nominal = 128.0 / 60_000.0;
        assert!(
            maxs <= nominal * 1.041 && mins >= nominal * 0.959,
            "steps {mins}..{maxs} vs {nominal}"
        );
        assert!(mins > 0.0, "monotonic");
        let mut ev = Vec::new();
        e.drain_events(&mut ev);
        assert!(ev.iter().any(|x| matches!(
            x.event,
            MusicalEvent::SourceChanged {
                to: Some(SourceKind::Audio),
                ..
            }
        )));
        assert_eq!(after.status, SyncStatus::Locked);
    }

    #[test]
    fn switches_back_up_only_after_dwell() {
        let mut e = SyncEngine::new(SyncConfig::default());
        simulate(&mut e, 0, 5_000, 124.0, 0, 0); // only audio
        assert_eq!(e.active(), Some(SourceKind::Audio));
        // DJ Link appears at 5 s; must not take over before 1 s of stable health.
        simulate(&mut e, 5_000, 5_700, 124.0, 10_000, 0);
        assert_eq!(e.active(), Some(SourceKind::Audio));
        simulate(&mut e, 5_700, 7_000, 124.0, 10_000, 0);
        assert_eq!(e.active(), Some(SourceKind::DjLink));
    }

    #[test]
    fn paused_player_is_not_a_source() {
        let mut e = SyncEngine::new(SyncConfig::default());
        e.observe(o(SourceKind::DjLink, 0, 0, 128.0, 0.9, false), 0);
        e.tick(MS);
        assert_eq!(e.active(), None);
    }

    #[test]
    fn manual_fallback_and_fixed_mode() {
        let mut e = SyncEngine::new(SyncConfig::default());
        e.set_manual_bpm(Some(126.0), 0);
        assert_eq!(e.active(), Some(SourceKind::Manual));
        assert!((e.snapshot(1000 * MS).bpm - 126.0).abs() < 1e-9);
        let cfg = SyncConfig {
            mode: ArbitrationMode::Fixed(SourceKind::Audio),
            ..SyncConfig::default()
        };
        e.set_config(cfg);
        e.tick(2000 * MS);
        assert_eq!(
            e.active(),
            None,
            "fixed source absent → free-wheel, no fallback"
        );
        assert_eq!(e.snapshot(3000 * MS).status, SyncStatus::Freewheel);
    }

    #[test]
    fn latency_offset_is_applied() {
        let mut cfg = SyncConfig::default();
        cfg.sources.get_mut(&SourceKind::Audio).unwrap().offset_ms = -20.0;
        let mut e = SyncEngine::new(cfg);
        // audio reports beats 20 ms late; with −20 ms offset the clock is on the true grid
        simulate(&mut e, 0, 8_000, 120.0, 0, 20);
        let s = e.snapshot(8_000 * MS);
        let ph = s.beat_phase.min(1.0 - s.beat_phase);
        assert!(ph < 0.01, "phase at true beat {}", s.beat_phase);
    }

    #[test]
    fn auto_mode_prefers_confident_source() {
        let cfg = SyncConfig {
            mode: ArbitrationMode::Auto,
            switch_dwell_ms: 0.0,
            ..SyncConfig::default()
        };
        let mut e = SyncEngine::new(cfg);
        simulate(&mut e, 0, 3_000, 128.0, 3_000, 0);
        assert_eq!(e.active(), Some(SourceKind::DjLink));
    }
}
