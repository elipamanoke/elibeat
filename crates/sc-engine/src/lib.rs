//! # sc-engine – the SYNC CORE runtime
//!
//! Wires every module together and owns all threads:
//!
//! | thread | job | real-time rules |
//! |---|---|---|
//! | audio driver callback (cpal) | push samples + capture stamp into a lock-free ring | no alloc, no locks, no I/O |
//! | `sc-analysis` | DSP analyzer, beat → observation, visuals, stall/reconnect supervision | bounded work per block |
//! | `sc-djlink-*` | UDP receive, timestamp on arrival | – |
//! | `sc-tcnet` (feature) | TCNet layer polling | – |
//! | MIDI input callback (midir) | timestamp + forward raw bytes | no blocking |
//! | `sc-tracks` | dbserver metadata fetches (TCP) + library merge | never blocks the core |
//! | `sc-core` | 1 kHz: arbitration, master clock, triggers, show engine, generators, watchdog | no blocking I/O |
//! | `sc-out-*` | one per output: time-ordered send queue | – |
//!
//! The UI (Tauri or CLI) talks to the engine only through [`Engine::command`]
//! and [`Engine::status`] / [`Engine::snapshot`], so a slow UI can never stall
//! the clock.

pub mod analysis;
pub mod config;
pub mod controllers;
pub mod engine;
pub mod link;
pub mod logbuf;
pub mod midi_in;
pub mod monitor;
pub mod status;
pub mod tracks;

pub use config::*;
pub use engine::{Command, Engine};
pub use logbuf::{LogBuffer, LogEntry, LogLevel};
pub use monitor::Monitor;
pub use status::*;
