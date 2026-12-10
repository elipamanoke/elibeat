//! # sc-audio-io – audio input for SYNC CORE
//!
//! Real-time contract: the audio driver callback only converts/down-mixes
//! samples into a lock-free SPSC ring ([`rtrb`]) and pushes one timestamp
//! record per callback. No locks, no allocation, no I/O, no logging. All
//! analysis happens on a separate thread that drains the ring.
//!
//! Sources (all produce an [`AudioConsumer`]):
//! * [`device`] – live inputs through cpal: ASIO (feature `asio`) and WASAPI on
//!   Windows, CoreAudio on macOS, ALSA (and JACK with feature `jack`) on Linux.
//! * [`file`] – WAV file playback, paced in real time (or as fast as possible).
//! * [`file::TestSignalSource`] – synthetic music for demos without hardware.
//!
//! [`SampleClock`] maps input sample positions to the monotonic time base,
//! compensating callback jitter and the drift between the audio interface's
//! crystal and the system clock.

pub mod clock_map;
#[cfg(feature = "device")]
pub mod device;
pub mod file;
pub mod transfer;

pub use clock_map::SampleClock;
pub use transfer::{AudioConsumer, AudioProducer, Stamp, audio_channel};

use serde::{Deserialize, Serialize};

#[derive(Debug, thiserror::Error)]
pub enum AudioError {
    #[error("no matching audio input device: {0}")]
    NoDevice(String),
    #[error("audio backend error: {0}")]
    Backend(String),
    #[error("file error: {0}")]
    File(String),
}

/// User configuration of the live audio input.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioInputConfig {
    /// Host API name ("ASIO", "WASAPI", "ALSA", "JACK", "CoreAudio"); default host if None.
    pub host: Option<String>,
    /// Case-insensitive substring of the device name; default input if None.
    pub device: Option<String>,
    pub sample_rate: Option<u32>,
    /// Requested driver buffer size in frames (None = driver default).
    pub buffer_frames: Option<u32>,
    /// 0-based input channels to mix to mono (empty = all channels).
    pub channels: Vec<u16>,
}

impl Default for AudioInputConfig {
    fn default() -> Self {
        Self {
            host: None,
            device: None,
            sample_rate: None,
            buffer_frames: Some(256),
            channels: Vec::new(),
        }
    }
}

/// Description of an input device for the UI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub host: String,
    pub name: String,
    pub is_default: bool,
    pub channels: u16,
    pub default_sample_rate: u32,
    pub sample_rates: Vec<(u32, u32)>,
    /// True for output devices offered for loopback capture (WASAPI).
    pub loopback: bool,
}
