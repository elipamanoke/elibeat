//! # sc-control – MIDI controller mapping
//!
//! Map buttons, pads, faders and knobs of hardware controllers to anything
//! SYNC CORE can do, and to several programs at once:
//!
//! * **Commands** inside SYNC CORE (tap, beat/downbeat, arm, sequencer
//!   start/stop/jump, test a rule, …) – [`ControlCommand`].
//! * **Actions** to other programs: the same OSC / MIDI / DMX [`Action`]s as
//!   triggers, so one button can e.g. fire a Resolume clip *and* an ONYX cue.
//! * **Values** from faders/knobs to OSC floats, MIDI CCs or DMX channels
//!   ([`ValueTarget`]).
//!
//! Device profiles ([`profiles`]) carry the physical layout and the documented
//! input and LED messages of the APC40 mkII, APC mini mk2, Launchpad X and
//! Launch Control XL. LEDs show each binding's colour, dim when idle and
//! bright when active; feedback can follow the beat, the arm state or a
//! sequencer ([`Feedback`]). Blinking is done by SYNC CORE in time with the
//! master clock.
//!
//! The engine here is pure (no MIDI I/O): `sc-engine` feeds it incoming
//! bytes and sends the produced LED messages and effects.

pub mod display;
pub mod led;
pub mod palette;
pub mod profiles;

use led::Rgb;
use profiles::{ControlKind, MidiIn, Profile};
use sc_events::{Action, PlayerCtx, Scheduled, expand_with};
use sc_output::{MidiMsg, OscArg, OutMsg};
use sc_types::{ClockSnapshot, MonoNs};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};

fn yes() -> bool {
    true
}
fn eight() -> u8 {
    8
}
fn one() -> f32 {
    1.0
}
fn default_color() -> String {
    "#3fe0ff".into()
}

/// A SYNC CORE function a control can trigger.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum ControlCommand {
    Tap,
    BeatNow,
    DownbeatNow,
    HalveTempo,
    DoubleTempo,
    NudgeMs {
        ms: f64,
    },
    ArmAll,
    DisarmAll,
    /// Arm all if nothing is armed, otherwise disarm all.
    ToggleArmAll,
    ClockStop,
    ClockResume,
    /// Fire a trigger rule's actions now.
    TestRule {
        id: String,
    },
    SeqStart {
        id: String,
    },
    SeqStop {
        id: String,
    },
    SeqToggle {
        id: String,
    },
    SeqJump {
        id: String,
        pattern: usize,
    },
    SeqStopAll,
}

/// Where a fader/knob value goes. The control's 0…127 is scaled to `min…max`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ValueTarget {
    pub output: String,
    pub target: ValueKind,
    #[serde(default)]
    pub min: f32,
    #[serde(default = "one")]
    pub max: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ValueKind {
    /// One float argument.
    Osc { address: String },
    /// 0…1 of min…max → 0…127.
    MidiCc { channel: u8, cc: u8 },
    /// 0…1 of min…max → 0…255.
    Dmx { channel: u16 },
}

/// What a control's LED shows.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Feedback {
    /// Dim when idle, bright while pressed.
    #[default]
    Press,
    /// Bright on every beat.
    Beat,
    /// Bright on every downbeat.
    Downbeat,
    /// Bright while any output is armed.
    Armed,
    /// Bright while the sequencer runs.
    SeqRunning { id: String },
    /// Bright while the pattern plays, blinking while queued.
    SeqPattern { id: String, pattern: usize },
}

/// What one control does.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Binding {
    /// Control id from the profile.
    pub control: String,
    /// Short name shown on the controller drawing and in the overview.
    #[serde(default)]
    pub label: String,
    /// LED / UI colour "#rrggbb".
    #[serde(default = "default_color")]
    pub color: String,
    #[serde(default)]
    pub feedback: Feedback,
    /// SYNC CORE functions on press.
    #[serde(default)]
    pub commands: Vec<ControlCommand>,
    /// Actions to other programs on press.
    #[serde(default)]
    pub press: Vec<Action>,
    /// Actions on release.
    #[serde(default)]
    pub release: Vec<Action>,
    /// Faders/knobs/encoders: value targets.
    #[serde(default)]
    pub values: Vec<ValueTarget>,
}

/// One connected controller.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ControllerSetup {
    pub id: String,
    pub name: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Profile id (see [`profiles::all`]).
    pub profile: String,
    /// MIDI input port name (substring, case-insensitive).
    pub in_port: String,
    /// MIDI output port for LEDs; empty = same name as the input.
    #[serde(default)]
    pub out_port: String,
    /// Launch Control XL template whose LEDs are set (0–7 user, 8–15 factory).
    #[serde(default = "eight")]
    pub lcxl_template: u8,
    /// APC40 mkII: mirror the clip grid vertically.
    #[serde(default)]
    pub flip_grid: bool,
    /// Learned (or corrected) input messages per control id.
    #[serde(default)]
    pub learned: BTreeMap<String, MidiIn>,
    #[serde(default)]
    pub bindings: Vec<Binding>,
}

impl ControllerSetup {
    pub fn profile(&self) -> Option<Profile> {
        let mut p = profiles::by_id(&self.profile)?;
        if self.flip_grid {
            let rows = p
                .controls
                .iter()
                .filter(|c| c.kind == ControlKind::Pad && c.id.starts_with("clip"))
                .map(|c| c.y)
                .fold(0.0f32, f32::max);
            for c in p.controls.iter_mut().filter(|c| c.id.starts_with("clip")) {
                c.y = rows - c.y;
            }
        }
        Some(p)
    }

    pub fn validate(&self) -> Result<(), String> {
        let p = self.profile().ok_or_else(|| {
            format!(
                "controller '{}': unknown profile '{}'",
                self.id, self.profile
            )
        })?;
        let ids: BTreeSet<&str> = p.controls.iter().map(|c| c.id.as_str()).collect();
        let mut seen = BTreeSet::new();
        for b in &self.bindings {
            if !ids.contains(b.control.as_str()) {
                return Err(format!(
                    "controller '{}': unknown control '{}'",
                    self.id, b.control
                ));
            }
            if !seen.insert(&b.control) {
                return Err(format!(
                    "controller '{}': control '{}' bound twice",
                    self.id, b.control
                ));
            }
            parse_color(&b.color).ok_or_else(|| {
                format!(
                    "controller '{}': colour '{}' is not #rrggbb",
                    self.id, b.color
                )
            })?;
        }
        if self.lcxl_template > 15 {
            return Err(format!("controller '{}': template must be 0–15", self.id));
        }
        Ok(())
    }

    /// Output ids used by the bindings.
    pub fn outputs(&self) -> BTreeSet<String> {
        let mut o = BTreeSet::new();
        for b in &self.bindings {
            for a in b.press.iter().chain(&b.release) {
                o.insert(a.output().to_string());
            }
            for v in &b.values {
                o.insert(v.output.clone());
            }
        }
        o
    }
}

pub fn validate_all(list: &[ControllerSetup]) -> Result<(), String> {
    let mut ids = BTreeSet::new();
    for c in list {
        c.validate()?;
        if !ids.insert(&c.id) {
            return Err(format!("duplicate controller id '{}'", c.id));
        }
    }
    Ok(())
}

pub fn parse_color(s: &str) -> Option<Rgb> {
    let h = s.strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    u32::from_str_radix(h, 16).ok()
}

/// Decoded incoming message.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Incoming {
    Press(MidiIn, u8),
    Release(MidiIn),
    Value(MidiIn, u8),
}

pub fn decode(bytes: &[u8]) -> Option<Incoming> {
    let (&st, rest) = bytes.split_first()?;
    let ch = st & 15;
    match (st & 0xf0, rest) {
        (0x90, [n, v, ..]) if *v > 0 => Some(Incoming::Press(
            MidiIn::Note {
                channel: Some(ch),
                note: *n,
            },
            *v,
        )),
        (0x90, [n, 0, ..]) | (0x80, [n, ..]) => Some(Incoming::Release(MidiIn::Note {
            channel: Some(ch),
            note: *n,
        })),
        (0xb0, [c, v, ..]) => Some(Incoming::Value(
            MidiIn::Cc {
                channel: Some(ch),
                cc: *c,
            },
            *v,
        )),
        _ => None,
    }
}

/// Engine state the LEDs can show.
#[derive(Debug, Clone, Default)]
pub struct FeedbackState {
    pub beat_phase: f64,
    pub beat_in_bar: u8,
    pub running: bool,
    pub any_armed: bool,
    pub seqs: Vec<sc_seq::SeqStatus>,
}

/// What handling an input produced.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    Command(ControlCommand),
    Send(Scheduled),
    /// Learn mode: a control sent this.
    Learned {
        controller: String,
        control: Option<String>,
        input: MidiIn,
    },
}

/// Live state for the UI.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ControlEvent {
    pub controller: String,
    pub control: Option<String>,
    pub input: MidiIn,
    pub value: u8,
}

struct Rt {
    cfg: ControllerSetup,
    profile: Option<Profile>,
    /// input → control index.
    map: Vec<(MidiIn, usize)>,
    pressed: HashMap<usize, MonoNs>,
    last_press: HashMap<usize, MonoNs>,
    values: HashMap<usize, f32>,
    leds: HashMap<usize, Rgb>,
    learn: Option<Option<String>>,
    identify: Option<(usize, MonoNs)>,
    bindings: HashMap<usize, usize>,
}

impl Rt {
    fn new(cfg: ControllerSetup) -> Self {
        let profile = cfg.profile();
        let mut map = Vec::new();
        let mut bindings = HashMap::new();
        if let Some(p) = &profile {
            for (i, c) in p.controls.iter().enumerate() {
                if let Some(m) = cfg.learned.get(&c.id).copied().or(c.input) {
                    map.push((m, i));
                }
            }
            for (bi, b) in cfg.bindings.iter().enumerate() {
                if let Some(ci) = p.controls.iter().position(|c| c.id == b.control) {
                    bindings.insert(ci, bi);
                }
            }
        }
        Self {
            cfg,
            profile,
            map,
            pressed: HashMap::new(),
            last_press: HashMap::new(),
            values: HashMap::new(),
            leds: HashMap::new(),
            learn: None,
            identify: None,
            bindings,
        }
    }

    fn control_of(&self, m: &MidiIn) -> Option<usize> {
        self.map.iter().find(|(k, _)| k.matches(m)).map(|(_, i)| *i)
    }
}

/// How long a press stays visible on the LED at least.
const PRESS_SHOW_NS: MonoNs = 120_000_000;

pub struct ControlEngine {
    rts: Vec<Rt>,
}

impl ControlEngine {
    pub fn new(list: Vec<ControllerSetup>) -> Self {
        Self {
            rts: list.into_iter().map(Rt::new).collect(),
        }
    }

    pub fn setups(&self) -> Vec<&ControllerSetup> {
        self.rts.iter().map(|r| &r.cfg).collect()
    }

    /// Replace the configuration; LED state is kept so only changes are sent.
    pub fn set(&mut self, list: Vec<ControllerSetup>) {
        let mut old: HashMap<String, Rt> =
            self.rts.drain(..).map(|r| (r.cfg.id.clone(), r)).collect();
        for cfg in list {
            let mut rt = Rt::new(cfg);
            if let Some(o) = old.remove(&rt.cfg.id)
                && o.cfg.profile == rt.cfg.profile
            {
                rt.leds = o.leds;
                rt.learn = o.learn;
            }
            self.rts.push(rt);
        }
    }

    /// Next message from `controller` is reported as [`Effect::Learned`] (and
    /// stored for `control` when given) instead of being executed.
    pub fn learn(&mut self, controller: &str, control: Option<String>) -> bool {
        match self.rts.iter_mut().find(|r| r.cfg.id == controller) {
            Some(r) => {
                r.learn = Some(control);
                true
            }
            None => false,
        }
    }

    pub fn cancel_learn(&mut self) {
        for r in &mut self.rts {
            r.learn = None;
        }
    }

    /// Light one control white for a second (find it on the hardware).
    pub fn identify(&mut self, controller: &str, control: &str, now: MonoNs) -> bool {
        let Some(r) = self.rts.iter_mut().find(|r| r.cfg.id == controller) else {
            return false;
        };
        let Some(i) = r
            .profile
            .as_ref()
            .and_then(|p| p.controls.iter().position(|c| c.id == control))
        else {
            return false;
        };
        r.identify = Some((i, now + 1_000_000_000));
        true
    }

    pub fn learning(&self) -> Vec<(String, Option<String>)> {
        self.rts
            .iter()
            .filter_map(|r| r.learn.clone().map(|c| (r.cfg.id.clone(), c)))
            .collect()
    }

    /// Handle raw MIDI from `controller`.
    pub fn handle(
        &mut self,
        controller: &str,
        bytes: &[u8],
        s: &ClockSnapshot,
        now: MonoNs,
        out: &mut Vec<Effect>,
        events: &mut Vec<ControlEvent>,
    ) {
        let Some(r) = self
            .rts
            .iter_mut()
            .find(|r| r.cfg.id == controller && r.cfg.enabled)
        else {
            return;
        };
        let Some(inc) = decode(bytes) else { return };
        let (input, value) = match inc {
            Incoming::Press(m, v) | Incoming::Value(m, v) => (m, v),
            Incoming::Release(m) => (m, 0),
        };
        // Learning: ignore releases and zero values so the press is captured.
        if let Some(target) = r.learn.clone() {
            if matches!(inc, Incoming::Release(_))
                || (matches!(inc, Incoming::Value(..)) && value == 0 && target.is_none())
            {
                return;
            }
            r.learn = None;
            if let Some(ctl) = &target {
                // Store with the exact channel that was received.
                r.cfg.learned.insert(ctl.clone(), input);
                let rebuilt = Rt::new(r.cfg.clone());
                r.map = rebuilt.map;
            }
            out.push(Effect::Learned {
                controller: controller.to_string(),
                control: target,
                input,
            });
            return;
        }
        let ci = r.control_of(&input);
        events.push(ControlEvent {
            controller: controller.to_string(),
            control: ci.and_then(|i| r.profile.as_ref().map(|p| p.controls[i].id.clone())),
            input,
            value,
        });
        let Some(ci) = ci else { return };
        let kind = r
            .profile
            .as_ref()
            .map(|p| p.controls[ci].kind)
            .unwrap_or(ControlKind::Button);
        let binding = r.bindings.get(&ci).map(|&bi| r.cfg.bindings[bi].clone());
        let rule = format!(
            "ctl:{}:{}",
            r.cfg.id,
            binding.as_ref().map_or("", |b| b.control.as_str())
        );
        let ctx = PlayerCtx {
            velocity: value as f32 / 127.0,
            cue: binding
                .as_ref()
                .map(|b| b.label.clone())
                .unwrap_or_default(),
            ..Default::default()
        };
        let beat = s.beat_number;
        let continuous = matches!(
            kind,
            ControlKind::Fader | ControlKind::Knob | ControlKind::Encoder
        );
        if continuous {
            let v = match kind {
                ControlKind::Encoder => {
                    let cur = r.values.get(&ci).copied().unwrap_or(0.0);
                    let d = if value == 0 {
                        0
                    } else if value < 64 {
                        value as i32
                    } else {
                        value as i32 - 128
                    };
                    (cur + d as f32 / 127.0).clamp(0.0, 1.0)
                }
                _ => value as f32 / 127.0,
            };
            r.values.insert(ci, v);
            if let Some(b) = &binding {
                for t in &b.values {
                    let x = t.min + (t.max - t.min) * v;
                    let msg = match &t.target {
                        ValueKind::Osc { address } => OutMsg::Osc {
                            address: address.clone(),
                            args: vec![OscArg::Float(x)],
                        },
                        ValueKind::MidiCc { channel, cc } => OutMsg::Midi(MidiMsg::Cc {
                            ch: *channel,
                            cc: *cc,
                            val: (x.clamp(0.0, 1.0) * 127.0).round() as u8,
                        }),
                        ValueKind::Dmx { channel } => OutMsg::Dmx {
                            channel: *channel,
                            values: vec![(x.clamp(0.0, 1.0) * 255.0).round() as u8],
                        },
                    };
                    out.push(Effect::Send(Scheduled {
                        output: t.output.clone(),
                        due_ns: now,
                        msg,
                        rule_id: rule.clone(),
                    }));
                }
            }
            return;
        }
        // Buttons / pads: CC buttons press on > 0, release on 0.
        let pressed = !matches!(inc, Incoming::Release(_)) && value > 0;
        let Some(b) = binding else {
            if pressed {
                r.pressed.insert(ci, now);
                r.last_press.insert(ci, now);
            } else {
                r.pressed.remove(&ci);
            }
            return;
        };
        if pressed {
            r.pressed.insert(ci, now);
            r.last_press.insert(ci, now);
            for c in &b.commands {
                out.push(Effect::Command(c.clone()));
            }
            let mut sched = Vec::new();
            for a in &b.press {
                expand_with(a, s, beat, now, &rule, &ctx, &mut sched);
            }
            out.extend(sched.into_iter().map(Effect::Send));
        } else {
            r.pressed.remove(&ci);
            let mut sched = Vec::new();
            for a in &b.release {
                expand_with(a, s, beat, now, &rule, &ctx, &mut sched);
            }
            out.extend(sched.into_iter().map(Effect::Send));
        }
    }

    /// LED messages for everything that changed since the last call
    /// (`force` = all LEDs, e.g. after connecting). Returns (controller id, bytes).
    pub fn leds(
        &mut self,
        fb: &FeedbackState,
        now: MonoNs,
        force: bool,
        out: &mut Vec<(String, Vec<u8>)>,
    ) {
        for r in &mut self.rts {
            let Some(p) = &r.profile else { continue };
            if !r.cfg.enabled {
                continue;
            }
            if let Some((_, until)) = r.identify
                && now > until
            {
                r.identify = None;
            }
            let blink = fb.running && fb.beat_phase < 0.5;
            for (ci, ctl) in p.controls.iter().enumerate() {
                if matches!(ctl.led, profiles::Led::None) {
                    continue;
                }
                let pressed = r.pressed.contains_key(&ci)
                    || r.last_press
                        .get(&ci)
                        .is_some_and(|&t| now - t < PRESS_SHOW_NS);
                let colour = if r.identify.is_some_and(|(i, _)| i == ci) {
                    0xffffff
                } else if let Some(&bi) = r.bindings.get(&ci) {
                    let b = &r.cfg.bindings[bi];
                    let base = parse_color(&b.color).unwrap_or(0x3fe0ff);
                    let level = match &b.feedback {
                        Feedback::Press => {
                            if pressed {
                                1.0
                            } else {
                                0.3
                            }
                        }
                        Feedback::Beat => {
                            if fb.running && fb.beat_phase < 0.2 {
                                1.0
                            } else {
                                0.2
                            }
                        }
                        Feedback::Downbeat => {
                            if fb.running && fb.beat_in_bar == 0 && fb.beat_phase < 0.25 {
                                1.0
                            } else {
                                0.2
                            }
                        }
                        Feedback::Armed => {
                            if fb.any_armed {
                                1.0
                            } else {
                                0.2
                            }
                        }
                        Feedback::SeqRunning { id } => {
                            if fb.seqs.iter().any(|q| &q.id == id && q.running) {
                                1.0
                            } else {
                                0.2
                            }
                        }
                        Feedback::SeqPattern { id, pattern } => {
                            let q = fb.seqs.iter().find(|q| &q.id == id);
                            let active = q.is_some_and(|q| {
                                q.running && q.position.is_some_and(|p| p.pattern == *pattern)
                            });
                            let queued = q.is_some_and(|q| q.queued == Some(*pattern));
                            if active {
                                1.0
                            } else if queued {
                                if blink { 1.0 } else { 0.0 }
                            } else {
                                0.2
                            }
                        }
                    };
                    let level = if pressed && !matches!(b.feedback, Feedback::Press) {
                        1.0
                    } else {
                        level
                    };
                    led::dim(base, level)
                } else if pressed {
                    0x404040
                } else {
                    0
                };
                if force || r.leds.get(&ci) != Some(&colour) {
                    r.leds.insert(ci, colour);
                    let mut msgs = Vec::new();
                    led::encode(&ctl.led, colour, r.cfg.lcxl_template, &mut msgs);
                    out.extend(msgs.into_iter().map(|m| (r.cfg.id.clone(), m)));
                }
            }
        }
    }

    /// All LEDs off (before disconnecting).
    pub fn all_off(&mut self, controller: &str, out: &mut Vec<Vec<u8>>) {
        if let Some(r) = self.rts.iter_mut().find(|r| r.cfg.id == controller)
            && let Some(p) = &r.profile
        {
            for (ci, ctl) in p.controls.iter().enumerate() {
                led::encode(&ctl.led, 0, r.cfg.lcxl_template, out);
                r.leds.insert(ci, 0);
            }
        }
    }

    /// Learned inputs (to persist after learning).
    pub fn learned(&self, controller: &str) -> Option<BTreeMap<String, MidiIn>> {
        self.rts
            .iter()
            .find(|r| r.cfg.id == controller)
            .map(|r| r.cfg.learned.clone())
    }
}

#[cfg(test)]
mod tests;
