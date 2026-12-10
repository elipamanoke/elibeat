use sc_types::OnsetKind;
use serde::{Deserialize, Serialize};

/// When a rule fires.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Condition {
    // ---- grid (predicted, sample-accurate on the clock) ----
    EveryNBeats {
        n: u32,
        #[serde(default)]
        offset: u32,
    },
    EveryNBars {
        n: u32,
        #[serde(default)]
        offset: u32,
    },
    Downbeat,
    /// 1-based beat inside the bar.
    BeatInBar {
        beat: u8,
    },
    /// Every 1/`per_beat` beat (2 = eighths, 4 = sixteenths, 3 = triplets).
    Subdivision {
        per_beat: u8,
    },
    // ---- events ----
    Drop,
    Break,
    SilenceStart,
    SilenceEnd,
    TempoChange {
        min_delta_bpm: f64,
    },
    BpmAbove {
        bpm: f64,
        #[serde(default = "hyst")]
        hysteresis: f64,
    },
    BpmBelow {
        bpm: f64,
        #[serde(default = "hyst")]
        hysteresis: f64,
    },
    SourceChanged,
    PlayerStarted {
        #[serde(default)]
        player: Option<u8>,
    },
    PlayerStopped {
        #[serde(default)]
        player: Option<u8>,
    },
    TrackChanged {
        #[serde(default)]
        player: Option<u8>,
    },
    MasterPlayerChanged,
    Onset {
        kind: OnsetKind,
        #[serde(default)]
        min_strength: f32,
    },
}
fn hyst() -> f64 {
    1.0
}

/// Quantisation of event rules.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Quantize {
    #[default]
    Off,
    Beat,
    Bar,
    Subdivision {
        per_beat: u8,
    },
}

/// An argument value; clock-derived variants are filled in at fire time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum ArgValue {
    Int(i32),
    Float(f32),
    Str(String),
    Bool(bool),
    Bpm,
    /// (bpm − min)/(max − min) clamped to 0…1 (e.g. Resolume's normalised tempo).
    BpmNormalized {
        min: f64,
        max: f64,
    },
    /// 1-based.
    BeatInBar,
    BeatNumber,
    /// 1-based.
    BarNumber,
    Confidence,
    /// Show triggers: player number (0 outside show triggers).
    PlayerNumber,
    /// Show triggers: title of the player's track.
    TrackTitle,
    TrackArtist,
    /// Show triggers: beat number within the track (from 1).
    TrackBeat,
    /// Show triggers: the player's effective BPM.
    PlayerBpm,
    /// Show triggers: current phrase kind ("intro", "chorus", …).
    PhraseKind,
    /// Show triggers: name of the show cue / trigger that fired.
    CueName,
    /// Sequencer steps: the step's velocity 0…1 (MIDI CC → 0…127, DMX → 0…255).
    Velocity,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    Osc {
        output: String,
        address: String,
        #[serde(default)]
        args: Vec<ArgValue>,
    },
    MidiNote {
        output: String,
        channel: u8,
        note: u8,
        #[serde(default = "vel")]
        velocity: u8,
        #[serde(default = "len")]
        length_ms: f64,
    },
    MidiCc {
        output: String,
        channel: u8,
        cc: u8,
        value: ArgValue,
    },
    MidiProgram {
        output: String,
        channel: u8,
        program: u8,
    },
    /// Set one DMX channel (1-based); optional release back to `release_value`.
    Dmx {
        output: String,
        channel: u16,
        value: ArgValue,
        #[serde(default)]
        release_ms: Option<f64>,
        #[serde(default)]
        release_value: u8,
    },
}
fn vel() -> u8 {
    127
}
fn len() -> f64 {
    50.0
}

impl Action {
    pub fn output(&self) -> &str {
        match self {
            Action::Osc { output, .. }
            | Action::MidiNote { output, .. }
            | Action::MidiCc { output, .. }
            | Action::MidiProgram { output, .. }
            | Action::Dmx { output, .. } => output,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TriggerRule {
    pub id: String,
    pub name: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    pub condition: Condition,
    pub actions: Vec<Action>,
    /// Higher wins inside an `exclusive_group` at the same grid point. Claims
    /// are made when a point enters the look-ahead window, so rules of one group
    /// should share the same `offset_ms`.
    #[serde(default)]
    pub priority: u8,
    #[serde(default)]
    pub exclusive_group: Option<String>,
    /// Event rules only.
    #[serde(default)]
    pub quantize: Quantize,
    /// Event rules: a quantised event within this many ms after a grid point
    /// snaps back to that point (compensates detection latency).
    #[serde(default)]
    pub grace_ms: f64,
    /// Positive = delay, negative = lead (fire before the beat).
    #[serde(default)]
    pub offset_ms: f64,
    /// Event rules: minimum time between two firings.
    #[serde(default)]
    pub cooldown_ms: f64,
}
fn yes() -> bool {
    true
}
