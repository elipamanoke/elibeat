//! # sc-seq – step sequencer
//!
//! A classic step sequencer locked to the SYNC CORE master clock, for
//! sending triggers to lighting and video software on purpose instead of
//! (or in addition to) rules derived from the music.
//!
//! * A [`Sequencer`] has **lanes** ([`Lane`]) – one per target (e.g. "strobe",
//!   "Resolume layer 2 clip 3", "MagicQ playback 5"). Each lane fires its
//!   [`Action`]s on every active step and/or drives an [`Envelope`].
//! * It has **patterns** ([`Pattern`]): a step value (0 = off, otherwise
//!   velocity 0…1) per lane and step. Several sequencers run in parallel, so
//!   different layers of a show can have their own pattern chains.
//! * **Pattern chain:** each pattern plays `repeats` times, then the next
//!   pattern follows ([`ChainMode`] decides what happens after the last one).
//!   The chain position is derived from the clock's step index, so it stays
//!   correct across tempo changes; a jump to another pattern is quantised to
//!   the end of the current pattern pass or the next bar.
//! * **Envelopes:** a lane can turn each step into a continuous value stream
//!   (attack / hold / release in beats or ms, three curve shapes) sent at a
//!   fixed rate as OSC float, MIDI CC or a DMX channel. OSC carries such
//!   streams fine; every receiver (Resolume, MadMapper, ONYX, MagicQ) maps an
//!   OSC float to a parameter. A new step restarts the envelope (retrigger).
//!
//! Steps are *predicted* like grid rules: each tick schedules every step that
//! falls into the look-ahead window at its exact predicted time; a step index
//! is never scheduled twice. The engine is deterministic (no I/O, no clock of
//! its own).

use sc_events::{Action, PlayerCtx, Scheduled, expand_with};
use sc_output::{MidiMsg, OscArg, OutMsg};
use sc_types::{ClockSnapshot, MonoNs, SyncStatus};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

fn yes() -> bool {
    true
}
fn four() -> u8 {
    4
}
fn one() -> u16 {
    1
}
fn sixteen() -> u16 {
    16
}
fn fmax() -> f32 {
    1.0
}
fn rate() -> f64 {
    60.0
}

/// What happens after the last pattern of the chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChainMode {
    /// Start again with the first pattern.
    #[default]
    Loop,
    /// Keep looping the last pattern.
    HoldLast,
    /// Stop the sequencer.
    Stop,
}

/// A sequencer: lanes × patterns, locked to the clock.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sequencer {
    pub id: String,
    pub name: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Steps per beat (4 = sixteenths in 4/4, 3 = triplet eighths, 1 = quarters).
    #[serde(default = "four")]
    pub steps_per_beat: u8,
    #[serde(default)]
    pub chain: ChainMode,
    /// Start automatically (on the next bar) when the engine starts / the
    /// sequencer is loaded.
    #[serde(default)]
    pub auto_start: bool,
    #[serde(default)]
    pub lanes: Vec<Lane>,
    #[serde(default)]
    pub patterns: Vec<Pattern>,
}

/// One target row of the sequencer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Lane {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub mute: bool,
    /// Fired on every active step. `ArgValue::Velocity` inserts the step's
    /// velocity; MIDI note velocities are scaled by it.
    #[serde(default)]
    pub actions: Vec<Action>,
    #[serde(default)]
    pub envelope: Option<Envelope>,
}

/// One pattern: step values per lane.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pattern {
    pub id: String,
    pub name: String,
    /// Number of steps (1…256).
    #[serde(default = "sixteen")]
    pub length: u16,
    /// How many passes before the chain moves on (≥ 1).
    #[serde(default = "one")]
    pub repeats: u16,
    /// Lane id → step values (0 = off, otherwise velocity 0…1). Missing
    /// lanes or steps are off.
    #[serde(default)]
    pub steps: BTreeMap<String, Vec<f32>>,
}

impl Pattern {
    fn value(&self, lane: &str, step: usize) -> f32 {
        self.steps
            .get(lane)
            .and_then(|v| v.get(step))
            .copied()
            .unwrap_or(0.0)
            .clamp(0.0, 1.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimeUnit {
    /// Follows the tempo (converted with the BPM at the step).
    #[default]
    Beats,
    Ms,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Curve {
    #[default]
    Linear,
    /// Fast start, slow tail (attack x², release (1−x)²).
    Exponential,
    /// S-curve (raised cosine).
    Smooth,
}

impl Curve {
    fn rise(self, x: f64) -> f64 {
        let x = x.clamp(0.0, 1.0);
        match self {
            Curve::Linear => x,
            Curve::Exponential => x * x,
            Curve::Smooth => 0.5 - 0.5 * (std::f64::consts::PI * x).cos(),
        }
    }
    fn fall(self, x: f64) -> f64 {
        let x = x.clamp(0.0, 1.0);
        match self {
            Curve::Linear => 1.0 - x,
            Curve::Exponential => (1.0 - x) * (1.0 - x),
            Curve::Smooth => 0.5 + 0.5 * (std::f64::consts::PI * x).cos(),
        }
    }
}

/// Where an envelope value goes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EnvTarget {
    /// One float argument, `min…max` as given (not clamped).
    Osc { address: String },
    /// `min…max` within 0…1, sent as 0…127.
    MidiCc { channel: u8, cc: u8 },
    /// `min…max` within 0…1, sent as 0…255 (1-based channel).
    Dmx { channel: u16 },
}

/// Attack–hold–release envelope started by every active step.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Envelope {
    pub output: String,
    pub target: EnvTarget,
    /// Resting value.
    #[serde(default)]
    pub min: f32,
    /// Peak at velocity 1.
    #[serde(default = "fmax")]
    pub max: f32,
    #[serde(default)]
    pub attack: f64,
    #[serde(default)]
    pub hold: f64,
    #[serde(default)]
    pub release: f64,
    #[serde(default)]
    pub unit: TimeUnit,
    #[serde(default)]
    pub curve: Curve,
    /// Values per second (1…200).
    #[serde(default = "rate")]
    pub rate_hz: f64,
    /// Scale the peak by the step velocity.
    #[serde(default = "yes")]
    pub velocity: bool,
}

impl Envelope {
    fn ns(&self, v: f64, bpm: f64) -> MonoNs {
        let ms = match self.unit {
            TimeUnit::Ms => v,
            TimeUnit::Beats => v * 60_000.0 / bpm.max(1.0),
        };
        (ms.max(0.0) * 1e6) as MonoNs
    }

    /// Level 0…1 at `dt` after the trigger.
    fn level(&self, dt: MonoNs, a: MonoNs, h: MonoNs, r: MonoNs) -> f64 {
        if dt < a {
            self.curve.rise(dt as f64 / a as f64)
        } else if dt < a + h {
            1.0
        } else if dt < a + h + r {
            self.curve.fall((dt - a - h) as f64 / r as f64)
        } else {
            0.0
        }
    }

    fn message(&self, value: f32) -> OutMsg {
        match &self.target {
            EnvTarget::Osc { address } => OutMsg::Osc {
                address: address.clone(),
                args: vec![OscArg::Float(value)],
            },
            EnvTarget::MidiCc { channel, cc } => OutMsg::Midi(MidiMsg::Cc {
                ch: *channel,
                cc: *cc,
                val: (value.clamp(0.0, 1.0) * 127.0).round() as u8,
            }),
            EnvTarget::Dmx { channel } => OutMsg::Dmx {
                channel: *channel,
                values: vec![(value.clamp(0.0, 1.0) * 255.0).round() as u8],
            },
        }
    }
}

impl Sequencer {
    fn chain_len(&self) -> i64 {
        self.patterns
            .iter()
            .map(|p| p.length.max(1) as i64 * p.repeats.max(1) as i64)
            .sum()
    }

    /// Chain offset (in steps) where pattern `idx` starts.
    fn pattern_offset(&self, idx: usize) -> i64 {
        self.patterns[..idx.min(self.patterns.len())]
            .iter()
            .map(|p| p.length.max(1) as i64 * p.repeats.max(1) as i64)
            .sum()
    }

    /// Position for chain step `rel` (≥ 0): (pattern, pass, step), or None
    /// when the chain has ended (`ChainMode::Stop`).
    pub fn position(&self, rel: i64) -> Option<Position> {
        let total = self.chain_len();
        if total == 0 || rel < 0 {
            return None;
        }
        let mut r = match self.chain {
            ChainMode::Loop => rel.rem_euclid(total),
            ChainMode::Stop if rel >= total => return None,
            ChainMode::Stop => rel,
            ChainMode::HoldLast if rel >= total => {
                let last = self.patterns.len() - 1;
                let len = self.patterns[last].length.max(1) as i64;
                let reps = self.patterns[last].repeats.max(1) as i64;
                let extra = rel - total;
                return Some(Position {
                    pattern: last,
                    pass: (reps + extra / len) as u32,
                    step: (extra % len) as u16,
                });
            }
            ChainMode::HoldLast => rel,
        };
        for (i, p) in self.patterns.iter().enumerate() {
            let len = p.length.max(1) as i64;
            let span = len * p.repeats.max(1) as i64;
            if r < span {
                return Some(Position {
                    pattern: i,
                    pass: (r / len) as u32,
                    step: (r % len) as u16,
                });
            }
            r -= span;
        }
        None
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.id.is_empty() {
            return Err("sequencer: empty id".into());
        }
        if !(1..=24).contains(&self.steps_per_beat) {
            return Err(format!(
                "sequencer '{}': steps per beat must be 1…24",
                self.id
            ));
        }
        let mut ids = BTreeSet::new();
        for l in &self.lanes {
            if l.id.is_empty() || !ids.insert(&l.id) {
                return Err(format!(
                    "sequencer '{}': empty or duplicate lane id '{}'",
                    self.id, l.id
                ));
            }
            if let Some(e) = &l.envelope
                && !(1.0..=200.0).contains(&e.rate_hz)
            {
                return Err(format!(
                    "sequencer '{}' lane '{}': envelope rate must be 1…200 Hz",
                    self.id, l.id
                ));
            }
        }
        let mut pids = BTreeSet::new();
        for p in &self.patterns {
            if p.id.is_empty() || !pids.insert(&p.id) {
                return Err(format!(
                    "sequencer '{}': empty or duplicate pattern id '{}'",
                    self.id, p.id
                ));
            }
            if !(1..=256).contains(&p.length) || p.repeats == 0 {
                return Err(format!(
                    "sequencer '{}' pattern '{}': length 1…256 and repeats ≥ 1",
                    self.id, p.id
                ));
            }
        }
        Ok(())
    }

    /// Output ids this sequencer sends to.
    pub fn outputs(&self) -> BTreeSet<String> {
        let mut o = BTreeSet::new();
        for l in &self.lanes {
            for a in &l.actions {
                o.insert(a.output().to_string());
            }
            if let Some(e) = &l.envelope {
                o.insert(e.output.clone());
            }
        }
        o
    }
}

/// Validate a list of sequencers (ids unique across the list).
pub fn validate_all(seqs: &[Sequencer]) -> Result<(), String> {
    let mut ids = BTreeSet::new();
    for s in seqs {
        s.validate()?;
        if !ids.insert(&s.id) {
            return Err(format!("duplicate sequencer id '{}'", s.id));
        }
    }
    Ok(())
}

/// Position inside the chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Position {
    /// Pattern index.
    pub pattern: usize,
    /// 0-based pass of that pattern.
    pub pass: u32,
    /// 0-based step inside the pattern.
    pub step: u16,
}

/// Live state of one sequencer, for the UI.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SeqStatus {
    pub id: String,
    pub running: bool,
    pub position: Option<Position>,
    /// Pattern index a jump is queued to.
    pub queued: Option<usize>,
}

/// When a start / jump takes effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Launch {
    /// Next bar.
    #[default]
    Bar,
    /// After the current pattern pass (jumps) / next bar (start).
    PatternEnd,
    /// Next step.
    Step,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum SeqCommand {
    Start {
        id: String,
        #[serde(default)]
        launch: Launch,
    },
    Stop {
        id: String,
    },
    /// Continue the chain at pattern `pattern` (index).
    Jump {
        id: String,
        pattern: usize,
        #[serde(default)]
        launch: Launch,
    },
    StopAll,
}

#[derive(Debug, Default)]
struct EnvState {
    /// (start, peak 0…1, attack, hold, release) – newest last.
    triggers: VecDeque<(MonoNs, f64, MonoNs, MonoNs, MonoNs)>,
    /// Rendered up to (exclusive).
    cursor: Option<MonoNs>,
    last: Option<f32>,
}

#[derive(Debug)]
struct Runtime {
    cfg: Sequencer,
    running: bool,
    /// Absolute step index (clock step = floor(beat × steps_per_beat)) at
    /// which chain step `offset` plays.
    anchor: i64,
    offset: i64,
    /// Last step index scheduled.
    last: Option<i64>,
    /// Pending start / jump: (from absolute step, chain offset).
    pending: Option<(i64, i64, Option<usize>)>,
    env: Vec<EnvState>,
    stop_at: Option<i64>,
}

impl Runtime {
    fn new(cfg: Sequencer) -> Self {
        let env = cfg.lanes.iter().map(|_| EnvState::default()).collect();
        Self {
            cfg,
            running: false,
            anchor: 0,
            offset: 0,
            last: None,
            pending: None,
            env,
            stop_at: None,
        }
    }
    fn rel(&self, k: i64) -> i64 {
        k - self.anchor + self.offset
    }
}

/// A logged step, for the UI / tests.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SeqFired {
    pub seq: String,
    pub step_index: i64,
    pub due_ns: MonoNs,
    pub position: Position,
    pub lanes: Vec<String>,
}

/// Runs all sequencers.
pub struct SeqEngine {
    rts: Vec<Runtime>,
    lookahead_ns: MonoNs,
    /// Absolute step index → time cache of the last tick (per sequencer the
    /// steps-per-beat differ, so this is computed on demand).
    started: bool,
}

fn beat_ns(s: &ClockSnapshot) -> f64 {
    60e9 / s.bpm
}

fn beat_at(s: &ClockSnapshot, t: MonoNs) -> f64 {
    s.beat_position + (t as f64 - s.at_ns as f64) / beat_ns(s)
}

fn step_time(s: &ClockSnapshot, k: i64, spb: i64) -> MonoNs {
    let b = k as f64 / spb as f64;
    (s.at_ns as f64 + (b - s.beat_position) * beat_ns(s)).round() as MonoNs
}

impl SeqEngine {
    pub fn new(seqs: Vec<Sequencer>, lookahead_ns: MonoNs) -> Self {
        Self {
            rts: seqs.into_iter().map(Runtime::new).collect(),
            lookahead_ns,
            started: false,
        }
    }

    pub fn sequencers(&self) -> Vec<Sequencer> {
        self.rts.iter().map(|r| r.cfg.clone()).collect()
    }

    /// Replace the sequencers. Running ones with the same id keep running at
    /// the same chain position; envelopes already scheduled stay scheduled.
    pub fn set(&mut self, seqs: Vec<Sequencer>) {
        let mut old: BTreeMap<String, Runtime> =
            self.rts.drain(..).map(|r| (r.cfg.id.clone(), r)).collect();
        for cfg in seqs {
            let rt = match old.remove(&cfg.id) {
                Some(mut r) => {
                    if r.cfg.lanes.len() != cfg.lanes.len()
                        || r.cfg
                            .lanes
                            .iter()
                            .zip(&cfg.lanes)
                            .any(|(a, b)| a.id != b.id)
                    {
                        r.env = cfg.lanes.iter().map(|_| EnvState::default()).collect();
                    }
                    if r.cfg.steps_per_beat != cfg.steps_per_beat || cfg.patterns.is_empty() {
                        r.running = false;
                        r.pending = None;
                    }
                    r.cfg = cfg;
                    if !r.cfg.enabled {
                        r.running = false;
                        r.pending = None;
                    }
                    r
                }
                None => {
                    let mut r = Runtime::new(cfg);
                    if self.started && r.cfg.auto_start && r.cfg.enabled {
                        r.pending = Some((i64::MIN, 0, Some(0)));
                    }
                    r
                }
            };
            self.rts.push(rt);
        }
    }

    pub fn command(&mut self, c: &SeqCommand, s: &ClockSnapshot, now: MonoNs) -> bool {
        let find = |rts: &mut Vec<Runtime>, id: &str| rts.iter_mut().position(|r| r.cfg.id == id);
        match c {
            SeqCommand::StopAll => {
                for r in &mut self.rts {
                    r.running = false;
                    r.pending = None;
                }
                true
            }
            SeqCommand::Stop { id } => match find(&mut self.rts, id) {
                Some(i) => {
                    let r = &mut self.rts[i];
                    r.running = false;
                    r.pending = None;
                    true
                }
                None => false,
            },
            SeqCommand::Start { id, launch } => {
                let Some(i) = find(&mut self.rts, id) else {
                    return false;
                };
                let r = &mut self.rts[i];
                if !r.cfg.enabled || r.cfg.patterns.is_empty() {
                    return false;
                }
                let at = Self::launch_step(r, s, now, *launch, true);
                r.pending = Some((at, 0, Some(0)));
                true
            }
            SeqCommand::Jump {
                id,
                pattern,
                launch,
            } => {
                let Some(i) = find(&mut self.rts, id) else {
                    return false;
                };
                let r = &mut self.rts[i];
                if *pattern >= r.cfg.patterns.len() || !r.cfg.enabled {
                    return false;
                }
                let at = Self::launch_step(r, s, now, *launch, !r.running);
                r.pending = Some((at, r.cfg.pattern_offset(*pattern), Some(*pattern)));
                true
            }
        }
    }

    /// First absolute step at which a start/jump may take effect.
    fn launch_step(r: &Runtime, s: &ClockSnapshot, now: MonoNs, l: Launch, starting: bool) -> i64 {
        let spb = r.cfg.steps_per_beat.max(1) as i64;
        if s.bpm <= 0.0 {
            return i64::MIN;
        }
        // Earliest step not yet scheduled.
        let first = match r.last {
            Some(k) if r.running => k + 1,
            _ => (beat_at(s, now) * spb as f64).ceil() as i64,
        };
        let bpb = s.beats_per_bar.max(1) as i64;
        let bar_start_beat = s.beat_number - s.beat_in_bar as i64;
        let next_bar = |from: i64| {
            let bar_steps = bpb * spb;
            let base = bar_start_beat * spb;
            base + (from - base + bar_steps - 1).div_euclid(bar_steps) * bar_steps
        };
        match l {
            Launch::Step => first,
            Launch::Bar => next_bar(first),
            Launch::PatternEnd if starting => next_bar(first),
            Launch::PatternEnd => {
                let rel = r.rel(first);
                match r.cfg.position(rel) {
                    Some(p) if p.step == 0 => first,
                    Some(p) => {
                        let len = r.cfg.patterns[p.pattern].length.max(1) as i64;
                        first + (len - p.step as i64)
                    }
                    None => first,
                }
            }
        }
    }

    /// Schedule every step in `(last, now + lookahead]` and render envelopes.
    pub fn tick(
        &mut self,
        s: &ClockSnapshot,
        now: MonoNs,
        out: &mut Vec<Scheduled>,
        fired: &mut Vec<SeqFired>,
    ) {
        if !self.started {
            self.started = true;
            for r in &mut self.rts {
                if r.cfg.auto_start && r.cfg.enabled && !r.cfg.patterns.is_empty() {
                    r.pending = Some((i64::MIN, 0, Some(0)));
                }
            }
        }
        let horizon = now + self.lookahead_ns;
        // Steps only while the clock runs (like grid rules); envelopes that
        // were started keep rendering to their end.
        let running = matches!(
            s.status,
            SyncStatus::Locked | SyncStatus::Freewheel | SyncStatus::Acquiring
        ) && s.bpm > 1.0;
        for r in &mut self.rts {
            if running {
                Self::steps(r, s, now, horizon, out, fired);
            }
            Self::envelopes(r, horizon, out);
        }
    }

    fn steps(
        r: &mut Runtime,
        s: &ClockSnapshot,
        now: MonoNs,
        horizon: MonoNs,
        out: &mut Vec<Scheduled>,
        fired: &mut Vec<SeqFired>,
    ) {
        let spb = r.cfg.steps_per_beat.max(1) as i64;
        // Resolve an auto-start placeholder into the next bar.
        if let Some((i64::MIN, off, p)) = r.pending {
            let at = Self::launch_step(r, s, now, Launch::Bar, true);
            r.pending = Some((at, off, p));
        }
        if !r.running && r.pending.is_none() {
            r.last = None;
            return;
        }
        let first_unscheduled = (beat_at(s, now) * spb as f64).ceil() as i64;
        let from = match r.last {
            Some(k) if r.running => k + 1,
            _ => first_unscheduled,
        };
        let to = (beat_at(s, horizon) * spb as f64).floor() as i64;
        if to < from {
            return;
        }
        // A tempo jump backwards would revisit steps: never schedule twice.
        let mut k = from.max(r.last.map_or(i64::MIN, |l| l + 1));
        let bpm = s.bpm;
        while k <= to {
            if let Some((at, off, _)) = r.pending
                && k >= at
            {
                r.running = true;
                r.anchor = at;
                r.offset = off;
                r.pending = None;
                r.stop_at = None;
                k = k.max(at);
            }
            if !r.running {
                // Waiting for a pending start further ahead.
                match r.pending {
                    Some((at, _, _)) if at <= to => {
                        k = at;
                        continue;
                    }
                    _ => break,
                }
            }
            let rel = r.rel(k);
            let Some(pos) = r.cfg.position(rel) else {
                r.running = false;
                r.stop_at = Some(k);
                break;
            };
            let due = step_time(s, k, spb);
            let pat = &r.cfg.patterns[pos.pattern];
            let mut lanes = Vec::new();
            for (li, lane) in r.cfg.lanes.iter().enumerate() {
                if lane.mute {
                    continue;
                }
                let v = pat.value(&lane.id, pos.step as usize);
                if v <= 0.0 {
                    continue;
                }
                lanes.push(lane.id.clone());
                let ctx = PlayerCtx {
                    velocity: v,
                    cue: format!("{}:{}", r.cfg.name, pat.name),
                    ..Default::default()
                };
                let rule_id = format!("seq:{}:{}", r.cfg.id, lane.id);
                for a in &lane.actions {
                    match a {
                        Action::MidiNote {
                            output,
                            channel,
                            note,
                            velocity,
                            length_ms,
                        } => {
                            let scaled = Action::MidiNote {
                                output: output.clone(),
                                channel: *channel,
                                note: *note,
                                velocity: ((*velocity as f32 * v).round() as u8).max(1),
                                length_ms: *length_ms,
                            };
                            expand_with(&scaled, s, k.div_euclid(spb), due, &rule_id, &ctx, out);
                        }
                        _ => expand_with(a, s, k.div_euclid(spb), due, &rule_id, &ctx, out),
                    }
                }
                if let Some(e) = &lane.envelope {
                    let peak = if e.velocity { v as f64 } else { 1.0 };
                    let st = &mut r.env[li];
                    st.triggers.push_back((
                        due,
                        peak,
                        e.ns(e.attack, bpm),
                        e.ns(e.hold, bpm),
                        e.ns(e.release, bpm),
                    ));
                    if st.cursor.is_none_or(|c| c > due) {
                        st.cursor = Some(due);
                    }
                }
            }
            fired.push(SeqFired {
                seq: r.cfg.id.clone(),
                step_index: k,
                due_ns: due,
                position: pos,
                lanes,
            });
            r.last = Some(k);
            k += 1;
        }
    }

    fn envelopes(r: &mut Runtime, horizon: MonoNs, out: &mut Vec<Scheduled>) {
        for (li, lane) in r.cfg.lanes.iter().enumerate() {
            let Some(e) = &lane.envelope else { continue };
            let Some(st) = r.env.get_mut(li) else {
                continue;
            };
            let Some(mut t) = st.cursor else { continue };
            let period = (1e9 / e.rate_hz.clamp(1.0, 200.0)) as MonoNs;
            let rule_id = format!("seq:{}:{}:env", r.cfg.id, lane.id);
            while t <= horizon {
                // Newest trigger that has started by t.
                let cur = st.triggers.iter().rev().find(|tr| tr.0 <= t).copied();
                let level = match cur {
                    Some((t0, peak, a, h, rl)) => e.level(t - t0, a, h, rl) * peak,
                    None => 0.0,
                };
                let value = e.min + (e.max - e.min) * level as f32;
                if st.last.is_none_or(|l| (l - value).abs() > 1e-4) {
                    out.push(Scheduled {
                        output: e.output.clone(),
                        due_ns: t,
                        msg: e.message(value),
                        rule_id: rule_id.clone(),
                    });
                    st.last = Some(value);
                }
                // Drop triggers that are superseded or finished.
                while st.triggers.len() > 1 && st.triggers[1].0 <= t {
                    st.triggers.pop_front();
                }
                let ended = cur.is_none_or(|(t0, _, a, h, rl)| t >= t0 + a + h + rl);
                let next_trigger = st.triggers.iter().find(|tr| tr.0 > t).map(|tr| tr.0);
                if ended && level == 0.0 {
                    st.triggers.retain(|tr| tr.0 > t);
                    match next_trigger {
                        Some(n) => t = n,
                        None => {
                            st.cursor = None;
                            break;
                        }
                    }
                    continue;
                }
                let mut nt = t + period;
                if let Some(n) = next_trigger
                    && n < nt
                {
                    nt = n;
                }
                // Land exactly on the end of the release so the resting
                // value is sent on time.
                if let Some((t0, _, a, h, rl)) = cur {
                    let end = t0 + a + h + rl;
                    if end > t && end < nt {
                        nt = end;
                    }
                }
                t = nt;
            }
            if st.cursor.is_some() {
                st.cursor = Some(t);
            }
        }
    }

    pub fn status(&self, s: &ClockSnapshot, now: MonoNs) -> Vec<SeqStatus> {
        self.rts
            .iter()
            .map(|r| {
                let spb = r.cfg.steps_per_beat.max(1) as f64;
                let k = if s.bpm > 0.0 {
                    (beat_at(s, now) * spb).floor() as i64
                } else {
                    r.last.unwrap_or(0)
                };
                let position = if r.running && k >= r.anchor {
                    r.cfg.position(r.rel(k))
                } else {
                    None
                };
                SeqStatus {
                    id: r.cfg.id.clone(),
                    running: r.running || r.pending.is_some_and(|p| p.0 == i64::MIN),
                    position,
                    queued: r.pending.and_then(|p| p.2),
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
