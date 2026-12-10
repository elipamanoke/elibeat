//! Engine configuration (JSON, versioned).

use sc_audio_io::AudioInputConfig;
use sc_djlink::DjLinkConfig;
use sc_dsp::AnalyzerConfig;
use sc_events::TriggerRule;
use sc_output::OutputConfig;
use sc_sync::SyncConfig;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const CONFIG_SCHEMA: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum AudioSource {
    Off,
    Device(AudioInputConfig),
    File {
        path: PathBuf,
        #[serde(default = "yes")]
        looped: bool,
    },
    /// Built-in synthetic music (no hardware needed).
    TestSignal {
        #[serde(default = "default_style")]
        style: sc_testgen::Style,
        #[serde(default = "default_bpm")]
        bpm: f64,
    },
}
fn yes() -> bool {
    true
}
fn default_style() -> sc_testgen::Style {
    sc_testgen::Style::Techno
}
fn default_bpm() -> f64 {
    128.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShowKontrolSettings {
    pub enabled: bool,
    pub latency_ms: f64,
    pub prefer_master_layer: bool,
    pub fixed_layer: Option<u8>,
}
impl Default for ShowKontrolSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            latency_ms: 2.0,
            prefer_master_layer: false,
            fixed_layer: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MidiInSettings {
    pub enabled: bool,
    /// Substring of the input port name.
    pub port: String,
    /// Latency to compensate, ms.
    pub latency_ms: f64,
    pub beats_per_bar: u8,
}
impl Default for MidiInSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            port: String::new(),
            latency_ms: 0.0,
            beats_per_bar: 4,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct GeneratorSettings {
    /// Output id that receives 24-PPQN MIDI clock.
    pub midi_clock_output: Option<String>,
    pub midi_clock_transport: bool,
    /// Output id + OSC prefix for the periodic state stream.
    pub osc_state_output: Option<String>,
    pub osc_state_prefix: Option<String>,
    pub osc_state_rate_hz: Option<f64>,
    /// Output id + first channel for DMX beat channels (5 channels).
    pub dmx_beat_output: Option<String>,
    pub dmx_beat_channel: Option<u16>,
}

/// The stage show: patterns, looks and cues played on the clock, sent to the
/// lamps over DMX and to the video slices over OSC.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct StageSettings {
    pub enabled: bool,
    /// The rig the show plays on: slices from the Advanced Output, lamps from
    /// a Lumiverse or placed by hand, and the groups over them.
    pub map: sc_stage::StageMap,
    pub show: sc_stage::StageShow,
    /// Output id per DMX universe the lamps are on.
    pub dmx_outputs: std::collections::BTreeMap<u16, String>,
    /// OSC output for the video slices, and how they are addressed.
    pub slice_output: Option<String>,
    pub slice_osc: sc_stage::SliceOsc,
    /// Frames per second sent to the lamps and slices (default 40).
    pub rate_hz: Option<f64>,
}

impl StageSettings {
    /// Every output id this stage show sends to.
    pub fn outputs(&self) -> Vec<&str> {
        let mut v: Vec<&str> = self.dmx_outputs.values().map(String::as_str).collect();
        v.extend(self.slice_output.as_deref());
        v
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EngineConfig {
    pub schema: u32,
    pub audio: AudioSource,
    pub analyzer: AnalyzerConfig,
    /// Audio analysis latency compensation applied to observations (ms).
    pub audio_latency_ms: f64,
    pub sync: SyncConfig,
    pub djlink: DjLinkConfig,
    pub showkontrol: ShowKontrolSettings,
    pub midi_in: MidiInSettings,
    pub outputs: Vec<OutputConfig>,
    pub rules: Vec<TriggerRule>,
    pub generators: GeneratorSettings,
    /// Trigger look-ahead, ms (≥ largest output latency compensation + 10 ms).
    pub trigger_lookahead_ms: f64,
    /// Core loop period, µs.
    pub core_period_us: u64,
    /// Track metadata from the players (dbserver) – needs DJ Link announce mode.
    #[serde(default)]
    pub metadata: MetadataSettings,
    /// Imported rekordbox library (JSON written by SYNC CORE).
    #[serde(default)]
    pub library_path: Option<std::path::PathBuf>,
    /// Track-bound show cues, phrase and track triggers.
    #[serde(default)]
    pub show: sc_show::Show,
    /// Step sequencers (patterns, lanes, envelopes).
    #[serde(default)]
    pub sequencers: Vec<sc_seq::Sequencer>,
    /// Hardware MIDI controllers and their mappings.
    #[serde(default)]
    pub controllers: Vec<sc_control::ControllerSetup>,
    /// Ableton Link (source and/or leader).
    #[serde(default)]
    pub link: crate::link::LinkSettings,
    /// Stage show (patterns, looks, cues) for lamps and video slices.
    #[serde(default)]
    pub stage: StageSettings,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MetadataSettings {
    pub enabled: bool,
    /// Port of the dbserver port query (12523 on real players).
    pub query_port: u16,
}

impl Default for MetadataSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            query_port: sc_djlink::dbserver::PORT_QUERY_PORT,
        }
    }
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            schema: CONFIG_SCHEMA,
            audio: AudioSource::Off,
            analyzer: AnalyzerConfig::default(),
            audio_latency_ms: 0.0,
            sync: SyncConfig::default(),
            djlink: DjLinkConfig {
                enabled: false,
                ..Default::default()
            },
            showkontrol: ShowKontrolSettings::default(),
            midi_in: MidiInSettings::default(),
            outputs: Vec::new(),
            rules: Vec::new(),
            generators: GeneratorSettings::default(),
            trigger_lookahead_ms: 60.0,
            core_period_us: 1000,
            metadata: MetadataSettings::default(),
            library_path: None,
            show: sc_show::Show::default(),
            sequencers: Vec::new(),
            controllers: Vec::new(),
            link: crate::link::LinkSettings::default(),
            stage: StageSettings::default(),
        }
    }
}

impl EngineConfig {
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let s = std::fs::read_to_string(path)?;
        let c: Self = serde_json::from_str(&s)?;
        if c.schema > CONFIG_SCHEMA {
            anyhow::bail!(
                "config schema {} is newer than supported {}",
                c.schema,
                CONFIG_SCHEMA
            );
        }
        c.validate()?;
        Ok(c)
    }
    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        std::fs::rename(tmp, path)?;
        Ok(())
    }
    pub fn validate(&self) -> anyhow::Result<()> {
        let ids: Vec<&str> = self.outputs.iter().map(|o| o.id.as_str()).collect();
        for (i, id) in ids.iter().enumerate() {
            if ids[..i].contains(id) {
                anyhow::bail!("duplicate output id '{id}'");
            }
        }
        for r in &self.rules {
            for a in &r.actions {
                if !ids.contains(&a.output()) {
                    anyhow::bail!("rule '{}' targets unknown output '{}'", r.id, a.output());
                }
            }
        }
        self.show.validate().map_err(|e| anyhow::anyhow!(e))?;
        for o in self.show.outputs() {
            if !ids.contains(&o.as_str()) {
                anyhow::bail!("show targets unknown output '{o}'");
            }
        }
        sc_seq::validate_all(&self.sequencers).map_err(|e| anyhow::anyhow!(e))?;
        for sq in &self.sequencers {
            for o in sq.outputs() {
                if !ids.contains(&o.as_str()) {
                    anyhow::bail!("sequencer '{}' targets unknown output '{o}'", sq.id);
                }
            }
        }
        sc_control::validate_all(&self.controllers).map_err(|e| anyhow::anyhow!(e))?;
        self.link.validate().map_err(|e| anyhow::anyhow!(e))?;
        for c in &self.controllers {
            for o in c.outputs() {
                if !ids.contains(&o.as_str()) {
                    anyhow::bail!("controller '{}' targets unknown output '{o}'", c.id);
                }
            }
        }
        let max_lat = self
            .outputs
            .iter()
            .map(|o| o.latency_ms)
            .fold(0.0, f64::max);
        if self.trigger_lookahead_ms < max_lat + 5.0 {
            anyhow::bail!(
                "trigger_lookahead_ms ({}) must exceed the largest output latency ({max_lat}) + 5 ms",
                self.trigger_lookahead_ms
            );
        }
        Ok(())
    }

    /// A ready-to-run demo: synthetic audio, all sources on, a loopback OSC output.
    pub fn demo() -> Self {
        Self {
            audio: AudioSource::TestSignal {
                style: sc_testgen::Style::Techno,
                bpm: 128.0,
            },
            djlink: DjLinkConfig {
                enabled: true,
                ..Default::default()
            },
            ..Default::default()
        }
    }
}
