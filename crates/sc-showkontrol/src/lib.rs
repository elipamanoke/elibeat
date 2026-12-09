//! # sc-showkontrol – ShowKontrol / TCNet input
//!
//! ShowKontrol (TC Supply) distributes DJ deck state over **TCNet**, its
//! published network protocol (spec: TC Supply, "TCNet Link Specification",
//! <https://www.tc-supply.com/_files/ugd/b1c714_0b351a4099c14e738f0cd7fcea623265.pdf>).
//! SYNC CORE joins the TCNet network as a passive *slave* node (feature
//! `tcnet`, using the `tcnet` crate) and reads the per-layer state that
//! ShowKontrol / Bridge publishes: play state, BPM, beat number, beat marker
//! (position in bar), sync master and on-air flags.
//!
//! TCNet carries no explicit beat timestamp. [`LayerTracker`] therefore
//! reconstructs the beat line from the times at which the beat counter
//! changes: the first observation of each beat is ≥ the true beat time, so a
//! lower-envelope fit (minimum residual over the last 16 beats) estimates the
//! beat phase. Accuracy is bounded by the TCNet packet cadence (Metrics
//! ≈ 50 ms, Time ≈ 20 ms in the `tcnet` crate's documentation) and improves
//! over the first beats after a start.
//!
//! The mapping logic is independent of the network and fully unit tested;
//! the live listener is only built with `--features tcnet`.

use sc_types::{MonoNs, MusicalEvent, SourceKind, SourceObservation};
use serde::Serialize;
use std::collections::VecDeque;

/// Network-independent view of one TCNet layer.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct LayerInput {
    /// 0-based layer index in TCNet order (L1, L2, L3, L4, LA, LB, LM, LC).
    pub layer: u8,
    pub playing: bool,
    pub bpm: f64,
    /// Beat counter within the track.
    pub beat_number: u32,
    /// Position in bar, 1…4 (0 = unknown).
    pub beat_marker: u8,
    pub sync_master: bool,
    pub on_air: bool,
    pub track_id: u32,
}

pub const LAYER_NAMES: [&str; 8] = ["L1", "L2", "L3", "L4", "LA", "LB", "LM", "LC"];
/// Index of the TCNet "master" layer (LM).
pub const LAYER_MASTER: u8 = 6;

/// Reconstructs a beat line for one layer.
#[derive(Debug, Default)]
pub struct LayerTracker {
    last: Option<LayerInput>,
    /// (beat counter, first time seen) for recent beats.
    seen: VecDeque<(u32, MonoNs)>,
}

impl LayerTracker {
    /// Feed the layer state observed at `now`. Returns the estimated time of the
    /// layer's current beat (`beat_number`) when a new beat was observed.
    pub fn update(&mut self, l: &LayerInput, now: MonoNs) -> Option<MonoNs> {
        let prev = self.last.replace(l.clone());
        if !l.playing || l.bpm < 20.0 {
            self.seen.clear();
            return None;
        }
        let new_beat = prev
            .as_ref()
            .is_none_or(|p| p.beat_number != l.beat_number || !p.playing);
        if !new_beat {
            return None;
        }
        // Discontinuity (seek, loop, new track): restart the fit.
        if let Some(&(b, _)) = self.seen.back()
            && (l.beat_number < b || l.beat_number > b + 8)
        {
            self.seen.clear();
        }
        self.seen.push_back((l.beat_number, now));
        while self.seen.len() > 16 {
            self.seen.pop_front();
        }
        let period = 60e9 / l.bpm;
        // Lower envelope: anchor = min over k of (t_k − (b_k − b_now)·P).
        let b_now = l.beat_number as f64;
        let est = self
            .seen
            .iter()
            .map(|&(b, t)| t as f64 - (b as f64 - b_now) * period)
            .fold(f64::INFINITY, f64::min);
        Some(est as MonoNs)
    }

    pub fn beats_tracked(&self) -> usize {
        self.seen.len()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ShowKontrolConfig {
    /// Network latency to subtract, ms.
    pub latency_ms: f64,
    /// Prefer the dedicated master layer (LM) over the layer flagged as sync master.
    pub prefer_master_layer: bool,
    /// Fixed layer (0-based) instead of automatic selection.
    pub fixed_layer: Option<u8>,
}

impl Default for ShowKontrolConfig {
    fn default() -> Self {
        Self {
            latency_ms: 2.0,
            prefer_master_layer: false,
            fixed_layer: None,
        }
    }
}

/// Converts TCNet layer snapshots into clock observations and events.
#[derive(Debug)]
pub struct TcnetMapper {
    pub cfg: ShowKontrolConfig,
    trackers: [LayerTracker; 8],
    prev: [Option<LayerInput>; 8],
    master: Option<u8>,
}

impl TcnetMapper {
    pub fn new(cfg: ShowKontrolConfig) -> Self {
        Self {
            cfg,
            trackers: Default::default(),
            prev: Default::default(),
            master: None,
        }
    }

    pub fn master_layer(&self) -> Option<u8> {
        self.master
    }

    fn select_master(&self, layers: &[LayerInput]) -> Option<u8> {
        if let Some(f) = self.cfg.fixed_layer {
            return layers
                .iter()
                .find(|l| l.layer == f && l.playing)
                .map(|l| l.layer);
        }
        let lm = layers.iter().find(|l| l.layer == LAYER_MASTER && l.playing);
        let flagged = layers
            .iter()
            .find(|l| l.sync_master && l.playing && l.layer < 6);
        let on_air = layers.iter().find(|l| l.playing && l.on_air && l.layer < 6);
        let any = layers.iter().find(|l| l.playing && l.layer < 6);
        let order = if self.cfg.prefer_master_layer {
            [lm, flagged, on_air, any]
        } else {
            [flagged, lm, on_air, any]
        };
        order.into_iter().flatten().next().map(|l| l.layer)
    }

    /// Process one poll of all layers. Appends observations for the master
    /// layer (one per new beat) and musical events.
    pub fn update(
        &mut self,
        layers: &[LayerInput],
        now: MonoNs,
        obs: &mut Vec<SourceObservation>,
        events: &mut Vec<MusicalEvent>,
    ) {
        let latency = (self.cfg.latency_ms * 1e6) as MonoNs;
        let master = self.select_master(layers);
        if master != self.master {
            if let Some(m) = master {
                events.push(MusicalEvent::MasterPlayerChanged { player: m + 1 });
            }
            self.master = master;
        }
        for l in layers {
            let i = (l.layer as usize).min(7);
            let beat_t = self.trackers[i].update(l, now);
            if let Some(p) = &self.prev[i] {
                if l.playing && !p.playing {
                    events.push(MusicalEvent::PlayerStarted {
                        player: l.layer + 1,
                    });
                } else if !l.playing && p.playing {
                    events.push(MusicalEvent::PlayerStopped {
                        player: l.layer + 1,
                    });
                }
                if l.track_id != p.track_id && l.track_id != 0 {
                    events.push(MusicalEvent::TrackChanged {
                        player: l.layer + 1,
                        track_id: l.track_id,
                    });
                }
            }
            if Some(l.layer) == master
                && let Some(t) = beat_t
            {
                let n = self.trackers[i].beats_tracked();
                obs.push(SourceObservation {
                    source: SourceKind::ShowKontrol,
                    channel: l.layer,
                    observed_at_ns: now,
                    beat_time_ns: t - latency,
                    beat_in_bar: (1..=4).contains(&l.beat_marker).then(|| l.beat_marker - 1),
                    beats_per_bar: 4,
                    bpm: l.bpm,
                    // Confidence grows as the envelope fit collects beats.
                    confidence: (0.5 + 0.05 * n as f32).min(0.9),
                    playing: true,
                });
            }
            self.prev[i] = Some(l.clone());
        }
    }
}

#[cfg(feature = "tcnet")]
pub mod live;

#[cfg(test)]
mod tests {
    use super::*;

    /// Simulated ShowKontrol: beat counter sampled at a 50 ms packet cadence with jitter.
    #[test]
    fn envelope_fit_recovers_beat_phase() {
        let mut m = TcnetMapper::new(ShowKontrolConfig {
            latency_ms: 0.0,
            ..Default::default()
        });
        let bpm = 126.0;
        let period = 60e9 / bpm;
        let t0: MonoNs = 10_000_000_000;
        let mut rng = 12345u64;
        let mut errs = Vec::new();
        let mut t = t0;
        let (mut obs, mut ev) = (Vec::new(), Vec::new());
        while t < t0 + 20_000_000_000 {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            let jitter = (rng % 8_000_000) as MonoNs;
            let pos = (t - t0) as f64 / period;
            let beat = pos.floor() as u32;
            let l = LayerInput {
                layer: 0,
                playing: true,
                bpm,
                beat_number: beat,
                beat_marker: (beat % 4 + 1) as u8,
                sync_master: true,
                on_air: true,
                track_id: 7,
            };
            obs.clear();
            m.update(&[l], t + jitter, &mut obs, &mut ev);
            for o in &obs {
                let ideal = t0 + (beat as f64 * period) as MonoNs;
                if beat > 8 {
                    errs.push((o.beat_time_ns - ideal) as f64 / 1e6);
                }
                assert_eq!(o.beat_in_bar, Some((beat % 4) as u8));
            }
            t += 50_000_000;
        }
        let max = errs.iter().fold(0.0f64, |a, &e| a.max(e.abs()));
        let mean = errs.iter().sum::<f64>() / errs.len() as f64;
        println!(
            "TCNet envelope fit: mean {mean:.2} ms, max |err| {max:.2} ms over {} beats",
            errs.len()
        );
        // Raw first-seen error is up to 50 ms; the envelope converges to a few ms.
        assert!(max < 12.0, "max {max}");
        assert!(
            ev.iter()
                .any(|e| matches!(e, MusicalEvent::MasterPlayerChanged { player: 1 }))
        );
    }

    #[test]
    fn master_selection_and_events() {
        let mut m = TcnetMapper::new(ShowKontrolConfig::default());
        let (mut obs, mut ev) = (Vec::new(), Vec::new());
        let a = LayerInput {
            layer: 0,
            playing: true,
            bpm: 128.0,
            beat_number: 1,
            beat_marker: 1,
            sync_master: false,
            on_air: true,
            track_id: 1,
        };
        let b = LayerInput {
            layer: 1,
            playing: false,
            bpm: 128.0,
            beat_number: 1,
            beat_marker: 1,
            sync_master: true,
            on_air: false,
            track_id: 2,
        };
        m.update(&[a.clone(), b.clone()], 0, &mut obs, &mut ev);
        assert_eq!(m.master_layer(), Some(0));
        let b2 = LayerInput {
            playing: true,
            beat_number: 2,
            ..b.clone()
        };
        m.update(&[a.clone(), b2.clone()], 10, &mut obs, &mut ev);
        assert_eq!(
            m.master_layer(),
            Some(1),
            "sync-master flag wins once playing"
        );
        assert!(ev.contains(&MusicalEvent::PlayerStarted { player: 2 }));
        let a2 = LayerInput {
            track_id: 9,
            playing: false,
            ..a
        };
        m.update(&[a2, b2], 20, &mut obs, &mut ev);
        assert!(ev.contains(&MusicalEvent::PlayerStopped { player: 1 }));
        assert!(ev.contains(&MusicalEvent::TrackChanged {
            player: 1,
            track_id: 9
        }));
    }
}
