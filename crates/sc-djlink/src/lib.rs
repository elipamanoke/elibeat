//! # sc-djlink – Pro DJ Link integration
//!
//! Receives the UDP traffic of Pioneer DJ / AlphaTheta players (CDJ-2000NXS2,
//! CDJ-3000, XDJ models with Pro DJ Link) and turns it into
//! [`SourceObservation`](sc_types::SourceObservation)s for the sync engine.
//!
//! ## Protocol coverage
//!
//! Pro DJ Link is an undocumented, proprietary protocol. Pioneer licensed
//! the network data to selected vendors (e.g. TC Supply for ShowKontrol). This
//! crate implements the **publicly reverse-engineered** parts, as documented by
//! the open-source community (Deep Symmetry's "DJ Link Ecosystem Analysis").
//! Every offset used is listed in [`packets`] with its verification status;
//! offsets cross-checked against an independent MIT-licensed implementation
//! are marked *verified*. Nothing here has been validated against hardware in
//! this repository yet – see `docs/INTEGRATIONS.md`.
//!
//! | Port  | Traffic                              | Used for                         |
//! |-------|--------------------------------------|----------------------------------|
//! | 50000 | device announcements / keep-alive    | device discovery                 |
//! | 50001 | beat packets (broadcast, on the beat)| **tempo, pitch, beat-in-bar, phase** |
//! | 50002 | CDJ status (to announced devices)    | play state, tempo master, track  |
//!
//! **Passive mode** (default) only listens. Beat packets are broadcast by every
//! playing player, so tempo and phase are available without touching the DJ
//! network. **Announce mode** (opt-in) additionally sends keep-alive packets as
//! a virtual player so that players send status packets to us.

pub mod dbserver;
pub mod dbserver_mock;
pub mod listener;
pub mod packets;
pub mod simulator;
pub mod state;

pub use listener::{DjLinkConfig, DjLinkListener};
pub use packets::{Packet, parse};
pub use state::{DjLinkState, MasterMode, PlayerState};
