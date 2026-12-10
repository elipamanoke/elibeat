//! # sc-stage – stage model: slices, groups, patterns
//!
//! SYNC CORE drives lighting and video from a musical clock. This crate adds
//! the missing spatial half: **where** on the stage something happens.
//!
//! * [`advanced_output`] reads Resolume Arena's Advanced Output layout from the
//!   file Arena writes (there is no API for it), giving every slice its canvas
//!   region, its screen and its output device. Re-read per event: when the rig
//!   changes, the slices change with it and nothing has to be re-assigned by
//!   hand.
//! * [`model`] holds the geometry those slices live in.
//! * [`stage`] turns slices (and hand-placed fixtures) into addressable
//!   elements and names parts of the stage with selectors that survive a
//!   rebuilt rig.
//! * [`pattern`] holds chases in musical time, resolved against whatever rig
//!   is standing tonight.
//!
//! What is deliberately *not* here: which layer or clip is visible in a slice.
//! The file does not say, and guessing it would be an invented interface. A
//! slice is a place, not a content source. Nor does this crate send anything:
//! patterns carry no OSC addresses and no DMX channels, so the same chase can
//! drive a video slice and a lighting fixture.

pub mod advanced_output;
pub mod model;
pub mod pattern;
pub mod stage;

pub use advanced_output::AdvancedOutput;
pub use model::{OutputDevice, OutputDeviceKind, Point, Quad, Rect, Screen, Slice, Warp};
pub use pattern::{ActiveElement, Direction, Pattern, Step, StepUnit, Target};
pub use stage::{Element, ElementId, ElementKind, Group, GroupOrder, Selector, StageMap};
