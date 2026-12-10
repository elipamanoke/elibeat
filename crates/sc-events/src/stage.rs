//! The stage show on the clock: energy from the music, frames out to DMX and OSC.
//!
//! [`EnergyFollower`] turns what the analyser already reports (section state
//! and kick onsets) into one value between 0 and 1. [`StageGenerator`] feeds
//! the master clock, the musical events and that energy into an
//! [`sc_stage::Player`] and sends the resulting frame: DMX to the universes the
//! lamps are on, one OSC value per video slice.
//!
//! The energy value is a heuristic, not a measurement, and is documented as
//! such: silence is 0, a break sits low, a groove sits high, and the kick
//! density of the last bar pushes it further. A fader can override it.

use crate::Scheduled;
use sc_output::{DmxRun, OscArg, OutMsg};
use sc_stage::{CueEvent, Frame, Player, SliceOsc, StageMap, StageShow, render_dmx, render_slices};
use sc_types::{ClockSnapshot, MonoNs, MusicalEvent, OnsetKind, SyncStatus};
use std::collections::{BTreeMap, VecDeque};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Silence,
    Break,
    Groove,
}

/// Energy between 0 and 1, from section state and kick density.
#[derive(Debug, Clone)]
pub struct EnergyFollower {
    /// Level of each section before kicks are counted.
    pub silence: f32,
    pub break_level: f32,
    pub groove: f32,
    /// How much a full kick on every beat adds on top.
    pub kick_weight: f32,
    /// Kicks are counted over this many beats.
    pub window_beats: f64,
    /// Time constants in beats: rising fast, falling slowly, so a single
    /// missed kick does not dim the room.
    pub attack_beats: f64,
    pub release_beats: f64,
    section: Section,
    kicks: VecDeque<f64>,
    value: f32,
    last: Option<f64>,
}

impl Default for EnergyFollower {
    fn default() -> Self {
        EnergyFollower {
            silence: 0.0,
            break_level: 0.3,
            groove: 0.7,
            kick_weight: 0.3,
            window_beats: 4.0,
            attack_beats: 0.5,
            release_beats: 4.0,
            section: Section::Groove,
            kicks: VecDeque::new(),
            value: 0.0,
            last: None,
        }
    }
}

impl EnergyFollower {
    pub fn value(&self) -> f32 {
        self.value
    }

    pub fn on_event(&mut self, ev: &MusicalEvent, beats: f64) {
        match ev {
            MusicalEvent::SilenceStart => self.section = Section::Silence,
            MusicalEvent::BreakStart => self.section = Section::Break,
            MusicalEvent::Drop | MusicalEvent::SilenceEnd => self.section = Section::Groove,
            MusicalEvent::Onset {
                kind: OnsetKind::Kick,
                ..
            } => {
                self.follow(beats);
                self.kicks.push_back(beats);
            }
            _ => {}
        }
    }

    /// The clock went back (a restart at beat 0 after a stop, a downbeat
    /// moved): move the counted kicks with it, so they keep their distance to
    /// now and leave the window when they should.
    fn follow(&mut self, beats: f64) {
        if let Some(l) = self.last
            && beats < l
        {
            let back = l - beats;
            for k in &mut self.kicks {
                *k -= back;
            }
            self.last = Some(beats);
        }
    }

    /// The target the value moves towards at `beats`.
    pub fn target(&mut self, beats: f64) -> f32 {
        while self
            .kicks
            .front()
            .is_some_and(|&k| k < beats - self.window_beats)
        {
            self.kicks.pop_front();
        }
        let base = match self.section {
            Section::Silence => return self.silence,
            Section::Break => self.break_level,
            Section::Groove => self.groove,
        };
        let density = (self.kicks.len() as f64 / self.window_beats.max(1.0)).min(1.0) as f32;
        (base + self.kick_weight * density).clamp(0.0, 1.0)
    }

    /// Move the value to `beats` and return it.
    pub fn update(&mut self, beats: f64) -> f32 {
        self.follow(beats);
        let target = self.target(beats);
        let dt = match self.last {
            Some(l) if beats > l => beats - l,
            Some(_) => 0.0,
            None => {
                self.last = Some(beats);
                self.value = target;
                return self.value;
            }
        };
        self.last = Some(beats);
        let tau = if target > self.value {
            self.attack_beats
        } else {
            self.release_beats
        };
        let k = 1.0 - (-dt / tau.max(1e-6)).exp();
        self.value += (target - self.value) * k as f32;
        self.value
    }
}

/// Where a stage show sends.
#[derive(Debug, Clone, Default)]
pub struct StageOutputs {
    /// Art-Net/sACN output name per universe the lamps are on. A universe
    /// with no output here is simply not sent.
    pub dmx: BTreeMap<u16, String>,
    /// OSC output and address template for the video slices.
    pub slices: Option<(String, SliceOsc)>,
    /// The largest latency compensation of the outputs above, ms. An output
    /// sends each message this much before its due time, so frames are
    /// computed for `now + latency_ms` and due then: every output, sending
    /// early by its own latency, delivers its frame on time, and none is
    /// handed a message that is already late.
    pub latency_ms: f64,
}

/// Plays a stage show on the master clock.
#[derive(Debug, Clone)]
pub struct StageGenerator {
    pub map: StageMap,
    pub player: Player,
    pub outputs: StageOutputs,
    pub energy: EnergyFollower,
    /// Set from a fader to take the energy out of the analyser's hands.
    pub energy_override: Option<f32>,
    pub rate_hz: f64,
    last: Option<MonoNs>,
    /// Last beat position while the clock ran. A stopped clock holds here.
    last_beats: Option<f64>,
    sent_slices: BTreeMap<String, f32>,
    last_full: MonoNs,
    pub last_frame: Frame,
}

/// Beat position at `now`, counted so that a bar starts on every multiple of
/// `beats_per_bar`. The clock's `beat_position` runs on from its start; where
/// its bars begin is the bar offset, which DJ Link and "align downbeat" move.
/// The player divides by the bar length, so it gets the position from the
/// clock's downbeat, not from its start.
fn beats_now(s: &ClockSnapshot, now: MonoNs) -> f64 {
    bar_aligned(s, s.beat_position + (now - s.at_ns) as f64 * s.bpm / 60e9)
}

fn bar_aligned(s: &ClockSnapshot, beats: f64) -> f64 {
    let bpb = s.beats_per_bar.max(1) as i64;
    let offset = (s.beat_number - s.beat_in_bar as i64).rem_euclid(bpb);
    beats - offset as f64
}

fn running(s: &ClockSnapshot) -> bool {
    s.bpm > 1.0 && matches!(s.status, SyncStatus::Locked | SyncStatus::Freewheel)
}

impl StageGenerator {
    pub fn new(map: StageMap, show: StageShow, outputs: StageOutputs) -> Self {
        StageGenerator {
            map,
            player: Player::new(show),
            outputs,
            energy: EnergyFollower::default(),
            energy_override: None,
            rate_hz: 40.0,
            last: None,
            last_beats: None,
            sent_slices: BTreeMap::new(),
            last_full: 0,
            last_frame: Frame::default(),
        }
    }

    /// Call a cue by hand, against the clock position now.
    pub fn go(&mut self, cue: &str, s: &ClockSnapshot, now: MonoNs) -> bool {
        let b = if running(s) {
            beats_now(s, now)
        } else {
            self.last_beats.unwrap_or(bar_aligned(s, s.beat_position))
        };
        self.player.go(cue, b, s.beats_per_bar.max(1) as f64)
    }

    /// Everything this show drives, dark: every lamp at zero, every slice at
    /// 0. Send it when the show is switched off or replaced; outputs keep and
    /// refresh what they were sent last, so without it the lamps would stay
    /// on the show's last frame.
    pub fn blackout(&self, now: MonoNs, out: &mut Vec<Scheduled>) {
        let due = now + (self.outputs.latency_ms.max(0.0) * 1e6) as MonoNs;
        self.send(&Frame::default(), due, true, out);
    }

    pub fn tick(
        &mut self,
        s: &ClockSnapshot,
        events: &[MusicalEvent],
        now: MonoNs,
        out: &mut Vec<Scheduled>,
    ) {
        let bpb = s.beats_per_bar.max(1) as f64;
        let due = now + (self.outputs.latency_ms.max(0.0) * 1e6) as MonoNs;
        // While the clock stands, the show holds at the last position it ran
        // at: a stopped deck must not black out the room. Extrapolating a
        // stopped snapshot would keep the chase running on its old tempo.
        let beats = if running(s) {
            let b = beats_now(s, due);
            self.last_beats = Some(b);
            b
        } else {
            self.last_beats.unwrap_or(bar_aligned(s, s.beat_position))
        };
        for ev in events {
            self.energy.on_event(ev, beats);
            let cue_ev = match ev {
                MusicalEvent::Drop => Some(CueEvent::Drop),
                MusicalEvent::BreakStart => Some(CueEvent::Break),
                MusicalEvent::SilenceStart => Some(CueEvent::Silence),
                _ => None,
            };
            if let Some(e) = cue_ev {
                self.player.event(e, beats, bpb);
            }
        }
        let energy = self.energy.update(beats);

        if self
            .last
            .is_some_and(|l| now - l < (1e9 / self.rate_hz.max(1.0)) as MonoNs)
        {
            return;
        }
        self.last = Some(now);

        self.player.advance(beats, bpb);
        let energy = self.energy_override.unwrap_or(energy);
        let frame = self.player.frame(beats, bpb, s.bpm, energy, &self.map);

        let full = now - self.last_full >= 1_000_000_000;
        if full {
            self.last_full = now;
        }
        let changed = self.send(&frame, due, full, out);
        for (addr, v) in changed {
            self.sent_slices.insert(addr, v);
        }
        self.last_frame = frame;
    }

    /// Queue `frame` for the outputs, due at `due`: one DMX message per
    /// universe, and the slices that differ from what was last sent (all of
    /// them when `full`). Returns the slices it queued.
    fn send(
        &self,
        frame: &Frame,
        due: MonoNs,
        full: bool,
        out: &mut Vec<Scheduled>,
    ) -> Vec<(String, f32)> {
        // One message per universe, so each frame leaves as one packet and
        // every fixture in it changes together.
        let mut per_universe: BTreeMap<u16, Vec<DmxRun>> = BTreeMap::new();
        for w in render_dmx(frame, &self.map).writes {
            per_universe.entry(w.universe).or_default().push(DmxRun {
                channel: w.channel,
                values: w.values,
            });
        }
        for (universe, runs) in per_universe {
            if let Some(output) = self.outputs.dmx.get(&universe) {
                out.push(Scheduled {
                    output: output.clone(),
                    due_ns: due,
                    msg: OutMsg::DmxRuns { runs },
                    rule_id: "stage".into(),
                });
            }
        }
        let mut sent = Vec::new();
        if let Some((output, cfg)) = &self.outputs.slices {
            // OSC only on change, plus a full refresh once a second so a
            // receiver that started late catches up.
            for (addr, v) in render_slices(frame, &self.map, cfg) {
                if !full && self.sent_slices.get(&addr) == Some(&v) {
                    continue;
                }
                out.push(Scheduled {
                    output: output.clone(),
                    due_ns: due,
                    msg: OutMsg::Osc {
                        address: addr.clone(),
                        args: vec![OscArg::Float(v)],
                    },
                    rule_id: "stage".into(),
                });
                sent.push((addr, v));
            }
        }
        sent
    }
}
