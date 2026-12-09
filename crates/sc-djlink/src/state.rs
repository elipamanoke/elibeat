//! Player tracking, master selection and conversion to clock observations.

use crate::packets::{Beat, CdjStatus, Packet};
use sc_types::{MonoNs, MusicalEvent, SourceKind, SourceObservation, TimedEvent};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::net::IpAddr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", content = "player", rename_all = "snake_case")]
pub enum MasterMode {
    /// Follow the tempo master (status packets) or, in passive mode, the
    /// player that has been playing continuously the longest.
    Auto,
    /// Always follow this player number.
    Player(u8),
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlayerState {
    pub device: u8,
    pub name: String,
    pub ip: Option<IpAddr>,
    pub last_seen_ns: MonoNs,
    pub last_beat_ns: Option<MonoNs>,
    pub track_bpm: f64,
    pub pitch: f64,
    pub effective_bpm: f64,
    pub beat_in_bar: u8,
    /// Derived from beat packets (passive) or status flags (announce mode).
    pub playing: bool,
    /// Start of the current continuous run of beats.
    pub run_start_ns: Option<MonoNs>,
    pub beats_received: u64,
    /// From status packets (None in passive mode).
    pub is_master: Option<bool>,
    pub on_air: Option<bool>,
    pub track_id: Option<u32>,
    /// Player whose media the track was loaded from (status 0x28).
    pub track_device: u8,
    /// Slot on that player: 1 CD, 2 SD, 3 USB, 4 rekordbox collection.
    pub track_slot: u8,
    pub track_type: u8,
    pub beat_number: Option<u32>,
    /// Best estimate of the current beat within the track (from 1): the
    /// status beat number, advanced by one on every beat packet in between.
    pub track_beat: Option<u32>,
    /// Receive time of the beat packet that advanced `track_beat` (None if
    /// it was last set from a status packet).
    pub track_beat_at_ns: Option<MonoNs>,
    pub synced: Option<bool>,
    /// Receive time of the last status packet.
    pub last_status_ns: Option<MonoNs>,
    pub has_status: bool,
}

impl PlayerState {
    fn new(device: u8, name: &str, now: MonoNs) -> Self {
        Self {
            device,
            name: name.to_string(),
            ip: None,
            last_seen_ns: now,
            last_beat_ns: None,
            track_bpm: 0.0,
            pitch: 1.0,
            effective_bpm: 0.0,
            beat_in_bar: 0,
            playing: false,
            run_start_ns: None,
            beats_received: 0,
            is_master: None,
            on_air: None,
            track_id: None,
            track_device: 0,
            track_slot: 0,
            track_type: 0,
            beat_number: None,
            track_beat: None,
            track_beat_at_ns: None,
            synced: None,
            last_status_ns: None,
            has_status: false,
        }
    }
    fn beat_period_ns(&self) -> f64 {
        if self.effective_bpm > 0.0 {
            60e9 / self.effective_bpm
        } else {
            0.5e9
        }
    }
}

pub struct DjLinkState {
    pub players: BTreeMap<u8, PlayerState>,
    pub mode: MasterMode,
    pub master: Option<u8>,
    /// Constant network/processing latency subtracted from receive times.
    pub latency_ns: MonoNs,
    events: Vec<TimedEvent>,
    /// Devices numbers to ignore (our own virtual player in announce mode).
    pub ignore_device: Option<u8>,
}

impl DjLinkState {
    pub fn new(mode: MasterMode, latency_ms: f64) -> Self {
        Self {
            players: BTreeMap::new(),
            mode,
            master: None,
            latency_ns: (latency_ms * 1e6) as MonoNs,
            events: Vec::new(),
            ignore_device: None,
        }
    }

    pub fn drain_events(&mut self, out: &mut Vec<TimedEvent>) {
        out.append(&mut self.events);
    }

    /// Process one received packet; returns an observation if it was a beat
    /// of the current master player.
    pub fn handle(
        &mut self,
        recv_ns: MonoNs,
        src: Option<IpAddr>,
        p: &Packet,
    ) -> Option<SourceObservation> {
        match p {
            Packet::Beat(b) => self.on_beat(recv_ns, src, b),
            Packet::CdjStatus(s) => {
                self.on_status(recv_ns, src, s);
                None
            }
            Packet::KeepAlive(k) => {
                if Some(k.device) != self.ignore_device && (1..=16).contains(&k.device) {
                    let pl = self
                        .players
                        .entry(k.device)
                        .or_insert_with(|| PlayerState::new(k.device, &k.name, recv_ns));
                    pl.last_seen_ns = recv_ns;
                    pl.ip = Some(IpAddr::V4(k.ip));
                    pl.name = k.name.clone();
                }
                None
            }
            Packet::Other { .. } => None,
        }
    }

    fn on_beat(&mut self, now: MonoNs, src: Option<IpAddr>, b: &Beat) -> Option<SourceObservation> {
        if Some(b.device) == self.ignore_device {
            return None;
        }
        let pl = self
            .players
            .entry(b.device)
            .or_insert_with(|| PlayerState::new(b.device, &b.name, now));
        // Drop duplicates (same beat received on two interfaces / retransmits).
        if let Some(last) = pl.last_beat_ns
            && ((now - last) as f64) < 0.3 * pl.beat_period_ns()
        {
            return None;
        }
        pl.last_seen_ns = now;
        if src.is_some() {
            pl.ip = src;
        }
        pl.name = b.name.clone();
        pl.track_bpm = b.track_bpm();
        pl.pitch = b.pitch();
        pl.effective_bpm = b.effective_bpm();
        pl.beat_in_bar = b.beat_in_bar;
        pl.beats_received += 1;
        pl.last_beat_ns = Some(now);
        if let Some(b) = pl.track_beat {
            pl.track_beat = Some(b + 1);
            pl.track_beat_at_ns = Some(now);
        }
        if !pl.has_status && !pl.playing {
            pl.playing = true;
            pl.run_start_ns = Some(now);
            self.events.push(TimedEvent {
                at_ns: now,
                event: MusicalEvent::PlayerStarted { player: b.device },
            });
        } else if pl.run_start_ns.is_none() {
            pl.run_start_ns = Some(now);
        }
        let bpm = pl.effective_bpm;
        self.select_master(now);
        if self.master != Some(b.device) {
            return None;
        }
        Some(SourceObservation {
            source: SourceKind::DjLink,
            channel: b.device,
            observed_at_ns: now,
            beat_time_ns: now - self.latency_ns,
            beat_in_bar: Some(b.beat_in_bar - 1),
            beats_per_bar: 4,
            bpm,
            confidence: 0.95,
            playing: true,
        })
    }

    fn on_status(&mut self, now: MonoNs, src: Option<IpAddr>, s: &CdjStatus) {
        if Some(s.device) == self.ignore_device {
            return;
        }
        let pl = self
            .players
            .entry(s.device)
            .or_insert_with(|| PlayerState::new(s.device, &s.name, now));
        pl.last_seen_ns = now;
        if src.is_some() {
            pl.ip = src;
        }
        pl.has_status = true;
        let was_playing = pl.playing;
        pl.playing = s.is_playing();
        pl.is_master = Some(s.is_master());
        pl.on_air = Some(s.is_on_air());
        pl.synced = Some(s.is_synced());
        pl.beat_number = s.beat_number;
        // A status packet sent just before a beat packet can arrive after it
        // and report the previous beat: keep the estimate in that case.
        let lagging = match (s.beat_number, pl.track_beat, pl.track_beat_at_ns) {
            (Some(st), Some(est), Some(at)) => {
                st + 1 == est && ((now - at) as f64) < 0.5 * pl.beat_period_ns()
            }
            _ => false,
        };
        if !lagging {
            if pl.track_beat != s.beat_number {
                pl.track_beat_at_ns = None;
            }
            pl.track_beat = s.beat_number;
        }
        pl.last_status_ns = Some(now);
        if let Some(bpm) = s.bpm_raw {
            pl.track_bpm = bpm as f64 / 100.0;
        }
        if let Some(p) = s.pitch() {
            pl.pitch = p;
        }
        if s.bpm_raw.is_some() {
            pl.effective_bpm = pl.track_bpm * pl.pitch;
        }
        let new_track = (s.track_id != 0).then_some(s.track_id);
        let source_changed = pl.track_device != s.track_device || pl.track_slot != s.track_slot;
        pl.track_device = s.track_device;
        pl.track_slot = s.track_slot;
        pl.track_type = s.track_type;
        if new_track.is_none() {
            pl.track_id = None;
        } else if pl.track_id != new_track || source_changed {
            pl.track_id = new_track;
            self.events.push(TimedEvent {
                at_ns: now,
                event: MusicalEvent::TrackChanged {
                    player: s.device,
                    track_id: s.track_id,
                },
            });
        }
        let dev = s.device;
        if was_playing != pl.playing {
            if pl.playing {
                pl.run_start_ns = Some(now);
                self.events.push(TimedEvent {
                    at_ns: now,
                    event: MusicalEvent::PlayerStarted { player: dev },
                });
            } else {
                pl.run_start_ns = None;
                pl.last_beat_ns = None;
                self.events.push(TimedEvent {
                    at_ns: now,
                    event: MusicalEvent::PlayerStopped { player: dev },
                });
            }
        }
        self.select_master(now);
    }

    /// Periodic maintenance: in passive mode a player that stopped sending
    /// beats for 2.5 beat periods (+200 ms) is considered stopped.
    pub fn tick(&mut self, now: MonoNs) {
        let mut stopped = Vec::new();
        for pl in self.players.values_mut() {
            if !pl.has_status
                && pl.playing
                && let Some(lb) = pl.last_beat_ns
                && (now - lb) as f64 > 2.5 * pl.beat_period_ns() + 200e6
            {
                pl.playing = false;
                pl.run_start_ns = None;
                pl.last_beat_ns = None;
                stopped.push(pl.device);
            }
        }
        for d in stopped {
            self.events.push(TimedEvent {
                at_ns: now,
                event: MusicalEvent::PlayerStopped { player: d },
            });
        }
        self.players
            .retain(|_, p| now - p.last_seen_ns < 30_000_000_000);
        self.select_master(now);
    }

    fn select_master(&mut self, now: MonoNs) {
        let new = match self.mode {
            MasterMode::Player(p) => self.players.get(&p).filter(|p| p.playing).map(|p| p.device),
            MasterMode::Auto => {
                let flagged = self
                    .players
                    .values()
                    .find(|p| p.playing && p.is_master == Some(true))
                    .map(|p| p.device);
                flagged.or_else(|| {
                    // keep the current master while it plays (no flapping mid-mix)
                    if let Some(m) = self.master
                        && self.players.get(&m).is_some_and(|p| p.playing)
                    {
                        return Some(m);
                    }
                    self.players
                        .values()
                        .filter(|p| p.playing)
                        .min_by_key(|p| p.run_start_ns.unwrap_or(MonoNs::MAX))
                        .map(|p| p.device)
                })
            }
        };
        if new != self.master {
            self.master = new;
            if let Some(p) = new {
                self.events.push(TimedEvent {
                    at_ns: now,
                    event: MusicalEvent::MasterPlayerChanged { player: p },
                });
            }
        }
    }

    pub fn set_mode(&mut self, mode: MasterMode, now: MonoNs) {
        self.mode = mode;
        self.select_master(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packets::{build_beat, build_status, parse};
    const MS: i64 = 1_000_000;

    fn beat(dev: u8, bpm: f64, bb: u8) -> Packet {
        parse(&build_beat(dev, "CDJ", bpm, 1.0, bb)).unwrap()
    }

    #[test]
    fn passive_master_is_longest_running_player() {
        let mut s = DjLinkState::new(MasterMode::Auto, 0.0);
        let o = s.handle(0, None, &beat(1, 128.0, 1));
        assert!(o.is_some(), "first playing player becomes master");
        assert!(
            s.handle(100 * MS, None, &beat(2, 128.0, 3)).is_none(),
            "second player is not master"
        );
        let o = s.handle(469 * MS, None, &beat(1, 128.0, 2)).unwrap();
        assert_eq!(o.beat_in_bar, Some(1));
        // Player 1 stops: after 2.5 beats + 200 ms player 2 takes over.
        for k in 0..6 {
            s.handle(
                (569 + k * 469) * MS,
                None,
                &beat(2, 128.0, ((k + 3) % 4 + 1) as u8),
            );
            s.tick((569 + k * 469) * MS + 1);
        }
        assert_eq!(s.master, Some(2));
        let mut ev = Vec::new();
        s.drain_events(&mut ev);
        assert!(
            ev.iter()
                .any(|e| e.event == MusicalEvent::PlayerStopped { player: 1 })
        );
        assert!(
            ev.iter()
                .any(|e| e.event == MusicalEvent::MasterPlayerChanged { player: 2 })
        );
    }

    #[test]
    fn status_master_flag_wins_and_pitch_applies() {
        let mut s = DjLinkState::new(MasterMode::Auto, 2.0);
        s.handle(0, None, &beat(1, 120.0, 1));
        s.handle(
            0,
            None,
            &parse(&build_status(3, "CDJ", true, true, 5, 125.0, 1, 1)).unwrap(),
        );
        assert_eq!(s.master, Some(3));
        let o = s
            .handle(
                10 * MS,
                None,
                &parse(&build_beat(3, "CDJ", 125.0, 1.04, 4)).unwrap(),
            )
            .unwrap();
        assert!((o.bpm - 130.0).abs() < 1e-3);
        assert_eq!(o.beat_time_ns, 8 * MS, "latency compensation");
        assert_eq!(o.beat_in_bar, Some(3));
    }

    #[test]
    fn fixed_player_and_duplicates() {
        let mut s = DjLinkState::new(MasterMode::Player(2), 0.0);
        assert!(s.handle(0, None, &beat(1, 128.0, 1)).is_none());
        assert!(s.handle(0, None, &beat(2, 128.0, 1)).is_some());
        assert!(
            s.handle(5 * MS, None, &beat(2, 128.0, 1)).is_none(),
            "duplicate dropped"
        );
    }

    #[test]
    fn track_beat_estimate_follows_beats_and_tolerates_lagging_status() {
        use crate::packets::{build_status, parse};
        let mut st = DjLinkState::new(MasterMode::Auto, 0.0);
        let ms = 1_000_000i64;
        let status = |b: u32| parse(&build_status(2, "CDJ", true, true, 9, 120.0, b, 1)).unwrap();
        st.handle(0, None, &status(10));
        assert_eq!(st.players[&2].track_beat, Some(10));
        st.handle(500 * ms, None, &beat(2, 120.0, 3));
        assert_eq!(st.players[&2].track_beat, Some(11));
        assert_eq!(st.players[&2].track_beat_at_ns, Some(500 * ms));
        // status sent before the beat arrives late: keep 11
        st.handle(520 * ms, None, &status(10));
        assert_eq!(st.players[&2].track_beat, Some(11));
        // status agrees
        st.handle(600 * ms, None, &status(11));
        assert_eq!(st.players[&2].track_beat, Some(11));
        // jump (hot cue) is taken over immediately
        st.handle(700 * ms, None, &status(200));
        assert_eq!(st.players[&2].track_beat, Some(200));
        assert_eq!(st.players[&2].track_beat_at_ns, None);
    }
}
