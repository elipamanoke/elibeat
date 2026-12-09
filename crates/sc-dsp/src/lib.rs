//! # sc-dsp – real-time musical analysis
//!
//! Pipeline (all per STFT frame, hop ≈ 5.8 ms at 44.1 kHz):
//!
//! ```text
//! samples ─► STFT (Hann, N=1024) ─► log magnitude ─► SuperFlux per band
//!                                         │            (low/mid/high/air)
//!                                         │                 │
//!                                         │      adaptive normalisation
//!                                         │                 │
//!                                         │   ┌─────────────┼───────────────┐
//!                                         │   ▼             ▼               ▼
//!                                         │ onset picker  combined ODF   section detector
//!                                         │ (kick/snare/    │            (silence/break/drop)
//!                                         │  hat classes)   ▼
//!                                         │          comb tempogram (ACF, 1 octave)
//!                                         │                 │
//!                                         │                 ▼
//!                                         │          PLL beat tracker  ──► beat grid
//!                                         ▼                 │
//!                                   chroma per beat ─► downbeat classifier ─► bar grid
//! ```
//!
//! Everything is allocation-free after [`Analyzer::new`]; `process` may be
//! called from a real-time thread. Time is expressed in **input sample
//! positions** (`f64`, fractional) – the engine maps those to the monotonic
//! clock using the audio device's timestamps.

#![allow(clippy::needless_range_loop)]

pub mod analyzer;
pub mod beat;
pub mod config;
pub mod downbeat;
pub mod onset;
pub mod ring;
pub mod sections;
pub mod stft;
pub mod tempo;

pub use analyzer::{AnalysisEvent, AnalysisEventKind, Analyzer, AnalyzerState, BeatGrid, Visuals};
pub use config::AnalyzerConfig;
