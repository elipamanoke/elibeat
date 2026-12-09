use serde::{Deserialize, Serialize};

/// Tunable analysis parameters. Defaults are tuned for electronic dance music.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AnalyzerConfig {
    /// Lowest tempo reported. The range is one octave by default
    /// (`bpm_max = 2 × bpm_min`), which makes half/double-tempo resolution
    /// deterministic: e.g. a 87 BPM half-time pattern is reported as 174.
    pub bpm_min: f64,
    pub bpm_max: f64,
    /// Tempo the weak prior is centred on (ties between related tempi).
    pub bpm_prior_center: f64,
    /// Beats per bar (time signature numerator). Auto metre detection is not
    /// implemented; 4 covers virtually all electronic dance music.
    pub beats_per_bar: u8,
    /// Seconds of onset history used for tempo estimation.
    pub tempo_window_s: f64,
    /// How often the tempo is re-estimated, seconds.
    pub tempo_interval_s: f64,
    /// Relative tempo deviation treated as a real tempo change (hard switch).
    pub tempo_switch_ratio: f64,
    /// Number of consecutive agreeing estimates required for a hard switch.
    pub tempo_switch_hold: u32,
    /// PLL phase gain (0–1): fraction of the measured beat error corrected per beat.
    pub pll_phase_gain: f64,
    /// PLL frequency gain: fraction of the error fed into the period.
    pub pll_period_gain: f64,
    /// Beat search window around the predicted beat, fraction of a beat.
    pub pll_window: f64,
    /// Silence threshold in dBFS (RMS).
    pub silence_db: f32,
    /// Seconds below `silence_db` before a SilenceStart is reported.
    pub silence_hold_s: f64,
    /// Bars of missing kick needed to declare a break.
    pub break_min_bars: f64,
    /// Constant timing calibration added to every detected time, in ms.
    /// The default compensates the systematic −3…−5 ms bias of log-spectral
    /// flux onsets measured by the synthetic suite (tests/accuracy.rs).
    pub latency_calibration_ms: f64,
    /// Enable automatic downbeat detection (otherwise only manual alignment).
    pub auto_downbeat: bool,
}

impl Default for AnalyzerConfig {
    fn default() -> Self {
        Self {
            bpm_min: 90.0,
            bpm_max: 180.0,
            bpm_prior_center: 128.0,
            beats_per_bar: 4,
            tempo_window_s: 10.0,
            tempo_interval_s: 0.25,
            tempo_switch_ratio: 0.035,
            tempo_switch_hold: 6,
            pll_phase_gain: 0.25,
            pll_period_gain: 0.04,
            pll_window: 0.22,
            silence_db: -50.0,
            silence_hold_s: 0.5,
            break_min_bars: 1.0,
            latency_calibration_ms: 4.0,
            auto_downbeat: true,
        }
    }
}
