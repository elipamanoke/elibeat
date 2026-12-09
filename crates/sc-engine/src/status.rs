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
}
