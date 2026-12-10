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
//! * [`room`] places those elements in the venue: room dimensions, lamps at
//!   xyz, surfaces with a lower and an upper edge.
//! * [`lumiverse`] writes a DMX Lumiverse into a preset, so Resolume can drive
//!   the lamps from pixels of the canvas and run a light chase on its own.
//! * [`pattern`] holds chases in musical time, resolved against whatever rig
//!   is standing tonight.
//! * [`player`] plays patterns against the clock: looks stack patterns, cues
//!   switch looks on the beat, bar or phrase, musical events call cues, and an
//!   energy value thins or fills a pattern. Its output is a frame of levels and
//!   colours per element, with no addresses in it.
//! * [`render`] turns a frame into DMX for the lamps and one OSC value per
//!   video slice, from the same stage model.
//! * [`profile`] saves a whole setup so an event series can reuse it, matching
//!   by screen and label because Resolume renumbers ids on every rebuild.
//!
//! What is deliberately *not* here: which layer or clip is visible in a slice.
//! The file does not say, and guessing it would be an invented interface. A
//! slice is a place, not a content source. Nor does this crate send anything:
//! patterns carry no OSC addresses and no DMX channels, so the same chase can
//! drive a video slice and a lighting fixture. [`render`] computes values, the
//! output layer sends them.

pub mod advanced_output;
pub mod lumiverse;
pub mod model;
pub mod pattern;
pub mod player;
pub mod profile;
pub mod render;
pub mod room;
pub mod stage;

pub use advanced_output::AdvancedOutput;
pub use lumiverse::{LumiverseFixture, LumiversePlan, StripLayout};
pub use model::{
    DmxOutput, DmxScreen, DmxSlice, OutputDevice, OutputDeviceKind, PixelBlock, Point, Quad, Rect,
    Screen, Slice, Warp,
};
pub use pattern::{ActiveElement, Direction, Pattern, Step, StepUnit, Target};
pub use player::{
    Cell, Cue, CueEvent, CueList, Density, Frame, Go, Look, LookLayer, Player, Rgb, StageShow,
};
pub use profile::{ApplyReport, ElementKey, PlacedElement, StageProfile};
pub use render::{DmxRender, DmxSkip, DmxWrite, SliceOsc, render_dmx, render_slices};
pub use room::{FixtureLine, Placement, Point2, Room, Vec3, Wall};
pub use stage::{Element, ElementId, ElementKind, Group, GroupOrder, Selector, StageMap};
