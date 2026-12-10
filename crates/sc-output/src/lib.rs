//! # sc-output – network and MIDI outputs
//!
//! * **OSC** over UDP ([`osc`]) – Resolume, MadMapper, ONYX, MagicQ, …
//! * **MIDI** notes / CC / clock / transport ([`midi`], feature `midi`)
//! * **Art-Net** ArtDmx ([`artnet`]) and **sACN** E1.31 ([`sacn`]) universes
//!
//! Every output runs its own worker thread with a time-ordered queue.
//! Producers (trigger engine, clock generators) schedule messages *ahead of
//! time* with a due timestamp; the worker sleeps until `due − latency_ms`
//! with sub-millisecond precision and sends. Actual send time vs. due time is
//! measured per output ([`LatencyStats`]).
//!
//! **Safe start:** outputs start *disarmed*; messages are discarded until the
//! user arms them. Disarming sends MIDI all-notes-off/stop and zeroes DMX
//! universes (configurable).

pub mod artnet;
pub mod manager;
pub mod message;
#[cfg(feature = "midi")]
pub mod midi;
pub mod osc;
pub mod sacn;
pub mod stats;

pub use manager::{OutputConfig, OutputKind, OutputManager, OutputStatus};
pub use message::{DmxRun, MidiMsg, OscArg, OutMsg};
pub use stats::LatencyStats;
