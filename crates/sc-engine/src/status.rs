//! Serializable engine status for the UI.

use crate::analysis::AudioView;
use crate::midi_in::Timecode;
use sc_djlink::PlayerState;
use sc_events::Fired;
use sc_output::OutputStatus;
use sc_sync::SourceHealth;
use sc_types::{ClockSnapshot, SourceKind};
use serde::Serialize;

#[derive(Debug, Clone, Serialize, Default)]
pub struct DjLinkView {
    pub enabled: bool,
    pub bound_ports: Vec<u16>,
    pub errors: Vec<String>,
    pub packets: u64,
    pub rejected: u64,
    pub players: Vec<PlayerState>,
    pub master: Option<u8>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct ShowKontrolView {
    pub enabled: bool,
    pub available: bool,
    pub nodes: usize,
    pub attached: bool,
    pub master_layer: Option<String>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct MidiInView {
    pub enabled: bool,
    pub port: String,
    pub connected: bool,
    pub error: Option<String>,
    pub bpm: Option<f64>,
    pub jitter_us: f64,
    pub timecode: Option<Timecode>,
}

/// Core loop timing (watchdog).
#[derive(Debug, Clone, Serialize, Default)]
pub struct CoreMetrics {
    pub ticks: u64,
    /// Wake-up lateness of the 1 kHz loop.
    pub wake_late_mean_us: f64,
    pub wake_late_max_us: f64,
    /// Work time per tick.
    pub work_mean_us: f64,
    pub work_max_us: f64,
    /// Ticks later than 5 ms.
    pub overruns: u64,
    /// Age of observations of the active source at arrival (detection + transport latency).
    pub source_latency_ms: Option<f64>,
    pub uptime_s: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct EngineStatus {
    pub schema: u32,
    pub clock: ClockSnapshot,
    pub active_source: Option<SourceKind>,
    pub sources: Vec<SourceHealth>,
    pub audio: AudioView,
    pub djlink: DjLinkView,
    pub showkontrol: ShowKontrolView,
    pub midi_in: MidiInView,
    pub outputs: Vec<OutputStatus>,
    pub recent_triggers: Vec<Fired>,
    pub triggers_fired: u64,
    pub metrics: CoreMetrics,
    pub log_seq: u64,
    /// Loaded track, position and show state per player.
    pub players: Vec<PlayerTrackView>,
    pub show: ShowStatus,
    /// Step sequencers: running, chain position, queued jump.
    pub sequencers: Vec<sc_seq::SeqStatus>,
    /// Hardware controllers: connection, learn, last touched controls.
    pub controllers: crate::controllers::ControllersStatus,
    /// Ableton Link session view.
    pub link: crate::link::LinkView,
    pub stage: StageStatus,
    /// Last message per rule id or sequencer lane (`seq:<sequencer>:<lane>`),
    /// DMX left out.
    pub last_sent: std::collections::BTreeMap<String, SentView>,
}

/// One message as it was handed to an output.
#[derive(Debug, Clone, Serialize)]
pub struct SentView {
    pub output: String,
    pub kind: &'static str,
    pub address: String,
    pub args: String,
    /// False when the output did not take it (not armed, unknown output).
    pub ok: bool,
    /// Milliseconds since it was due; negative while it is still scheduled.
    pub age_ms: f64,
}

/// Where the stage show is.
#[derive(Debug, Clone, Serialize, Default)]
pub struct StageStatus {
    pub enabled: bool,
    pub cue: Option<String>,
    /// Cue waiting for its beat, bar or phrase, and the beat it takes over at.
    pub pending: Option<String>,
    pub pending_at_beats: Option<f64>,
    /// Energy the show runs with (analyser or fader), 0..1.
    pub energy: f32,
    /// True while a fader holds the energy.
    pub energy_override: bool,
    /// Element id to level, for the live view.
    pub levels: std::collections::BTreeMap<String, f32>,
}

/// What a player has loaded and where it is (BLT-style player window).
#[derive(Debug, Clone, Serialize, Default)]
pub struct PlayerTrackView {
    pub player: u8,
    pub name: String,
    pub playing: bool,
    pub master: bool,
    pub on_air: Option<bool>,
    pub bpm: f64,
    pub pitch: f64,
    pub source_player: u8,
    pub slot: u8,
    pub track_id: Option<u32>,
    /// "none", "loading", "ok", "error", "no_status" (passive mode).
    pub metadata: &'static str,
    pub error: Option<String>,
    pub title: String,
    pub artist: String,
    pub key: String,
    pub duration_s: u32,
    pub tempo: f64,
    pub signature: Option<String>,
    pub data_source: String,
    pub track_beat: Option<u32>,
    pub bar: Option<u32>,
    /// Track time of the current beat (ms), from the beat grid.
    pub position_ms: Option<u32>,
    pub phrase: Option<String>,
    pub active_cues: Vec<String>,
    pub cues: usize,
    pub phrases: usize,
    pub has_grid: bool,
    pub has_waveform: bool,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct ShowStatus {
    pub cues: usize,
    pub phrase_triggers: usize,
    pub track_triggers: usize,
    pub fired_total: u64,
    pub recent: Vec<sc_show::ShowFired>,
    pub library_tracks: usize,
    pub library_path: Option<String>,
}
