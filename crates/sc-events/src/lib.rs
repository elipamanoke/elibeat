//! # sc-events – trigger engine and clock generators
//!
//! The engine turns the master clock ([`ClockSnapshot`]) and musical events
//! ([`MusicalEvent`]) into scheduled output messages ([`Scheduled`]).
//!
//! * **Grid rules** (every N beats/bars, downbeat, beat-in-bar, subdivisions)
//!   are *predicted*: each tick the engine looks `lookahead` ahead on the clock
//!   and schedules every grid point in that window at its exact predicted time
//!   (+ rule offset − output latency is applied by the output). Outputs therefore
//!   fire *on* the beat, not one tick after it.
//! * **Event rules** (drop, break, silence, tempo, player, track, source) fire
//!   when the event arrives, optionally quantised to the next beat/bar/subdivision.
//! * **Dedupe:** every firing is keyed by `(rule, grid index)`; clock corrections
//!   that re-visit a grid point never fire it twice.
//! * **Priority:** when several rules address the same output target at the same
//!   grid point, only the highest priority fires (`exclusive_group`).
//! * Every firing is logged ([`FiredLog`]).
//!
//! [`MidiClockGen`] produces 24-PPQN MIDI clock with Start/Stop/Song-Position,
//! [`StateStream`] a periodic OSC/DMX stream of tempo, beat and phase.
//! [`StageGenerator`] plays a stage show (patterns, looks, cues) on the clock
//! and sends it to lamps and video slices.

mod generators;
mod rules;
pub mod stage;

pub use generators::{DmxBeatChannels, MidiClockGen, StateStream};
pub use rules::*;
pub use stage::{EnergyFollower, StageGenerator, StageOutputs};

use sc_output::{MidiMsg, OscArg, OutMsg};
use sc_types::{ClockSnapshot, MonoNs, MusicalEvent, SyncStatus};
use serde::Serialize;
use std::collections::{HashMap, VecDeque};

/// A message to send on `output` at monotonic time `due_ns`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Scheduled {
    pub output: String,
    pub due_ns: MonoNs,
    pub msg: OutMsg,
    pub rule_id: String,
}

/// One logged trigger firing.
#[derive(Debug, Clone, Serialize)]
pub struct Fired {
    pub rule_id: String,
    pub rule_name: String,
    pub due_ns: MonoNs,
    pub scheduled_at_ns: MonoNs,
    /// Grid key that was fired (beat index × subdivision) or event sequence number.
    pub key: i64,
    pub cause: String,
    pub actions: usize,
}

/// Bounded log of recent firings.
#[derive(Debug, Default)]
pub struct FiredLog {
    pub entries: VecDeque<Fired>,
    pub capacity: usize,
    pub total: u64,
}

impl FiredLog {
    fn push(&mut self, f: Fired) {
        self.total += 1;
        if self.entries.len() >= self.capacity.max(1) {
            self.entries.pop_front();
        }
        self.entries.push_back(f);
    }
}

#[derive(Debug, Clone)]
pub struct TriggerEngineConfig {
    /// How far ahead grid points are scheduled. Must exceed tick period +
    /// the largest output latency compensation.
    pub lookahead_ns: MonoNs,
    /// Fire grid rules only while the clock is locked or free-wheeling.
    pub require_running: bool,
}

impl Default for TriggerEngineConfig {
    fn default() -> Self {
        Self {
            lookahead_ns: 60_000_000,
            require_running: true,
        }
    }
}

/// Per-player values for templates of show triggers.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlayerCtx {
    pub player: u8,
    pub title: String,
    pub artist: String,
    pub track_beat: u32,
    pub bpm: f64,
    pub phrase: String,
    pub cue: String,
    /// Sequencer steps: the step's velocity 0…1 (0 elsewhere).
    pub velocity: f32,
}

thread_local! {
    static NO_PLAYER: PlayerCtx = PlayerCtx::default();
}

/// Clock- and player-derived values for argument templates.
fn template_value_p(v: &ArgValue, s: &ClockSnapshot, beat: i64, bpb: i64, p: &PlayerCtx) -> OscArg {
    let bib = beat.rem_euclid(bpb);
    match v {
        ArgValue::PlayerNumber => OscArg::Int(p.player as i32),
        ArgValue::TrackTitle => OscArg::Str(p.title.clone()),
        ArgValue::TrackArtist => OscArg::Str(p.artist.clone()),
        ArgValue::TrackBeat => OscArg::Int(p.track_beat as i32),
        ArgValue::PlayerBpm => OscArg::Float(p.bpm as f32),
        ArgValue::PhraseKind => OscArg::Str(p.phrase.clone()),
        ArgValue::CueName => OscArg::Str(p.cue.clone()),
        ArgValue::Velocity => OscArg::Float(p.velocity),
        ArgValue::Int(i) => OscArg::Int(*i),
        ArgValue::Float(f) => OscArg::Float(*f),
        ArgValue::Str(x) => OscArg::Str(x.clone()),
        ArgValue::Bool(b) => OscArg::Bool(*b),
        ArgValue::Bpm => OscArg::Float(s.bpm as f32),
        ArgValue::BpmNormalized { min, max } => {
            OscArg::Float((((s.bpm - min) / (max - min)).clamp(0.0, 1.0)) as f32)
        }
        ArgValue::BeatInBar => OscArg::Int(bib as i32 + 1),
        ArgValue::BeatNumber => OscArg::Int(beat as i32),
        ArgValue::BarNumber => OscArg::Int(bar_of(beat, s) as i32 + 1),
        ArgValue::Confidence => OscArg::Float(s.confidence),
    }
}

fn bar_of(beat: i64, s: &ClockSnapshot) -> i64 {
    let bpb = s.beats_per_bar.max(1) as i64;
    let bar_start_now = s.beat_number - s.beat_in_bar as i64;
    s.bar_number + (beat - bar_start_now).div_euclid(bpb)
}

fn as_u7(a: &OscArg) -> u8 {
    match a {
        OscArg::Int(i) => (*i).clamp(0, 127) as u8,
        OscArg::Float(f) => (f.clamp(0.0, 1.0) * 127.0).round() as u8,
        OscArg::Bool(b) => {
            if *b {
                127
            } else {
                0
            }
        }
        OscArg::Str(_) => 0,
    }
}

fn as_u8(a: &OscArg) -> u8 {
    match a {
        OscArg::Int(i) => (*i).clamp(0, 255) as u8,
        OscArg::Float(f) => (f.clamp(0.0, 1.0) * 255.0).round() as u8,
        OscArg::Bool(b) => {
            if *b {
                255
            } else {
                0
            }
        }
        OscArg::Str(_) => 0,
    }
}

/// Expand one action into concrete messages at time `t`.
fn expand(
    a: &Action,
    s: &ClockSnapshot,
    beat: i64,
    t: MonoNs,
    rule_id: &str,
    out: &mut Vec<Scheduled>,
) {
    NO_PLAYER.with(|p| expand_with(a, s, beat, t, rule_id, p, out))
}

/// Expand one action with player context (show triggers).
pub fn expand_with(
    a: &Action,
    s: &ClockSnapshot,
    beat: i64,
    t: MonoNs,
    rule_id: &str,
    p: &PlayerCtx,
    out: &mut Vec<Scheduled>,
) {
    let bpb = s.beats_per_bar.max(1) as i64;
    let template_value =
        |v: &ArgValue, s: &ClockSnapshot, beat: i64, bpb: i64| template_value_p(v, s, beat, bpb, p);
    let mut put = |output: &str, due: MonoNs, msg: OutMsg| {
        out.push(Scheduled {
            output: output.to_string(),
            due_ns: due,
            msg,
            rule_id: rule_id.to_string(),
        })
    };
    match a {
        Action::Osc {
            output,
            address,
            args,
        } => {
            let args = args
                .iter()
                .map(|v| template_value(v, s, beat, bpb))
                .collect();
            put(
                output,
                t,
                OutMsg::Osc {
                    address: address.clone(),
                    args,
                },
            );
        }
        Action::MidiNote {
            output,
            channel,
            note,
            velocity,
            length_ms,
        } => {
            put(
                output,
                t,
                OutMsg::Midi(MidiMsg::NoteOn {
                    ch: *channel,
                    note: *note,
                    vel: *velocity,
                }),
            );
            put(
                output,
                t + (length_ms.max(1.0) * 1e6) as MonoNs,
                OutMsg::Midi(MidiMsg::NoteOff {
                    ch: *channel,
                    note: *note,
                }),
            );
        }
        Action::MidiCc {
            output,
            channel,
            cc,
            value,
        } => {
            let v = as_u7(&template_value(value, s, beat, bpb));
            put(
                output,
                t,
                OutMsg::Midi(MidiMsg::Cc {
                    ch: *channel,
                    cc: *cc,
                    val: v,
                }),
            );
        }
        Action::MidiProgram {
            output,
            channel,
            program,
        } => {
            put(
                output,
                t,
                OutMsg::Midi(MidiMsg::ProgramChange {
                    ch: *channel,
                    program: *program,
                }),
            );
        }
        Action::Dmx {
            output,
            channel,
            value,
            release_ms,
            release_value,
        } => {
            let v = as_u8(&template_value(value, s, beat, bpb));
            put(
                output,
                t,
                OutMsg::Dmx {
                    channel: *channel,
                    values: vec![v],
                },
            );
            if let Some(r) = release_ms {
                put(
                    output,
                    t + (r.max(1.0) * 1e6) as MonoNs,
                    OutMsg::Dmx {
                        channel: *channel,
                        values: vec![*release_value],
                    },
                );
            }
        }
    }
}

/// Grid resolution (points per beat) of a grid condition and whether a
/// bar-aligned beat number `b` (downbeats ≡ 0 mod bpb) matches it.
fn grid_resolution(cond: &Condition) -> Option<i64> {
    match *cond {
        Condition::EveryNBeats { .. }
        | Condition::EveryNBars { .. }
        | Condition::Downbeat
        | Condition::BeatInBar { .. } => Some(1),
        Condition::Subdivision { per_beat } => Some(per_beat.clamp(1, 24) as i64),
        _ => None,
    }
}

fn grid_matches(cond: &Condition, b: i64, bpb: i64) -> bool {
    match *cond {
        Condition::EveryNBeats { n, offset } => {
            (b - offset as i64).rem_euclid(n.max(1) as i64) == 0
        }
        Condition::EveryNBars { n, offset } => {
            b.rem_euclid(bpb) == 0
                && (b.div_euclid(bpb) - offset as i64).rem_euclid(n.max(1) as i64) == 0
        }
        Condition::Downbeat => b.rem_euclid(bpb) == 0,
        Condition::BeatInBar { beat } => {
            b.rem_euclid(bpb) == (beat.max(1) as i64 - 1).rem_euclid(bpb)
        }
        Condition::Subdivision { .. } => true,
        _ => false,
    }
}

/// The trigger engine.
pub struct TriggerEngine {
    pub cfg: TriggerEngineConfig,
    rules: Vec<TriggerRule>,
    /// Last fired grid key per rule.
    last_key: HashMap<String, i64>,
    /// Hysteresis state for threshold rules.
    above: HashMap<String, bool>,
    /// Event-rule cooldown: earliest time a rule may fire again.
    cooldown_until: HashMap<String, MonoNs>,
    pub log: FiredLog,
    event_seq: i64,
    /// Grid points already claimed by an exclusive group (group, 1/24-beat lattice index).
    claimed: HashMap<(String, i64), u8>,
}

impl TriggerEngine {
    pub fn new(cfg: TriggerEngineConfig, rules: Vec<TriggerRule>) -> Self {
        Self {
            cfg,
            rules,
            last_key: HashMap::new(),
            above: HashMap::new(),
            cooldown_until: HashMap::new(),
            log: FiredLog {
                capacity: 500,
                ..Default::default()
            },
            event_seq: 0,
            claimed: HashMap::new(),
        }
    }

    pub fn rules(&self) -> &[TriggerRule] {
        &self.rules
    }

    pub fn set_rules(&mut self, rules: Vec<TriggerRule>) {
        self.rules = rules;
        self.last_key.clear();
        self.above.clear();
        self.cooldown_until.clear();
    }

    /// Fire the actions of rule `id` immediately (UI "test" button), ignoring
    /// its condition. Returns false if the rule does not exist.
    pub fn fire_now(
        &mut self,
        id: &str,
        s: &ClockSnapshot,
        now: MonoNs,
        out: &mut Vec<Scheduled>,
    ) -> bool {
        let Some(r) = self.rules.iter().find(|r| r.id == id) else {
            return false;
        };
        let n0 = out.len();
        for a in &r.actions {
            expand(a, s, s.beat_number, now, &r.id, out);
        }
        self.log.push(Fired {
            rule_id: r.id.clone(),
            rule_name: r.name.clone(),
            due_ns: now,
            scheduled_at_ns: now,
            key: -1,
            cause: "manual test".into(),
            actions: out.len() - n0,
        });
        true
    }

    /// Map the clock's beat grid to absolute beat numbers aligned to bars:
    /// returns `beat` such that `beat mod bpb == 0` on downbeats.
    fn aligned(s: &ClockSnapshot, b: i64) -> i64 {
        let bar_start_now = s.beat_number - s.beat_in_bar as i64;
        let bpb = s.beats_per_bar.max(1) as i64;
        // shift so that bar starts are multiples of bpb
        b - bar_start_now.rem_euclid(bpb)
    }

    fn time_of(s: &ClockSnapshot, beat_pos: f64) -> MonoNs {
        s.at_ns + ((beat_pos - s.beat_position) * 60e9 / s.bpm) as MonoNs
    }

    /// Run one tick: schedule grid points up to `now + lookahead`, and react to
    /// `events` that arrived since the last tick.
    pub fn tick(
        &mut self,
        s: &ClockSnapshot,
        events: &[MusicalEvent],
        now: MonoNs,
        out: &mut Vec<Scheduled>,
    ) {
        let running = matches!(
            s.status,
            SyncStatus::Locked | SyncStatus::Freewheel | SyncStatus::Acquiring
        ) && s.bpm > 1.0;
        let bpb = s.beats_per_bar.max(1) as i64;
        // ---------------- grid rules ----------------
        if (running || !self.cfg.require_running) && s.bpm > 1.0 {
            let horizon_beat =
                s.beat_position + (now + self.cfg.lookahead_ns - s.at_ns) as f64 * s.bpm / 60e9;
            let pos_now = s.beat_position + (now - s.at_ns) as f64 * s.bpm / 60e9;
            // Exclusive groups: highest priority claims a grid point first. Claims
            // persist across ticks; old ones are pruned.
            let lattice_now = (pos_now * 24.0) as i64;
            self.claimed
                .retain(|(_, k), _| *k > lattice_now - 4 * 24 * bpb);
            let mut order: Vec<usize> = (0..self.rules.len()).collect();
            order.sort_by_key(|&i| std::cmp::Reverse(self.rules[i].priority));
            for i in order {
                let r = &self.rules[i];
                if !r.enabled {
                    continue;
                }
                let Some(sub) = grid_resolution(&r.condition) else {
                    continue;
                };
                let off_beats = r.offset_ms * 1e-3 * s.bpm / 60.0;
                // Grid points whose (time + offset) lies in [now, horizon].
                let first = ((pos_now - off_beats) * sub as f64).ceil() as i64;
                let last = ((horizon_beat - off_beats) * sub as f64).floor() as i64;
                let start = match self.last_key.get(&r.id) {
                    // Normal case and small backward corrections: continue after
                    // the last fired point (dedupe). Large jumps (re-start, manual
                    // re-alignment) restart from the current position.
                    Some(&k) if k + 1 >= first - 4 * sub && k <= last + 2 * bpb * sub => {
                        (k + 1).max(first)
                    }
                    _ => first,
                };
                for key in start..=last {
                    let ab = Self::aligned(s, key.div_euclid(sub));
                    if key.rem_euclid(sub) == 0 && !grid_matches(&r.condition, ab, bpb) {
                        continue;
                    }
                    if let Some(g) = &r.exclusive_group {
                        // Compare grid points on a common 1/24-beat lattice.
                        let k = (g.clone(), key * (24 / sub));
                        if self.claimed.contains_key(&k) {
                            // Suppressed by a higher-priority rule: consume the point.
                            self.last_key.insert(r.id.clone(), key);
                            continue;
                        }
                        self.claimed.insert(k, r.priority);
                    }
                    let t =
                        Self::time_of(s, key as f64 / sub as f64) + (r.offset_ms * 1e6) as MonoNs;
                    let n0 = out.len();
                    for a in &r.actions {
                        expand(a, s, ab, t, &r.id, out);
                    }
                    self.log.push(Fired {
                        rule_id: r.id.clone(),
                        rule_name: r.name.clone(),
                        due_ns: t,
                        scheduled_at_ns: now,
                        key,
                        cause: format!("{:?}", r.condition),
                        actions: out.len() - n0,
                    });
                    self.last_key.insert(r.id.clone(), key);
                }
            }
        }
        // ---------------- threshold rules ----------------
        for r in self.rules.iter().filter(|r| r.enabled) {
            let fire = match r.condition {
                Condition::BpmAbove { bpm, hysteresis }
                | Condition::BpmBelow { bpm, hysteresis } => {
                    if s.bpm <= 1.0 {
                        continue;
                    }
                    let st = self.above.entry(r.id.clone()).or_insert(s.bpm > bpm);
                    let was = *st;
                    if s.bpm > bpm + hysteresis {
                        *st = true;
                    } else if s.bpm < bpm - hysteresis {
                        *st = false;
                    }
                    match r.condition {
                        Condition::BpmAbove { .. } => !was && *st,
                        _ => was && !*st,
                    }
                }
                _ => false,
            };
            if fire {
                self.event_seq += 1;
                let seq = self.event_seq;
                Self::fire_event_rule(
                    r,
                    s,
                    now,
                    seq,
                    "bpm threshold",
                    out,
                    &mut self.log,
                    &mut self.cooldown_until,
                );
            }
        }
        // ---------------- event rules ----------------
        for ev in events {
            self.event_seq += 1;
            let seq = self.event_seq;
            for r in self.rules.iter().filter(|r| r.enabled) {
                let m = match (&r.condition, ev) {
                    (Condition::Drop, MusicalEvent::Drop) => true,
                    (Condition::Break, MusicalEvent::BreakStart) => true,
                    (Condition::SilenceStart, MusicalEvent::SilenceStart) => true,
                    (Condition::SilenceEnd, MusicalEvent::SilenceEnd) => true,
                    (
                        Condition::TempoChange { min_delta_bpm },
                        MusicalEvent::TempoChange { from_bpm, to_bpm },
                    ) => (to_bpm - from_bpm).abs() >= *min_delta_bpm,
                    (Condition::SourceChanged, MusicalEvent::SourceChanged { .. }) => true,
                    (
                        Condition::PlayerStarted { player },
                        MusicalEvent::PlayerStarted { player: p },
                    ) => player.is_none_or(|x| x == *p),
                    (
                        Condition::PlayerStopped { player },
                        MusicalEvent::PlayerStopped { player: p },
                    ) => player.is_none_or(|x| x == *p),
                    (
                        Condition::TrackChanged { player },
                        MusicalEvent::TrackChanged { player: p, .. },
                    ) => player.is_none_or(|x| x == *p),
                    (Condition::MasterPlayerChanged, MusicalEvent::MasterPlayerChanged { .. }) => {
                        true
                    }
                    (
                        Condition::Onset { kind, min_strength },
                        MusicalEvent::Onset { kind: k, strength },
                    ) => kind == k && strength >= min_strength,
                    _ => false,
                };
                if m {
                    Self::fire_event_rule(
                        r,
                        s,
                        now,
                        seq,
                        &format!("{ev:?}"),
                        out,
                        &mut self.log,
                        &mut self.cooldown_until,
                    );
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn fire_event_rule(
        r: &TriggerRule,
        s: &ClockSnapshot,
        now: MonoNs,
        seq: i64,
        cause: &str,
        out: &mut Vec<Scheduled>,
        log: &mut FiredLog,
        cooldown: &mut HashMap<String, MonoNs>,
    ) {
        if cooldown.get(&r.id).is_some_and(|&u| now < u) {
            return;
        }
        let bpb = s.beats_per_bar.max(1) as f64;
        let has_grid = s.bpm > 1.0 && !matches!(s.status, SyncStatus::Idle | SyncStatus::Stopped);
        let (t, beat) = match (r.quantize, has_grid) {
            (Quantize::Off, _) | (_, false) => (now, s.beat_number),
            (q, true) => {
                let pos_now = s.beat_position + (now - s.at_ns) as f64 * s.bpm / 60e9;
                let step = match q {
                    Quantize::Beat => 1.0,
                    Quantize::Bar => bpb,
                    Quantize::Subdivision { per_beat } => 1.0 / per_beat.max(1) as f64,
                    Quantize::Off => unreachable!(),
                };
                // Bars are measured from the current bar start.
                let origin = if matches!(q, Quantize::Bar) {
                    (s.beat_number - s.beat_in_bar as i64) as f64
                } else {
                    0.0
                };
                // Small tolerance: an event right after a boundary snaps back to it (late-detection grace).
                let grace = (r.grace_ms * 1e-3 * s.bpm / 60.0).min(step * 0.5);
                let b = origin + ((pos_now - origin - grace) / step).ceil() * step;
                (Self::time_of(s, b).max(now), b.floor() as i64)
            }
        };
        let t = t + (r.offset_ms * 1e6) as MonoNs;
        let n0 = out.len();
        for a in &r.actions {
            expand(a, s, beat, t, &r.id, out);
        }
        if r.cooldown_ms > 0.0 {
            cooldown.insert(r.id.clone(), now + (r.cooldown_ms * 1e6) as MonoNs);
        }
        log.push(Fired {
            rule_id: r.id.clone(),
            rule_name: r.name.clone(),
            due_ns: t,
            scheduled_at_ns: now,
            key: seq,
            cause: cause.to_string(),
            actions: out.len() - n0,
        });
    }
}
