//! Synthetic test material with exact ground truth.
//!
//! Real music can't be committed to the repository, so the regression suite is
//! built on deterministic synthesised tracks that reproduce the properties that
//! matter for beat tracking of electronic music: four-on-the-floor kicks,
//! off-beat hats, claps on 2 & 4, rolling basslines, syncopated breakbeats,
//! half-time, tempo ramps, breakdowns without kick, drops, silence, and strong
//! non-bass content. Every rendered track carries the exact beat, downbeat and
//! section-event times, so detection accuracy can be measured, not guessed.
//!
//! [`eval`] implements the standard MIR beat-tracking metrics (F-measure with
//! ±70 ms tolerance, as used by MIREX / mir_eval) plus phase error statistics.

#![allow(clippy::type_complexity)]

pub mod eval;
pub mod synth;

pub use synth::*;
