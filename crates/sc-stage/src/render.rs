//! Turning a [`Frame`] into what outputs send.
//!
//! One frame, two renderings: lamps get DMX values at the addresses the stage
//! model holds for them, video slices get an OSC value per slice. The chase
//! is the same; only the last step differs, which is the point of keeping a
//! single stage model for light and video.
//!
//! What is *not* invented here: Resolume has no OSC address for a single
//! Advanced Output slice. The slice address is therefore a template the user
//! maps (to a layer, a MadMapper surface, or the SYNC CORE plugin once it
//! exists), and its verification state is user-mapped.

use crate::player::{Frame, Rgb};
use crate::stage::{ElementKind, StageMap};
use serde::{Deserialize, Serialize};

/// Values for a run of channels in one universe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DmxWrite {
    pub universe: u16,
    /// 1-based.
    pub channel: u16,
    pub values: Vec<u8>,
}

/// Why a fixture got no DMX.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DmxSkip {
    /// The colour format is not one this renderer knows how to fill. Written
    /// as nothing rather than as a guess at the channel layout.
    UnknownFormat { id: String, format: String },
    /// Address plus footprint runs past channel 512.
    PastUniverse { id: String },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DmxRender {
    pub writes: Vec<DmxWrite>,
    pub skipped: Vec<DmxSkip>,
}

/// Channels per pixel for the colour formats this renderer fills.
fn channels_per_pixel(format: &str) -> Option<usize> {
    match format.to_ascii_lowercase().as_str() {
        "rgb" | "rbg" | "grb" | "gbr" | "brg" | "bgr" => Some(3),
        "rgbw" => Some(4),
        "l" | "lum" | "luminance" | "dimmer" | "w" | "white" => Some(1),
        _ => None,
    }
}

/// One pixel in the given format. Channel order follows the format string.
fn pixel(format: &str, c: Rgb, level: f32) -> Vec<u8> {
    let s = |v: u8| ((v as f32) * level.clamp(0.0, 1.0)).round() as u8;
    let (r, g, b) = (s(c.0), s(c.1), s(c.2));
    let f = format.to_ascii_lowercase();
    match f.as_str() {
        "rgbw" => {
            // White takes the common part of the three, the colours the rest.
            let w = r.min(g).min(b);
            vec![r - w, g - w, b - w, w]
        }
        "l" | "lum" | "luminance" | "dimmer" | "w" | "white" => {
            vec![(level.clamp(0.0, 1.0) * 255.0).round() as u8]
        }
        _ => f
            .chars()
            .map(|ch| match ch {
                'r' => r,
                'g' => g,
                _ => b,
            })
            .collect(),
    }
}

/// DMX for every fixture on the stage. Fixtures the frame does not light are
/// written as zero, so a chase step that moves on really turns the last one off.
pub fn render_dmx(frame: &Frame, map: &StageMap) -> DmxRender {
    let mut out = DmxRender::default();
    for e in &map.elements {
        let ElementKind::Fixture {
            universe,
            address,
            channels,
            pixels,
            color_format,
        } = &e.kind
        else {
            continue;
        };
        if !e.enabled {
            continue;
        }
        let cell = frame.cells.get(&e.id);
        let (level, colour) = cell
            .map(|c| (c.level, c.colour))
            .unwrap_or((0.0, Rgb::WHITE));
        let values = match color_format.as_deref() {
            Some(fmt) => {
                let Some(cpp) = channels_per_pixel(fmt) else {
                    out.skipped.push(DmxSkip::UnknownFormat {
                        id: e.id.clone(),
                        format: fmt.to_string(),
                    });
                    continue;
                };
                let n = pixels.map(|(w, h)| (w * h).max(1) as usize).unwrap_or(1);
                let one = pixel(fmt, colour, level);
                debug_assert_eq!(one.len(), cpp);
                one.iter()
                    .copied()
                    .cycle()
                    .take(n * cpp)
                    .collect::<Vec<u8>>()
            }
            // No colour format: a plain dimmer, one channel per footprint
            // channel, all at the level. A conventional light on a dimmer pack.
            None => {
                vec![(level.clamp(0.0, 1.0) * 255.0).round() as u8; (*channels).max(1) as usize]
            }
        };
        if *address == 0 || *address as usize + values.len() - 1 > 512 {
            out.skipped.push(DmxSkip::PastUniverse { id: e.id.clone() });
            continue;
        }
        out.writes.push(DmxWrite {
            universe: *universe,
            channel: *address,
            values,
        });
    }
    out
}

/// How video slices are addressed over OSC.
///
/// `address` may contain `{id}`, `{label}`, `{screen}` and `{index}` (1-based
/// position of the slice among the stage's video slices, in file order).
/// Spaces in a label become underscores, since OSC addresses take none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SliceOsc {
    pub address: String,
    /// Send only physical slices (the ones the room sees).
    #[serde(default = "yes")]
    pub physical_only: bool,
}

fn yes() -> bool {
    true
}

impl Default for SliceOsc {
    fn default() -> Self {
        SliceOsc {
            address: "/sync-core/slice/{index}/level".into(),
            physical_only: true,
        }
    }
}

/// One OSC value per video slice: its level, 0..1.
pub fn render_slices(frame: &Frame, map: &StageMap, cfg: &SliceOsc) -> Vec<(String, f32)> {
    let mut out = Vec::new();
    let mut index = 0;
    for e in &map.elements {
        let ElementKind::VideoSlice {
            screen_name,
            physical,
            ..
        } = &e.kind
        else {
            continue;
        };
        index += 1;
        if !e.enabled || (cfg.physical_only && !physical) {
            continue;
        }
        let clean = |s: &str| s.replace(['/', ' ', '#', '*', ',', '?', '[', ']', '{', '}'], "_");
        let addr = cfg
            .address
            .replace("{id}", &clean(&e.id))
            .replace("{label}", &clean(&e.label))
            .replace("{screen}", &clean(screen_name))
            .replace("{index}", &index.to_string());
        out.push((addr, frame.level(&e.id)));
    }
    out
}
