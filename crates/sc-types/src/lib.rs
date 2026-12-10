//! Shared, versioned data model for SYNC CORE.
//!
//! Every struct that crosses a module boundary (analysis → sync engine →
//! trigger engine → outputs → UI) lives here, so that new adapters can be added
//! without touching the core. All timestamps are **monotonic nanoseconds** from
//! [`sc_time`]'s process-wide epoch (`MonoNs`), never wall-clock time.
//!
//! The wire/JSON representation is versioned with [`SCHEMA_VERSION`]; bump it on
//! any breaking change to a serialised type.

use serde::{Deserialize, Serialize};

/// Version of the serialised data model (config files, UI events, logs).
pub const SCHEMA_VERSION: u32 = 1;

/// Monotonic timestamp in nanoseconds since the process time base epoch.
pub type MonoNs = i64;

/// Identifies where musical timing information came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    /// Real-time analysis of a live audio input.
    Audio,
    /// Pioneer / AlphaTheta Pro DJ Link network.
    DjLink,
    /// TC Supply ShowKontrol (via the TCNet protocol).
    ShowKontrol,
    /// Incoming MIDI beat clock (24 PPQN).
    MidiClock,
    /// Incoming MIDI timecode.
    Mtc,
    /// An Ableton Link session on the local network (e.g. Ableton Live).
    AbletonLink,
    /// Manual tempo (typed BPM / tap tempo) – always available as last resort.
    Manual,
}

impl SourceKind {
    pub const ALL: [SourceKind; 7] = [
        SourceKind::DjLink,
        SourceKind::ShowKontrol,
        SourceKind::Audio,
        SourceKind::MidiClock,
        SourceKind::Mtc,
        SourceKind::AbletonLink,
        SourceKind::Manual,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SourceKind::Audio => "Audio Analysis",
            SourceKind::DjLink => "Pro DJ Link",
            SourceKind::ShowKontrol => "ShowKontrol (TCNet)",
            SourceKind::MidiClock => "MIDI Clock",
            SourceKind::Mtc => "MIDI Timecode",
            SourceKind::AbletonLink => "Ableton Link",
            SourceKind::Manual => "Manual / Tap",
        }
    }
}

/// A timing observation emitted by a source and consumed by the sync engine.
///
/// The key idea: a source describes a *beat grid line* – "at monotonic time
/// `beat_time_ns` a beat occurred (or will occur) and it was beat number
/// `beat_in_bar` (0-based) of the bar, and the tempo is `bpm`". The sync engine
/// only ever uses the *phase* information of an observation (beat fraction and
/// position inside the bar), never the absolute beat count of the source, which
/// is what makes source hand-over jump-free.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SourceObservation {
    pub source: SourceKind,
    /// Sub-identifier within a source (e.g. DJ Link player number, TCNet layer).
    pub channel: u8,
    /// When the observation was made (time of detection / packet receive).
    pub observed_at_ns: MonoNs,
    /// Monotonic time of a beat line of this source's grid (past or future).
    pub beat_time_ns: MonoNs,
    /// Position inside the bar of that beat, 0-based (`None` = unknown).
    pub beat_in_bar: Option<u8>,
    /// Beats per bar the source assumes (usually 4).
    pub beats_per_bar: u8,
    /// Effective tempo in beats per minute (pitch already applied).
    pub bpm: f64,
    /// 0.0 – 1.0. How much the source trusts this observation.
    pub confidence: f32,
    /// Whether the source considers itself "running" (e.g. a playing CDJ).
    pub playing: bool,
}

/// Overall health of the master clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncStatus {
    /// No tempo known yet.
    Idle,
    /// Searching / acquiring – tempo known, phase not yet stable.
    Acquiring,
    /// Locked to an active source.
    Locked,
    /// Source lost, clock free-running on the last known tempo.
    Freewheel,
    /// Stopped by the user or by a transport stop (e.g. all players paused).
    Stopped,
}

/// A complete, self-contained description of the master musical clock at an
/// instant. Produced by `sc-clock`, consumed by triggers, outputs and the UI.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ClockSnapshot {
    pub schema: u32,
    /// Time this snapshot describes.
    pub at_ns: MonoNs,
    pub bpm: f64,
    /// Continuous beat position since the clock started (beat 0.0 = first beat).
    pub beat_position: f64,
    /// Integer beat counter (floor of `beat_position`).
    pub beat_number: i64,
    /// Integer bar counter.
    pub bar_number: i64,
    /// 0-based beat inside the bar.
    pub beat_in_bar: u8,
    pub beats_per_bar: u8,
    /// 0.0 ≤ phase < 1.0 inside the current beat.
    pub beat_phase: f64,
    /// 0.0 ≤ phase < 1.0 inside the current bar.
    pub bar_phase: f64,
    /// True for the beat that starts a bar while `beat_phase` is in the first 10%.
    pub is_downbeat: bool,
    /// Continuous positions in note values (quarter == beat in x/4 metres).
    pub quarter_position: f64,
    pub eighth_position: f64,
    pub sixteenth_position: f64,
    /// Predicted monotonic time of the next beat / next bar start.
    pub next_beat_ns: MonoNs,
    pub next_bar_ns: MonoNs,
    pub confidence: f32,
    pub active_source: Option<SourceKind>,
    pub status: SyncStatus,
    /// Current phase error of the clock vs. the active source, in beats (signed).
    pub phase_error_beats: f64,
}

impl ClockSnapshot {
    pub fn idle(at_ns: MonoNs) -> Self {
        Self {
            schema: SCHEMA_VERSION,
            at_ns,
            bpm: 0.0,
            beat_position: 0.0,
            beat_number: 0,
            bar_number: 0,
            beat_in_bar: 0,
            beats_per_bar: 4,
            beat_phase: 0.0,
            bar_phase: 0.0,
            is_downbeat: false,
            quarter_position: 0.0,
            eighth_position: 0.0,
            sixteenth_position: 0.0,
            next_beat_ns: at_ns,
            next_bar_ns: at_ns,
            confidence: 0.0,
            active_source: None,
            status: SyncStatus::Idle,
            phase_error_beats: 0.0,
        }
    }

    /// Musical position formatted like DAWs / consoles: `bar.beat.sixteenth`, 1-based.
    pub fn bbt(&self) -> (i64, u8, u8) {
        let six = ((self.beat_phase * 4.0).floor() as u8).min(3);
        (self.bar_number + 1, self.beat_in_bar + 1, six + 1)
    }
}

/// Kind of a detected transient.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnsetKind {
    Kick,
    Snare,
    HiHat,
    Other,
}

/// Song-structure state detected from the audio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SectionState {
    Silence,
    /// Full-energy groove (kick present).
    Groove,
    /// Low-end removed / energy dropped (breakdown).
    Break,
}

/// Musical events. Grid events (beat/bar) are generated by the trigger engine
/// from the master clock; the others are emitted by sources and analysers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MusicalEvent {
    Beat {
        beat_number: i64,
        beat_in_bar: u8,
    },
    Downbeat {
        bar_number: i64,
    },
    Onset {
        kind: OnsetKind,
        strength: f32,
    },
    SilenceStart,
    SilenceEnd,
    BreakStart,
    /// The groove returned after a break – the "drop".
    Drop,
    TempoChange {
        from_bpm: f64,
        to_bpm: f64,
    },
    SourceChanged {
        from: Option<SourceKind>,
        to: Option<SourceKind>,
    },
    PlayerStarted {
        player: u8,
    },
    PlayerStopped {
        player: u8,
    },
    TrackChanged {
        player: u8,
        track_id: u32,
    },
    MasterPlayerChanged {
        player: u8,
    },
}

/// A timestamped musical event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimedEvent {
    pub at_ns: MonoNs,
    pub event: MusicalEvent,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bbt_is_one_based() {
        let mut s = ClockSnapshot::idle(0);
        s.bar_number = 0;
        s.beat_in_bar = 3;
        s.beat_phase = 0.76;
        assert_eq!(s.bbt(), (1, 4, 4));
    }

    #[test]
    fn events_serialise_tagged() {
        let e = MusicalEvent::Downbeat { bar_number: 7 };
        let j = serde_json::to_string(&e).unwrap();
        assert_eq!(j, r#"{"type":"downbeat","bar_number":7}"#);
    }
}
