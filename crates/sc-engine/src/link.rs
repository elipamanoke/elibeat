//! Ableton Link (official SDK through `rusty_link` / `abl_link`, GPL-2.0-or-later).
//!
//! Two directions, both optional:
//! * **source** – when the session has other peers, its tempo and beat grid are
//!   fed to the sync engine as [`SourceKind::AbletonLink`] observations (the
//!   arbitration decides whether it drives the master clock).
//! * **lead** – while the master clock is locked to a *real* source (DJ Link,
//!   ShowKontrol, audio, MIDI clock, MTC) the session tempo follows the master
//!   and its bar phase (quantum) is aligned to the master's bar. Manual tempo
//!   never leads, so enabling Link never overrides an existing session with a
//!   default tempo (Link test plan TEMPO-2 / TEMPO-5).
//!
//! UI wording follows the Ableton Link integration guidelines shipped with the
//! SDK: the name is always "Ableton Link", its state "Enabled" / "Disabled".

use sc_types::{ClockSnapshot, MonoNs, SourceKind, SourceObservation, SyncStatus};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LinkSettings {
    pub enabled: bool,
    /// Beats per Link quantum (bar length used for phase alignment).
    pub quantum: f64,
    /// Push the master tempo and bar phase into the session (see module docs).
    pub lead: bool,
    /// Share start/stop with peers that enable it too.
    pub start_stop_sync: bool,
    /// Lead offset (ms): positive = the session's beats are placed later than
    /// the master clock's (compensate a slow receiver chain).
    pub lead_offset_ms: f64,
}

impl Default for LinkSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            quantum: 4.0,
            lead: true,
            start_stop_sync: false,
            lead_offset_ms: 0.0,
        }
    }
}

impl LinkSettings {
    pub fn validate(&self) -> Result<(), String> {
        if !(1.0..=16.0).contains(&self.quantum) || self.quantum.fract() != 0.0 {
            return Err(format!(
                "Ableton Link quantum must be a whole number 1…16, got {}",
                self.quantum
            ));
        }
        if !(-500.0..=500.0).contains(&self.lead_offset_ms) {
            return Err("Ableton Link lead offset must be within ±500 ms".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct LinkView {
    pub available: bool,
    pub enabled: bool,
    pub peers: u64,
    pub tempo: f64,
    /// Beat position inside the quantum (0 … quantum).
    pub phase: f64,
    pub playing: bool,
    pub leading: bool,
    /// Phase corrections pushed into the session since start.
    pub corrections: u64,
}

/// Signed shortest distance `target - current` on a circle of length `quantum`.
pub fn wrap_diff(target: f64, current: f64, quantum: f64) -> f64 {
    let d = (target - current).rem_euclid(quantum);
    if d >= quantum / 2.0 { d - quantum } else { d }
}

/// Fold a Link tempo (20…999 BPM) into the master clock's range by powers of
/// two. Returns `(tempo, factor)` with `tempo = link_tempo / factor`; beats of
/// the folded grid are every `factor`-th Link beat (Link test plan TEMPO-4).
pub fn fold_tempo(bpm: f64, lo: f64, hi: f64) -> (f64, f64) {
    let mut f = 1.0;
    let mut t = bpm;
    while t > hi && f < 64.0 {
        t /= 2.0;
        f *= 2.0;
    }
    while t < lo && f > 1.0 / 64.0 {
        t *= 2.0;
        f /= 2.0;
    }
    (t, f)
}

/// Master bar position (beats inside the bar, 0 … beats_per_bar) at `t`.
fn master_bar_pos(s: &ClockSnapshot, t: MonoNs) -> f64 {
    let beat = s.beat_position + (t - s.at_ns) as f64 * s.bpm / 60e9;
    let bpb = s.beats_per_bar.max(1) as f64;
    let first_of_bar = s.beat_position - (s.beat_in_bar as f64 + s.beat_phase);
    (beat - first_of_bar).rem_euclid(bpb)
}

/// Whether the master clock may lead the session right now.
pub fn may_lead(s: &ClockSnapshot) -> bool {
    matches!(s.status, SyncStatus::Locked)
        && !matches!(
            s.active_source,
            None | Some(SourceKind::Manual) | Some(SourceKind::AbletonLink)
        )
        && s.bpm > 1.0
}

const SAMPLE_EVERY_NS: MonoNs = 10_000_000;
const MIN_CORRECTION_GAP_NS: MonoNs = 250_000_000;
/// Phase error tolerated before the session is re-aligned (ms).
const PHASE_TOLERANCE_MS: f64 = 1.5;
/// Folding range for observations; matches the analyser's useful range.
const FOLD_LO: f64 = 40.0;
const FOLD_HI: f64 = 300.0;

pub struct LinkHub {
    settings: LinkSettings,
    #[cfg(feature = "link")]
    link: Option<rusty_link::AblLink>,
    #[cfg(feature = "link")]
    state: rusty_link::SessionState,
    last_sample: MonoNs,
    last_correction: Option<MonoNs>,
    view: LinkView,
}

impl LinkHub {
    pub fn new(settings: LinkSettings) -> Self {
        let mut h = Self {
            settings: LinkSettings::default(),
            #[cfg(feature = "link")]
            link: None,
            #[cfg(feature = "link")]
            state: rusty_link::SessionState::new(),
            last_sample: 0,
            last_correction: None,
            view: LinkView {
                available: cfg!(feature = "link"),
                ..Default::default()
            },
        };
        h.set(settings);
        h
    }

    pub fn settings(&self) -> &LinkSettings {
        &self.settings
    }

    pub fn set(&mut self, s: LinkSettings) {
        #[cfg(feature = "link")]
        {
            if s.enabled && self.link.is_none() {
                // Initial tempo only matters if no session exists; it is replaced
                // by the master tempo as soon as we lead.
                self.link = Some(rusty_link::AblLink::new(120.0));
            }
            if let Some(l) = &self.link {
                l.enable_start_stop_sync(s.start_stop_sync);
                l.enable(s.enabled);
            }
        }
        self.view.enabled = s.enabled && self.view.available;
        self.settings = s;
    }

    pub fn view(&self) -> LinkView {
        self.view.clone()
    }

    /// Sample the session, emit an observation when there are peers, lead when allowed.
    #[cfg_attr(not(feature = "link"), allow(unused_variables))]
    pub fn tick(&mut self, now: MonoNs, snap: &ClockSnapshot, out: &mut Vec<SourceObservation>) {
        if !self.view.enabled || now - self.last_sample < SAMPLE_EVERY_NS {
            return;
        }
        self.last_sample = now;
        #[cfg(feature = "link")]
        self.tick_link(snap, out);
    }

    #[cfg(feature = "link")]
    fn tick_link(&mut self, snap: &ClockSnapshot, out: &mut Vec<SourceObservation>) {
        let Some(link) = &self.link else { return };
        let q = self.settings.quantum;
        // Pair the two monotonic clocks: Link micros ↔ process nanoseconds.
        let a = sc_time::now_ns();
        let link_us = link.clock_micros();
        let b = sc_time::now_ns();
        let mono_at = (a + b) / 2;
        let to_mono = |us: i64| mono_at + (us - link_us) * 1000;

        link.capture_app_session_state(&mut self.state);
        let peers = link.num_peers();
        let tempo = self.state.tempo();
        let beat = self.state.beat_at_time(link_us, q);
        self.view.peers = peers;
        self.view.tempo = tempo;
        self.view.phase = self.state.phase_at_time(link_us, q);
        self.view.playing = self.state.is_playing();

        let leading = self.settings.lead && may_lead(snap);
        self.view.leading = leading;
        if leading {
            let mut dirty = false;
            if (tempo - snap.bpm).abs() > 0.001 {
                self.state.set_tempo(snap.bpm, link_us);
                dirty = true;
            }
            let t_master = mono_at - (self.settings.lead_offset_ms * 1e6) as MonoNs;
            let target = master_bar_pos(snap, t_master) * q / snap.beats_per_bar.max(1) as f64;
            let cur = self.state.beat_at_time(link_us, q);
            let err = wrap_diff(target, cur.rem_euclid(q), q);
            let err_ms = err * 60_000.0 / snap.bpm;
            if err_ms.abs() > PHASE_TOLERANCE_MS
                && self
                    .last_correction
                    .is_none_or(|t| mono_at - t > MIN_CORRECTION_GAP_NS)
            {
                self.state.force_beat_at_time(cur + err, link_us, q);
                self.last_correction = Some(mono_at);
                self.view.corrections += 1;
                dirty = true;
            }
            if self.settings.start_stop_sync && !self.state.is_playing() {
                self.state.set_is_playing(true, link_us);
                dirty = true;
            }
            if dirty {
                link.commit_app_session_state(&self.state);
            }
        } else if peers > 0 {
            let (bpm, f) = fold_tempo(tempo, FOLD_LO, FOLD_HI);
            // Next folded beat: a Link beat index that is a multiple of `f` (f ≥ 1),
            // or any Link beat when the tempo was doubled (f < 1).
            let step = f.max(1.0);
            let next = (beat / step).floor() * step + step;
            let t_next = self.state.time_at_beat(next, q);
            let per_bar = (q / step).round().max(1.0);
            let beat_in_bar = ((next / step).rem_euclid(per_bar)) as u8;
            out.push(SourceObservation {
                source: SourceKind::AbletonLink,
                channel: 0,
                observed_at_ns: mono_at,
                beat_time_ns: to_mono(t_next),
                beat_in_bar: Some(beat_in_bar),
                beats_per_bar: per_bar as u8,
                bpm,
                confidence: 1.0,
                playing: !self.settings.start_stop_sync || self.state.is_playing(),
            });
        }
    }

    /// Run the lead logic once against a session state without a network
    /// session (tests): returns the session's bar position at `link_us`.
    #[cfg(all(test, feature = "link"))]
    fn lead_once(&mut self, snap: &ClockSnapshot) -> Option<(f64, f64)> {
        self.last_sample = 0;
        let mut out = Vec::new();
        self.tick_link(snap, &mut out);
        let link = self.link.as_ref()?;
        link.capture_app_session_state(&mut self.state);
        let us = link.clock_micros();
        Some((
            self.state.tempo(),
            self.state.beat_at_time(us, self.settings.quantum),
        ))
    }
}

impl Drop for LinkHub {
    fn drop(&mut self) {
        #[cfg(feature = "link")]
        if let Some(l) = &self.link {
            l.enable(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_and_fold() {
        assert!((wrap_diff(0.1, 3.9, 4.0) - 0.2).abs() < 1e-9);
        assert!((wrap_diff(3.9, 0.1, 4.0) + 0.2).abs() < 1e-9);
        assert_eq!(fold_tempo(999.0, 40.0, 300.0), (249.75, 4.0));
        assert_eq!(fold_tempo(20.0, 40.0, 300.0), (40.0, 0.5));
        assert_eq!(fold_tempo(128.0, 40.0, 300.0), (128.0, 1.0));
    }

    fn snap(bpm: f64, at: MonoNs, beat_position: f64, src: SourceKind) -> ClockSnapshot {
        let mut s = ClockSnapshot::idle(at);
        s.bpm = bpm;
        s.beat_position = beat_position;
        s.beats_per_bar = 4;
        s.beat_in_bar = (beat_position.floor() as i64).rem_euclid(4) as u8;
        s.beat_phase = beat_position.fract();
        s.status = SyncStatus::Locked;
        s.active_source = Some(src);
        s
    }

    #[test]
    fn lead_rules() {
        let at = 1_000_000_000;
        assert!(may_lead(&snap(128.0, at, 0.0, SourceKind::DjLink)));
        assert!(!may_lead(&snap(128.0, at, 0.0, SourceKind::Manual)));
        assert!(!may_lead(&snap(128.0, at, 0.0, SourceKind::AbletonLink)));
        let mut s = snap(128.0, at, 0.0, SourceKind::Audio);
        s.status = SyncStatus::Freewheel;
        assert!(!may_lead(&s));
        assert!(LinkSettings::default().validate().is_ok());
        assert!(
            LinkSettings {
                quantum: 2.5,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
    }

    #[test]
    fn master_bar_position() {
        // Beat 6.5 of the master = bar position 2.5 (beats_per_bar 4).
        let s = snap(120.0, 0, 6.5, SourceKind::DjLink);
        assert!((master_bar_pos(&s, 0) - 2.5).abs() < 1e-9);
        // 250 ms later at 120 BPM = half a beat further.
        assert!((master_bar_pos(&s, 250_000_000) - 3.0).abs() < 1e-9);
    }

    /// Lead against the real SDK (session with no peers): tempo and bar phase
    /// of the session follow the master clock.
    #[cfg(feature = "link")]
    #[test]
    fn leads_session_tempo_and_phase() {
        let mut hub = LinkHub::new(LinkSettings {
            enabled: true,
            ..Default::default()
        });
        let now = sc_time::now_ns();
        let s = snap(127.5, now, 4.0 * 10.0 + 1.25, SourceKind::DjLink);
        let (tempo, beat) = hub.lead_once(&s).expect("link instance");
        assert!((tempo - 127.5).abs() < 1e-6, "tempo {tempo}");
        let want = master_bar_pos(&s, sc_time::now_ns());
        let err_ms = wrap_diff(want, beat.rem_euclid(4.0), 4.0) * 60_000.0 / 127.5;
        assert!(err_ms.abs() < 2.0, "phase error {err_ms} ms");
        assert!(hub.view().leading);
        // A second pass inside the tolerance does not re-force the phase.
        let c = hub.view().corrections;
        hub.last_correction = None;
        hub.lead_once(&snap(127.5, s.at_ns, s.beat_position, SourceKind::DjLink));
        assert_eq!(hub.view().corrections, c);
    }

    /// Follow a second peer in the same process (needs multicast on the
    /// machine's network interfaces, as Link itself does).
    /// Ignored by default with the user's approval: neither the build sandbox
    /// nor the GitHub runners let the two instances discover each other.
    /// Run on a machine on a normal network:
    /// `cargo test -p sc-engine -- --ignored follows_a_peer`
    #[cfg(feature = "link")]
    #[test]
    #[ignore = "needs IP multicast between Link peers (not available in CI)"]
    fn follows_a_peer_session() {
        let other = rusty_link::AblLink::new(133.0);
        other.enable(true);
        let mut hub = LinkHub::new(LinkSettings {
            enabled: true,
            lead: false,
            ..Default::default()
        });
        let start = std::time::Instant::now();
        let mut out = Vec::new();
        while start.elapsed().as_secs() < 8 {
            hub.last_sample = 0;
            out.clear();
            hub.tick(sc_time::now_ns(), &ClockSnapshot::idle(0), &mut out);
            if !out.is_empty() && (out[0].bpm - 133.0).abs() < 1e-6 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert_eq!(hub.view().peers, 1, "peer not discovered");
        let o = out.first().expect("observation");
        assert!((o.bpm - 133.0).abs() < 1e-6, "bpm {}", o.bpm);
        // The predicted beat matches the other peer's own timeline.
        let mut st = rusty_link::SessionState::new();
        other.capture_app_session_state(&mut st);
        let us = other.clock_micros();
        let now = sc_time::now_ns();
        let beat_then = st.beat_at_time(us + (o.beat_time_ns - now) / 1000, 4.0);
        let dist = (beat_then - beat_then.round()).abs() * 60_000.0 / 133.0;
        assert!(dist < 1.0, "beat time off by {dist} ms");
        assert_eq!(
            o.beat_in_bar,
            Some((beat_then.round() as i64).rem_euclid(4) as u8)
        );
        other.enable(false);
    }
}
